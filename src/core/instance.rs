//! Una sola ventana de PathShift por usuario.
//!
//! Dos abiertas a la vez pisarían el historial la una a la otra (cada una guarda
//! el suyo entero). La segunda le deja su carpeta a la primera y se cierra.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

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
        Ok(file) => Instance::First(Some(file)),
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

/// Lo que pide otra ventana antes de cerrarse. Una por línea: con varias carpetas elegidas en
/// el Explorador, Windows abre PathShift una vez por cada una, casi a la vez.
#[derive(Serialize, Deserialize)]
struct Request {
    /// Cuándo se pidió, en segundos.
    at: u64,
    folder: Option<PathBuf>,
}

/// Una petición que nadie recogió en este tiempo ya no vale.
const FRESH: u64 = 30;

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// El archivo de peticiones, solo para nosotros: espera a que otro PathShift lo suelte.
fn requests(dir: &Path) -> io::Result<File> {
    let limit = Instant::now() + Duration::from_secs(10);
    loop {
        match OpenOptions::new().read(true).write(true).create(true).truncate(false).share_mode(0).open(dir.join(REQUEST)) {
            Err(e) if e.raw_os_error() == Some(ERROR_SHARING_VIOLATION) && Instant::now() < limit => {
                std::thread::sleep(Duration::from_millis(5));
            }
            other => return other,
        }
    }
}

/// Pide a la ventana abierta que se ponga delante y, si hay carpeta, que la añada.
pub fn ask_open(dir: &Path, folder: Option<&Path>) -> io::Result<()> {
    ask_at(dir, folder, now())
}

fn ask_at(dir: &Path, folder: Option<&Path>, at: u64) -> io::Result<()> {
    let mut line = serde_json::to_vec(&Request { at, folder: folder.map(Path::to_path_buf) }).map_err(io::Error::other)?;
    line.push(b'\n');
    let mut file = requests(dir)?;
    file.seek(SeekFrom::End(0))?;
    file.write_all(&line)
}

/// Recoge lo que pidieron otras ventanas: las carpetas, o ninguna si solo hay que ponerse
/// delante. `None`: nadie pidió nada.
pub fn take_requests(dir: &Path) -> Option<Vec<PathBuf>> {
    if fs::metadata(dir.join(REQUEST)).map_or(0, |m| m.len()) == 0 {
        return None;
    }
    let mut file = requests(dir).ok()?;
    let mut text = Vec::new();
    file.read_to_end(&mut text).ok()?;
    file.set_len(0).ok()?;
    let oldest = now().saturating_sub(FRESH);
    let asked: Vec<Request> = text.split(|b| *b == b'\n').filter_map(|l| serde_json::from_slice(l).ok()).filter(|r: &Request| r.at >= oldest).collect();
    (!asked.is_empty()).then(|| asked.into_iter().filter_map(|r| r.folder).collect())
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
        assert_eq!(take_requests(tmp.path()), None);
        ask_open(tmp.path(), None).unwrap();
        assert_eq!(take_requests(tmp.path()), Some(vec![]));
        assert_eq!(take_requests(tmp.path()), None);
        // Una que nadie recogió no aparece al abrir PathShift otro día.
        ask_at(tmp.path(), Some(Path::new(r"C:\Vieja")), now() - FRESH - 1).unwrap();
        ask_open(tmp.path(), Some(Path::new(r"C:\Año\Discord"))).unwrap();
        // La primera ventana puede estar abriéndose todavía.
        let _lock = acquire(tmp.path());
        assert_eq!(take_requests(tmp.path()), Some(vec![PathBuf::from(r"C:\Año\Discord")]));
        ask_at(tmp.path(), None, 0).unwrap();
        assert_eq!(take_requests(tmp.path()), None);
    }

    /// Como al elegir muchas en el Explorador: llegan a la vez y no se pierde ninguna.
    #[test]
    fn many_windows_can_ask_at_once() {
        let tmp = TempDir::new();
        let dir = tmp.path();
        let mut got = std::thread::scope(|s| {
            let asking: Vec<_> = (0..40).map(|n| s.spawn(move || ask_open(dir, Some(Path::new(&format!(r"C:\{n}")))).unwrap())).collect();
            let mut got = Vec::new();
            while !asking.iter().all(|t| t.is_finished()) {
                got.extend(take_requests(dir).into_iter().flatten());
                // La app mira cada 300 ms.
                std::thread::sleep(Duration::from_millis(20));
            }
            got
        });
        got.extend(take_requests(dir).into_iter().flatten());
        got.sort();
        let mut all: Vec<_> = (0..40).map(|n| PathBuf::from(format!(r"C:\{n}"))).collect();
        all.sort();
        assert_eq!(got, all);
    }
}
