//! Qué permisos hay sobre algo y quién lo tiene abierto. Solo pregunta: no lee ni cambia nada.
//!
//! Linux deja apartar una carpeta con algo abierto dentro, y quien lo tenga sigue escribiendo en ella sin enterarse. Por
//! eso se mira en `/proc`, donde cada proceso enseña lo suyo. Lo de otros usuarios no se deja ver: esos cambios los
//! descubren `copier::Seen` y la marca del respaldo.

use std::ffi::OsStr;
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use rustix::fs::{accessat, Access as Want, AtFlags, CWD};
use rustix::io::Errno;
use rustix::process::geteuid;

use super::mounts::unescape;
use super::paths::real;
use super::processes::{running, SYSTEM_PID};
use crate::core::busy::Access;

/// ¿Impide el sistema apartar una carpeta con algo abierto dentro? Aquí no: hay que mirarlo antes y después.
pub const BLOCKS_RENAME: bool = false;

/// ¿Se puede leer `path`? Aquí no se sabe si está abierto: para eso, `all_open`. Lo que ya no existe cuenta como libre.
pub fn access(path: &Path) -> Access {
    let want = if path.is_dir() { Want::READ_OK | Want::EXEC_OK } else { Want::READ_OK };
    if allowed(path, want) { Access::Free } else { Access::Denied }
}

/// ¿Dejaría Linux cambiarle el nombre a la carpeta `path`? El nombre es de la que la contiene; si esa es de todos, como
/// `/tmp`, solo deja al dueño.
pub fn may_rename(path: &Path) -> bool {
    const STICKY: u32 = 0o1000;
    let Some(parent) = path.parent() else { return false };
    let me = geteuid().as_raw();
    let mine = match (fs::metadata(parent), fs::symlink_metadata(path)) {
        (Ok(p), Ok(it)) => p.mode() & STICKY == 0 || me == 0 || me == p.uid() || me == it.uid(),
        _ => true,
    };
    // Al cambiar de carpeta se reescribe su «..»: también hace falta poder escribir en ella.
    mine && may_create_in(parent) && allowed(path, Want::WRITE_OK)
}

/// ¿Dejaría Linux crear carpetas dentro de `dir`?
pub fn may_create_in(dir: &Path) -> bool {
    allowed(dir, Want::WRITE_OK | Want::EXEC_OK)
}

/// Solo cuentan como que no la falta de permiso y un disco que no deja escribir: lo demás ya se mira aparte.
fn allowed(path: &Path, want: Want) -> bool {
    !matches!(accessat(CWD, path, want, AtFlags::EACCESS), Err(Errno::ACCESS | Errno::PERM | Errno::ROFS))
}

/// Lo que hay abierto dentro de `root`.
pub fn all_open(root: &Path) -> Option<Vec<PathBuf>> {
    Some(who_has(root, Vec::new()).into_iter().map(|(path, _)| path).collect())
}

/// Qué hay abierto dentro de `root` y qué procesos lo tienen, en un solo repaso: unos pocos de cada uno bastan para
/// nombrarlos a todos. No se mira solo lo visto antes: pudo ser cosa de un instante, y tapar lo que sigue abierto.
pub fn who_has(root: &Path, _seen: Vec<PathBuf>) -> Vec<(PathBuf, Vec<u32>)> {
    const EACH: usize = 3;
    let root = real(root);
    let mut all: Vec<(PathBuf, Vec<u32>)> = Vec::new();
    for pid in holders() {
        for open in opened_by(pid).filter(|p| p.starts_with(&root) && !deleted(p)).take(EACH) {
            match all.iter_mut().find(|(p, _)| *p == open) {
                Some((_, pids)) => pids.push(pid),
                None => all.push((open, vec![pid])),
            }
        }
    }
    all.sort_unstable();
    all
}

/// ¿Lo sigue teniendo alguno de esos procesos?
pub fn still_open(path: &Path, pids: &[u32]) -> bool {
    pids.iter().any(|pid| opened_by(*pid).any(|open| open == path))
}

/// Quién puede tener algo abierto: los procesos y el propio Linux.
fn holders() -> impl Iterator<Item = u32> {
    running().into_iter().chain([SYSTEM_PID])
}

/// Lo que tiene abierto un proceso: archivos, la carpeta donde trabaja y los archivos que edita como si fueran memoria
/// (bases de datos, navegadores), que pueden estar ya cerrados y seguir cambiando.
fn opened_by(pid: u32) -> Box<dyn Iterator<Item = PathBuf>> {
    if pid == SYSTEM_PID {
        return Box::new(by_system().into_iter());
    }
    let own = PathBuf::from(format!("/proc/{pid}"));
    let files = fs::read_dir(own.join("fd")).into_iter().flatten().flatten().map(|e| e.path());
    let links = files.chain([own.join("cwd"), own.join("root")]).filter_map(|link| fs::read_link(link).ok());
    // Se lee solo si hace falta: la de un navegador es larga.
    let memory = std::iter::once(own.join("maps")).flat_map(|maps| {
        let text = fs::read(maps).unwrap_or_default();
        text.split(|b| *b == b'\n').filter_map(shared).collect::<Vec<_>>()
    });
    Box::new(links.chain(memory).filter(|p| p.is_absolute()))
}

