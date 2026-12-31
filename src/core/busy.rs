//! ¿Qué programa tiene abierta una carpeta? SOLO LECTURA.
//!
//! Windows no deja renombrar una carpeta si algo de dentro está abierto (un
//! archivo, una subcarpeta o la «carpeta de trabajo» de un programa), y ese es
//! justo el paso «apartar original». Se busca en dos fases porque preguntar por
//! los procesos cuesta ~9 ms por elemento: primero una prueba rápida a todo
//! (`is_open`) y solo de lo ocupado se pregunta quién lo tiene (`who_has`).
//!
//! Linux sí deja, y ahí el peligro es otro: el programa seguiría escribiendo en la carpeta apartada. Se mira de una vez
//! lo que tiene abierto cada proceso (`all_open`), antes y después de apartarla (`must_be_free`).

use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use walkdir::WalkDir;

use super::i18n::{os, t, SYSTEM};
use super::program::Program;
use super::preflight::{strip_verbatim, verbatim};
pub use super::sys::in_use::{access, all_open, may_create_in, may_rename};
use super::sys::in_use::{still_open, who_has, BLOCKS_RENAME};
use super::sys::paths::holds;
use super::sys::processes::{exe_of, running, SYSTEM_PID};
use crate::tr;

/// Con estos hallazgos basta para nombrar a los culpables; el resto no se guarda.
const MAX_OPEN: usize = 24;

/// Algo de dentro de la carpeta está abierto.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Busy {
    /// Programas que lo tienen abierto, sin repetir (vacío si no se supo cuáles).
    pub programs: Vec<Program>,
    /// Lo tiene el propio Windows: cerrar programas puede no bastar.
    pub system: bool,
    /// Un ejemplo de lo que está abierto (vacío: nada, solo hay programas en marcha).
    pub example: PathBuf,
}

impl Busy {
    /// ¿Se cerró algún programa, o lo que estaba abierto?
    fn changed(&self) -> bool {
        let pids = || self.programs.iter().flat_map(Program::pids).chain(self.system.then_some(SYSTEM_PID)).collect::<Vec<_>>();
        self.programs.iter().any(Program::changed) || (!self.example.as_os_str().is_empty() && !still_open(&self.example, &pids()))
    }

    /// Qué pasa y qué hacer, en una frase o dos.
    pub fn explain(&self) -> String {
        let example = strip_verbatim(&self.example);
        let example = example.display();
        let mut msg = if self.programs.is_empty() {
            tr!(
                "Un programa tiene abierta esta carpeta (p. ej. {example}), pero {SYSTEM} no dice cuál.",
                "A program has this folder open (e.g. {example}), but {SYSTEM} does not say which one."
            )
        } else {
            tr!(
                "La carpeta está en uso por: {} (p. ej. {example}).",
                "The folder is in use by: {} (e.g. {example}).",
                names(&self.programs)
            )
        };
        msg.push(' ');
        if self.system {
            msg.push_str(&tr!(
                "Cierra los programas que usen esta carpeta (mira junto al reloj); si sigue igual, reinicia {}.",
                "Close the programs that use this folder (check next to the clock); if nothing changes, restart {}.",
                os!("Windows", t("la PC", "the computer"))
            ));
        } else {
            msg.push_str(t(
                "Ciérralo del todo (mira también junto al reloj) y vuelve a intentarlo.",
                "Close it completely (also check next to the clock) and try again.",
            ));
        }
        msg
    }
}

/// «Chrome (chrome.exe), Discord (Discord.exe)».
pub fn names(programs: &[Program]) -> String {
    programs.iter().map(|p| p.name.as_str()).collect::<Vec<_>>().join(", ")
}

/// Avisa cuando algo de lo que estorbaba se cerró, para volver a revisar. Tiene que verlo dos
/// veces seguidas: hay programas que sueltan un archivo y lo vuelven a abrir enseguida.
#[derive(Default)]
pub struct Watcher {
    looked: Option<Instant>,
    seen: bool,
}

impl Watcher {
    pub const EVERY: Duration = Duration::from_secs(1);

    pub fn changed<'a>(&mut self, busy: impl IntoIterator<Item = &'a Busy>) -> bool {
        if self.looked.is_some_and(|t| t.elapsed() < Self::EVERY) {
            return false;
        }
        self.looked = Some(Instant::now());
        let now = busy.into_iter().any(Busy::changed);
        std::mem::replace(&mut self.seen, now) && now
    }
}

/// Qué pasa al intentar leer algo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    Free,
    /// Otro programa lo tiene abierto.
    Open,
    /// Windows no deja leerlo con los permisos actuales.
    Denied,
}

/// ¿Alguien tiene abierto `path`?
pub fn is_open(path: &Path) -> bool {
    access(path) == Access::Open
}

/// De lo que parecía abierto en `root`, qué sigue abierto y quién lo tiene. Espera un
/// momento antes: el antivirus o el indexador abren archivos solo un instante.
pub fn confirm(root: &Path, open: Vec<PathBuf>) -> Option<Busy> {
    if open.is_empty() {
        return None;
    }
    std::thread::sleep(Duration::from_millis(400));
    let held = who_has(root, open);
    let mut busy = Busy {
        example: held.first()?.0.clone(),
        ..Default::default()
    };
    let mut pids: Vec<u32> = held.into_iter().flat_map(|(_, pids)| pids).collect();
    pids.sort_unstable();
    pids.dedup();
    busy.system = pids.contains(&SYSTEM_PID);
    busy.programs = Program::group(pids);
    Some(busy)
}

