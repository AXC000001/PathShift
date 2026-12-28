//! Una sola ventana de PathShift por usuario.
//!
//! Dos abiertas a la vez pisarían el historial la una a la otra (cada una guarda
//! el suyo entero). La segunda le deja su carpeta a la primera y se cierra.

use std::fs::{self, File, OpenOptions};
use std::io;
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const LOCK: &str = "pathshift.lock";
const REQUEST: &str = "open-request.json";
const ERROR_SHARING_VIOLATION: i32 = 32;

pub enum Instance {
    /// La primera. El archivo queda bloqueado mientras viva (Windows lo suelta
    /// aunque la app se cierre de golpe). `None`: no se pudo bloquear.
    First(#[allow(dead_code)] Option<File>),
    /// Ya hay otra abierta con los mismos datos.
    AlreadyOpen,
}

/// Carpeta de datos (`%LOCALAPPDATA%\PathShift`).
pub fn data_dir() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA").map(|p| PathBuf::from(p).join("PathShift"))
}

pub fn acquire(dir: &Path) -> Instance {
    let lock = fs::create_dir_all(dir)
        .and_then(|()| OpenOptions::new().write(true).create(true).truncate(false).share_mode(0).open(dir.join(LOCK)));
    match lock {
        Ok(file) => {
            // Una petición que nadie recogió ya no vale.
            let _ = clear(dir);
            Instance::First(Some(file))
        }
        Err(e) if e.raw_os_error() == Some(ERROR_SHARING_VIOLATION) => Instance::AlreadyOpen,
        Err(_) => Instance::First(None),
    }
}

/// Como `acquire`, pero espera a que se cierre la otra (al abrirse como administrador).
pub fn take_over(dir: &Path) -> Instance {
    let limit = Instant::now() + Duration::from_secs(15);
    loop {
        match acquire(dir) {
            Instance::AlreadyOpen if Instant::now() < limit => std::thread::sleep(Duration::from_millis(100)),
            other => return other,
        }
    }
}

/// Pide a la ventana abierta que se ponga delante y, si hay carpeta, que la use.
pub fn ask_open(dir: &Path, folder: Option<&Path>) -> io::Result<()> {
    fs::write(dir.join(REQUEST), serde_json::to_vec(&folder).map_err(io::Error::other)?)
}

/// Recoge la petición de otra ventana, si la hay.
pub fn take_request(dir: &Path) -> Option<Option<PathBuf>> {
    // Vacío o a medio escribir: todavía nada.
    let request = serde_json::from_slice(&fs::read(dir.join(REQUEST)).ok()?).ok()?;
    clear(dir).ok()?;
    Some(request)
}

fn clear(dir: &Path) -> io::Result<()> {
    match OpenOptions::new().write(true).open(dir.join(REQUEST)) {
        Ok(f) => f.set_len(0),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::safe_fs::test_util::TempDir;

    #[test]
    fn only_the_first_gets_the_lock() {
        let tmp = TempDir::new();
        let first = acquire(tmp.path());
        assert!(matches!(first, Instance::First(Some(_))));
        assert!(matches!(acquire(tmp.path()), Instance::AlreadyOpen));
        drop(first);
        assert!(matches!(acquire(tmp.path()), Instance::First(Some(_))));
    }

    #[test]
    fn taking_over_waits_for_the_other_window() {
        let tmp = TempDir::new();
        let first = acquire(tmp.path());
        let other = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            drop(first);
        });
        assert!(matches!(take_over(tmp.path()), Instance::First(Some(_))));
        other.join().unwrap();
    }

    #[test]
    fn requests_are_taken_once() {
        let tmp = TempDir::new();
        assert_eq!(take_request(tmp.path()), None);
        ask_open(tmp.path(), Some(Path::new(r"C:\Año\Discord"))).unwrap();
        assert_eq!(take_request(tmp.path()), Some(Some(PathBuf::from(r"C:\Año\Discord"))));
        assert_eq!(take_request(tmp.path()), None);
        ask_open(tmp.path(), None).unwrap();
        assert_eq!(take_request(tmp.path()), Some(None));
        // Al abrir de nuevo, lo que quedó sin recoger se descarta.
        ask_open(tmp.path(), None).unwrap();
        let _lock = acquire(tmp.path());
        assert_eq!(take_request(tmp.path()), None);
    }
}