/// `7f00-7f01 rw-s 00000000 08:01 1234   /donde/está`: lo que se escribe ahí (`w`) va al archivo (`s`).
fn shared(line: &[u8]) -> Option<PathBuf> {
    let how = line.split(|b| *b == b' ').nth(1)?;
    let at = line.iter().position(|b| *b == b'/')?;
    (how.get(1) == Some(&b'w') && how.get(3) == Some(&b's')).then(|| OsStr::from_bytes(&line[at..]).into())
}

/// Lo que usa Linux sin que haya un programa: discos guardados en un archivo y memoria en disco.
fn by_system() -> Vec<PathBuf> {
    let images = fs::read_dir("/sys/block").into_iter().flatten().flatten().filter_map(|e| fs::read(e.path().join("loop/backing_file")).ok());
    let swaps = fs::read("/proc/swaps").unwrap_or_default();
    let swaps = swaps.split(|b| *b == b'\n').skip(1).filter_map(|line| line.split(u8::is_ascii_whitespace).next().map(|w| unescape(w).into()));
    images.map(|text| OsStr::from_bytes(text.trim_ascii_end()).into()).chain(swaps).collect()
}

/// Borrado mientras alguien lo tenía abierto: ya no está en la carpeta, y Linux se lo añade al nombre.
fn deleted(path: &Path) -> bool {
    path.as_os_str().as_bytes().ends_with(b" (deleted)") && fs::symlink_metadata(path).is_err()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::safe_fs::test_util::{precious_dir, TempDir};
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn permissions_are_known_before_trying() {
        if geteuid().is_root() {
            return; // al administrador se le deja todo
        }
        let tmp = TempDir::new();
        let (dir, file) = precious_dir(tmp.path());
        let set = |p: &Path, mode| fs::set_permissions(p, fs::Permissions::from_mode(mode)).unwrap();
        assert!(access(&file) == Access::Free && access(&dir) == Access::Free && may_rename(&dir) && may_create_in(&dir));
        assert_eq!(access(&dir.join("no-existe")), Access::Free);
        set(&file, 0o000);
        assert_eq!(access(&file), Access::Denied);
        set(&dir, 0o500);
        assert!(!may_create_in(&dir) && !may_rename(&dir) && !may_rename(&dir.join("x")));
        set(&dir, 0o700);
        // De otro, dentro de una carpeta de todos.
        assert!(!may_rename(Path::new("/tmp")) && !may_rename(Path::new("/etc")));
    }

    #[test]
    fn what_is_open_is_found_with_its_owner() {
        let tmp = TempDir::new();
        let (dir, file) = precious_dir(tmp.path());
        let (dir, file) = (real(&dir), real(&file));
        let me = std::process::id();
        assert_eq!(all_open(&dir).unwrap(), Vec::<PathBuf>::new());
        let held = fs::File::open(&file).unwrap();
        assert_eq!(all_open(&dir).unwrap(), std::slice::from_ref(&file));
        assert_eq!(who_has(&dir, vec![dir.join("ya cerrado")]), [(file.clone(), vec![me])], "no solo lo que se vio antes");
        assert!(still_open(&file, &[me]) && !still_open(&file, &[SYSTEM_PID]));
        // La carpeta cambia de nombre y él sigue ahí: por eso hay que volver a mirar.
        let aside = tmp.path().join("aparte");
        fs::rename(&dir, &aside).unwrap();
        assert_eq!(all_open(&aside).unwrap(), [real(&aside).join("importante.txt")]);
        assert!(!still_open(&file, &[me]));
        drop(held);
        assert_eq!(all_open(&aside).unwrap(), Vec::<PathBuf>::new());
    }

    #[test]
    fn what_was_deleted_does_not_count_but_a_name_like_that_does() {
        let tmp = TempDir::new();
        let (gone, odd) = (tmp.path().join("se fue"), tmp.path().join("raro (deleted)"));
        let held = [&gone, &odd].map(|p| fs::File::create(p).unwrap());
        crate::core::safe_fs::test_util::remove_file(&gone);
        assert_eq!(all_open(tmp.path()).unwrap(), [real(&odd)]);
        drop(held);
    }

    #[test]
    fn files_edited_as_memory_are_recognised() {
        let line = |how: &str| shared(format!("7f1c2000-7f1c3000 {how} 00000000 08:01 1234      /home/ana/mis datos/base.db").as_bytes());
        assert_eq!(line("rw-s"), Some("/home/ana/mis datos/base.db".into()));
        assert!(line("r--s").is_none() && line("rw-p").is_none() && line("r-xp").is_none());
        assert!(shared(b"7ffc-7ffd rw-p 00000000 00:00 0    [stack]").is_none() && shared(b"").is_none());
    }
}
