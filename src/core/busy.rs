//! ¿Qué programa tiene abierta una carpeta? SOLO LECTURA.
//!
//! Windows no deja renombrar una carpeta si algo de dentro está abierto (un
//! archivo, una subcarpeta o la «carpeta de trabajo» de un programa), y ese es
//! justo el paso «apartar original». Se busca en dos fases porque preguntar por
//! los procesos cuesta ~9 ms por elemento: primero una prueba rápida a todo
//! (`is_open`) y solo de lo ocupado se pregunta quién lo tiene (`users_of`).

use std::fs;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use walkdir::WalkDir;
use windows_sys::Wdk::Storage::FileSystem::{FileProcessIdsUsingFileInformation, NtQueryInformationFile};
use windows_sys::Win32::Foundation::{CloseHandle, ERROR_ACCESS_DENIED, ERROR_SHARING_VIOLATION};
use windows_sys::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW, DELETE, FILE_ADD_SUBDIRECTORY, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_FLAG_OPEN_REPARSE_POINT, FILE_LIST_DIRECTORY, FILE_READ_ATTRIBUTES,
};
use windows_sys::Win32::System::ProcessStatus::K32EnumProcesses;
use windows_sys::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows_sys::Win32::System::IO::IO_STATUS_BLOCK;

use super::i18n::t;
use super::program::Program;
use super::preflight::{strip_verbatim, verbatim};
use crate::tr;

/// Con estos hallazgos basta para nombrar a los culpables; el resto no se guarda.
const MAX_OPEN: usize = 24;

/// El proceso «System» de Windows siempre tiene este número.
const SYSTEM_PID: u32 = 4;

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
        self.programs.iter().any(Program::changed) || (!self.example.as_os_str().is_empty() && !is_open(&self.example))
    }

    /// Qué pasa y qué hacer, en una frase o dos.
    pub fn explain(&self) -> String {
        let example = strip_verbatim(&self.example);
        let example = example.display();
        let mut msg = if self.programs.is_empty() {
            tr!(
                "Un programa tiene abierta esta carpeta (p. ej. {example}), pero Windows no dice cuál.",
                "A program has this folder open (e.g. {example}), but Windows does not say which one."
            )
        } else {
            tr!(
                "La carpeta está en uso por: {} (p. ej. {example}).",
                "The folder is in use by: {} (e.g. {example}).",
                names(&self.programs)
            )
        };
        msg.push(' ');
        msg.push_str(if self.system {
            t(
                "Cierra los programas que usen esta carpeta (mira junto al reloj); si sigue igual, reinicia Windows.",
                "Close the programs that use this folder (check next to the clock); if nothing changes, restart Windows.",
            )
        } else {
            t(
                "Ciérralo del todo (mira también junto al reloj) y vuelve a intentarlo.",
                "Close it completely (also check next to the clock) and try again.",
            )
        });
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

/// ¿Se puede leer `path`, y está libre? Se intenta abrir sin compartir: si otro ya lo
/// tiene, Windows lo niega. Se cierra al instante y no se lee ni cambia nada.
/// Cualquier otro error (ya no existe…) cuenta como libre.
pub fn access(path: &Path) -> Access {
    let opened = fs::OpenOptions::new()
        .access_mode(FILE_LIST_DIRECTORY) // en archivos equivale a «leer datos»
        .share_mode(0)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path);
    match opened.err().and_then(|e| e.raw_os_error()).map(|code| code as u32) {
        Some(ERROR_SHARING_VIOLATION) => Access::Open,
        Some(ERROR_ACCESS_DENIED) => Access::Denied,
        _ => Access::Free,
    }
}

/// ¿Alguien tiene abierto `path`?
pub fn is_open(path: &Path) -> bool {
    access(path) == Access::Open
}

/// ¿Dejaría Windows cambiarle el nombre a la carpeta `path`? Hace falta permiso sobre
/// ella y para crear carpetas a su lado. Solo pregunta: no cambia nada.
pub fn may_rename(path: &Path) -> bool {
    allowed(path, DELETE) && path.parent().is_none_or(may_create_in)
}