/// Apunta algo que parecía abierto. Si ya hay muchos, antes suelta los que solo lo estaban un
/// instante: si no, taparían a lo que de verdad estorba.
pub fn note(open: &mut Vec<PathBuf>, path: &Path) {
    if open.len() >= MAX_OPEN {
        open.retain(|p| is_open(p));
    }
    if open.len() < MAX_OPEN {
        open.push(path.to_path_buf());
    }
}

/// Todo lo de `root`, sin entrar en enlaces. Cada carpeta sale DESPUÉS de lo que tiene dentro:
/// mientras se recorre la tenemos abierta nosotros, y parecería en uso.
pub fn walk(root: &Path) -> WalkDir {
    WalkDir::new(root).follow_links(false).contents_first(true)
}

/// Recorre `root` (sin entrar en enlaces) y dice quién la tiene abierta.
pub fn find(root: &Path) -> Option<Busy> {
    if let Some(open) = all_open(root) {
        return confirm(root, open);
    }
    let mut open = Vec::new();
    for entry in walk(&verbatim(root)).into_iter().filter_map(Result::ok) {
        if !entry.file_type().is_symlink() && is_open(entry.path()) {
            note(&mut open, entry.path());
        }
    }
    confirm(root, open)
}

/// Falla, diciendo quién, si alguien tiene algo abierto en `root`. Se llama antes de quitarla de su sitio y justo después,
/// cuando ya no la puede abrir nadie más. En Windows no hace falta: no deja quitarla.
pub fn must_be_free(root: &Path) -> io::Result<()> {
    if BLOCKS_RENAME {
        return Ok(());
    }
    find(root).map_or(Ok(()), |busy| Err(io::Error::other(busy.explain())))
}

/// Programas en marcha cuyo .exe está dentro de `root`. No impiden mover la
/// carpeta por sí solos, pero pueden estar escribiendo en ella.
pub fn running_inside(root: &Path) -> Vec<Program> {
    let mut pids = running();
    pids.retain(|pid| exe_of(*pid).is_some_and(|exe| super::preflight::is_inside(&exe, root) || holds(root, &exe)));
    Program::group(pids)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use crate::core::safe_fs::test_util::{precious_dir, TempDir};
    use crate::core::sys::processes::test_util::run_inside;

    #[test]
    fn many_subfolders_do_not_hide_the_open_file() {
        let tmp = TempDir::new();
        let root = tmp.path().join("app");
        for n in 0..MAX_OPEN * 2 {
            fs::create_dir_all(root.join(format!("{n:02}")).join("dentro")).unwrap();
        }
        assert!(walk(&root).into_iter().all(|e| !is_open(e.unwrap().path())), "no nos vemos a nosotros mismos");
        let file = root.join("zz.txt");
        fs::write(&file, b"x").unwrap();
        let held = fs::File::open(&file).unwrap();
        assert_eq!(strip_verbatim(&find(&root).expect("está abierto").example), file);
        drop(held);
        assert!(find(&root).is_none());
    }

    #[test]
    fn free_folder_is_not_busy() {
        let tmp = TempDir::new();
        let (dir, _) = precious_dir(tmp.path());
        assert_eq!(find(&dir), None);
        assert!(running_inside(&dir).is_empty());
        assert!(!is_open(&dir.join("no-existe")));
    }

    #[test]
    fn open_file_names_the_program() {
        let tmp = TempDir::new();
        let (dir, file) = precious_dir(tmp.path());
        let open = fs::File::open(&file).unwrap();
        let busy = find(&dir).expect("hay un archivo abierto");
        assert_eq!(strip_verbatim(&busy.example), file);
        let me = std::env::current_exe().unwrap();
        let me = me.file_name().unwrap().to_string_lossy();
        assert!(busy.programs.iter().any(|p| p.name.contains(&*me)), "{busy:?}");
        assert!(busy.explain().contains(&*me));
        drop(open);
        assert_eq!(find(&dir), None);
    }

    /// Como Gemini: un programa cuya carpeta de trabajo y .exe están dentro.
    #[test]
    fn program_running_inside_is_named() {
        let tmp = TempDir::new();
        let (dir, _) = precious_dir(tmp.path());
        let mut child = run_inside(&dir, "miapp.exe");
        // Recién lanzado aún no ha entrado en su carpeta de trabajo.
        let start = std::time::Instant::now();
        while all_open(&dir).map_or_else(|| !is_open(&dir), |open| open.is_empty()) && start.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(5));
        }
        let (busy, inside) = (find(&dir), running_inside(&dir));
        let renamed = fs::rename(&dir, tmp.path().join("otra"));
        child.kill().unwrap();
        child.wait().unwrap();
        assert_eq!(renamed.is_err(), BLOCKS_RENAME, "Windows no debe dejar renombrarla");
        let busy = busy.expect("la carpeta de trabajo cuenta como abierta");
        assert!(busy.programs.iter().any(|p| p.name.contains("miapp.exe")), "{busy:?}");
        assert!(inside.iter().any(|p| p.name.contains("miapp.exe")), "{inside:?}");
    }

    /// La página pregunta cada segundo si ya se puede: solo cuando se cierra algo.
    #[test]
    fn closing_the_file_is_noticed() {
        let tmp = TempDir::new();
        let (dir, file) = precious_dir(tmp.path());
        let held = fs::File::open(&file).unwrap();
        let busy = find(&dir).unwrap();
        assert!(!busy.changed());
        drop(held);
        assert!(busy.changed());
    }

    /// Medición a mano: PATHSHIFT_PROBE=<carpeta> cargo test probe -- --ignored --nocapture
    #[test]
    #[ignore]
    fn probe_real_folder() {
        let dir = PathBuf::from(std::env::var_os("PATHSHIFT_PROBE").unwrap());
        let start = std::time::Instant::now();
        println!("{:?} en {:?}", find(&dir), start.elapsed());
        println!("dentro: {:?}", running_inside(&dir));
    }
}