/// ¿Dejaría Windows crear carpetas dentro de `dir`?
pub fn may_create_in(dir: &Path) -> bool {
    allowed(dir, FILE_ADD_SUBDIRECTORY)
}

/// Solo un «acceso denegado» cuenta como que no: lo demás ya se mira aparte.
fn allowed(path: &Path, permission: u32) -> bool {
    !fs::OpenOptions::new()
        .access_mode(permission)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
        .is_err_and(|e| e.raw_os_error() == Some(ERROR_ACCESS_DENIED as i32))
}

/// De lo que parecía abierto, qué sigue abierto y quién lo tiene. Espera un
/// momento antes: el antivirus o el indexador abren archivos solo un instante.
pub fn confirm(mut open: Vec<PathBuf>) -> Option<Busy> {
    if open.is_empty() {
        return None;
    }
    std::thread::sleep(Duration::from_millis(400));
    open.retain(|p| is_open(p));
    let mut busy = Busy {
        example: open.first()?.clone(),
        ..Default::default()
    };
    let mut pids: Vec<u32> = open.iter().flat_map(|p| users_of(p)).collect();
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
    let mut open = Vec::new();
    for entry in walk(&verbatim(root)).into_iter().filter_map(Result::ok) {
        if !entry.file_type().is_symlink() && is_open(entry.path()) {
            note(&mut open, entry.path());
        }
    }
    confirm(open)
}

/// Programas en marcha cuyo .exe está dentro de `root`. No impiden mover la
/// carpeta por sí solos, pero pueden estar escribiendo en ella.
pub fn running_inside(root: &Path) -> Vec<Program> {
    let mut pids = vec![0u32; 8192];
    let mut used = 0u32;
    // SAFETY: el tamaño en bytes corresponde al búfer; `used` es válido.
    let ok = unsafe { K32EnumProcesses(pids.as_mut_ptr(), (pids.len() * 4) as u32, &mut used) };
    if ok == 0 {
        return Vec::new();
    }
    pids.truncate(used as usize / 4);
    pids.retain(|pid| exe_of(*pid).is_some_and(|exe| super::preflight::is_inside(&exe, root)));
    Program::group(pids)
}

/// Procesos que tienen abierto `path` ahora mismo (vacío si no se puede saber).
fn users_of(path: &Path) -> Vec<u32> {
    let Ok(file) = fs::OpenOptions::new()
        .access_mode(FILE_READ_ATTRIBUTES)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
    else {
        return Vec::new();
    };
    // Formato: cuántos (u32, alineado a usize) y luego esa cantidad de usize.
    let mut buf = vec![0usize; 1024];
    // SAFETY: IO_STATUS_BLOCK es un struct C que admite ceros.
    let mut io: IO_STATUS_BLOCK = unsafe { std::mem::zeroed() };
    // SAFETY: `file` sigue abierto; el búfer está alineado a usize y se pasa su
    // tamaño real en bytes.
    let status = unsafe {
        NtQueryInformationFile(
            file.as_raw_handle(),
            &mut io,
            buf.as_mut_ptr().cast(),
            std::mem::size_of_val(buf.as_slice()) as u32,
            FileProcessIdsUsingFileInformation,
        )
    };
    if status != 0 {
        return Vec::new();
    }
    let count = buf[0] as u32 as usize;
    buf[1..].iter().take(count).map(|pid| *pid as u32).collect()
}

pub(super) fn program_name(pid: u32) -> String {
    if pid == SYSTEM_PID {
        return "Windows (System)".to_owned();
    }
    match exe_of(pid) {
        Some(exe) => display_name(&exe),
        None => tr!("un programa protegido (proceso {pid})", "a protected program (process {pid})"),
    }
}

/// Ruta del .exe de un proceso.
pub(super) fn exe_of(pid: u32) -> Option<PathBuf> {
    if pid == 0 {
        return None;
    }
    let mut buf = vec![0u16; 32768];
    let mut len = buf.len() as u32;
    // SAFETY: el handle se comprueba y se cierra; `len` es la capacidad del búfer.
    let ok = unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return None;
        }
        let ok = QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut len);
        CloseHandle(h);
        ok
    };
    (ok != 0).then(|| PathBuf::from(std::ffi::OsString::from_wide(&buf[..len as usize])))
}

/// «Google Chrome (chrome.exe)», o solo «chrome.exe» si no trae descripción.
fn display_name(exe: &Path) -> String {
    let file = exe.file_name().unwrap_or_default().to_string_lossy().into_owned();
    match description(exe) {
        Some(d) if !d.eq_ignore_ascii_case(&file) => format!("{d} ({file})"),
        _ => file,
    }
}

/// Descripción que el .exe lleva dentro (la que enseña el Administrador de tareas).
fn description(exe: &Path) -> Option<String> {
    let wide: Vec<u16> = exe.as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: `wide` termina en 0 y el búfer tiene el tamaño que pide Windows.
    let data = unsafe {
        let size = GetFileVersionInfoSizeW(wide.as_ptr(), std::ptr::null_mut());
        if size == 0 {
            return None;
        }
        let mut data = vec![0u8; size as usize];
        if GetFileVersionInfoW(wide.as_ptr(), 0, size, data.as_mut_ptr().cast()) == 0 {
            return None;
        }
        data
    };
    // Primer idioma que declara el archivo: dos u16 (idioma y codificación).
    let langs = version_value(&data, r"\VarFileInfo\Translation", 1)?;
    let [a, b, c, d] = *langs.first_chunk::<4>()?;
    let (lang, page) = (u16::from_le_bytes([a, b]), u16::from_le_bytes([c, d]));
    let raw = version_value(&data, &format!(r"\StringFileInfo\{lang:04x}{page:04x}\FileDescription"), 2)?;
    let text: Vec<u16> = raw.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect();
    let text = String::from_utf16_lossy(&text);
    let text = text.trim_matches(['\0', ' ']);
    (!text.is_empty()).then(|| text.to_owned())
}

/// Un valor del bloque de versión. `unit`: bytes por unidad de la longitud que
/// da Windows (los textos se cuentan en caracteres de 2 bytes).
fn version_value<'a>(data: &'a [u8], key: &str, unit: usize) -> Option<&'a [u8]> {
    let key: Vec<u16> = key.encode_utf16().chain([0]).collect();
    let (mut ptr, mut len) = (std::ptr::null_mut(), 0u32);
    // SAFETY: `data` es un bloque de GetFileVersionInfoW y `key` termina en 0.
    let ok = unsafe { VerQueryValueW(data.as_ptr().cast(), key.as_ptr(), &mut ptr, &mut len) };
    if ok == 0 || ptr.is_null() {
        return None;
    }
    // El puntero cae dentro de `data`: se pasa a un trozo comprobado.
    let start = (ptr as usize).checked_sub(data.as_ptr() as usize)?;
    data.get(start..start + len as usize * unit)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::safe_fs::test_util::{precious_dir, TempDir};
    use std::process::{Command, Stdio};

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
        let exe = dir.join("miapp.exe");
        let windir = PathBuf::from(std::env::var_os("SystemRoot").unwrap());
        fs::copy(windir.join(r"System32\cmd.exe"), &exe).unwrap();
        let mut child = Command::new(&exe)
            .current_dir(&dir)
            .stdin(Stdio::piped()) // espera órdenes: sigue vivo hasta matarlo
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        // Recién lanzado aún no ha entrado en su carpeta de trabajo.
        let start = std::time::Instant::now();
        while !is_open(&dir) && start.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(5));
        }
        let (busy, inside) = (find(&dir), running_inside(&dir));
        let renamed = fs::rename(&dir, tmp.path().join("otra"));
        child.kill().unwrap();
        child.wait().unwrap();
        assert!(renamed.is_err(), "Windows no debe dejar renombrarla");
        let busy = busy.expect("la carpeta de trabajo cuenta como abierta");
        assert!(busy.programs.iter().any(|p| p.name.contains("miapp.exe")), "{busy:?}");
        assert!(inside.iter().any(|p| p.name.contains("miapp.exe")), "{inside:?}");
    }

    #[test]
    fn reads_the_description_of_an_exe() {
        let windir = PathBuf::from(std::env::var_os("SystemRoot").unwrap());
        let name = display_name(&windir.join("explorer.exe"));
        assert!(name.ends_with("(explorer.exe)"), "{name}");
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
