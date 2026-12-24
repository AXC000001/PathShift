//! Carpeta donde PathShift guarda los ajustes y el historial.
//!
//! De fábrica, `%LOCALAPPDATA%\PathShift`. Si el usuario elige otra, ahí queda solo
//! `location.json`, que dice dónde está. El bloqueo de «una sola ventana» no se
//! mueve nunca (`instance`).

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::i18n::t;
use super::preflight::same_path;
use crate::tr;

const POINTER: &str = "location.json";
pub const JOURNAL: &str = "journal.json";
pub const SETTINGS: &str = "settings.json";
/// Lo que se lleva de una carpeta a otra.
const FILES: [&str; 2] = [JOURNAL, SETTINGS];

#[derive(Serialize, Deserialize, Default)]
struct Location {
    folder: Option<PathBuf>,
}

/// La de fábrica.
pub fn home() -> Option<PathBuf> {
    super::instance::data_dir()
}

/// La que está en uso, o por qué no se puede usar.
pub fn current() -> Result<PathBuf, String> {
    let home = home().ok_or_else(|| t("no se encontró la carpeta %LOCALAPPDATA%", "the %LOCALAPPDATA% folder was not found").to_owned())?;
    current_in(&home)
}

/// Un archivo de datos, si la carpeta está disponible.
pub fn file(name: &str) -> Option<PathBuf> {
    current().ok().map(|dir| dir.join(name))
}

fn current_in(home: &Path) -> Result<PathBuf, String> {
    match chosen(home)? {
        None => Ok(home.to_path_buf()),
        // Nunca se empieza de cero en silencio: el historial está en ese disco.
        Some(dir) if !dir.is_dir() => Err(tr!(
            "la carpeta de datos {} no está disponible; conecta ese disco", "the data folder {} is not available; connect that drive",
            dir.display()
        )),
        Some(dir) => Ok(dir),
    }
}

/// Carpeta elegida por el usuario (`None` = la de fábrica).
fn chosen(home: &Path) -> Result<Option<PathBuf>, String> {
    let bytes = match fs::read(home.join(POINTER)) {
        Ok(b) => b,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.to_string()),
    };
    serde_json::from_slice::<Location>(&bytes)
        .map(|l| l.folder)
        .map_err(|e| tr!("{} está dañado: {e}", "{} is damaged: {e}", home.join(POINTER).display()))
}

/// Qué pasó al cambiar de carpeta.
#[derive(Debug, PartialEq)]
pub enum Change {
    /// Los datos se copiaron.
    Moved(PathBuf),
    /// Allí ya había datos de PathShift: no se tocó nada. Hay que decidir.
    AlreadyThere(PathBuf),
}

/// Lleva los datos a `picked` (dentro de una carpeta «PathShift»).
pub fn move_to(picked: &Path) -> Result<Change, String> {
    let home = home().ok_or_else(|| t("no se encontró la carpeta %LOCALAPPDATA%", "the %LOCALAPPDATA% folder was not found").to_owned())?;
    move_in(&home, &named(picked))
}

/// Empieza a usar los datos que ya hay en `dir`, sin copiar ni cambiar nada.
pub fn adopt(dir: &Path) -> Result<(), String> {
    let home = home().ok_or_else(|| t("no se encontró la carpeta %LOCALAPPDATA%", "the %LOCALAPPDATA% folder was not found").to_owned())?;
    point_to(&home, dir).map_err(|e| e.to_string())
}

/// `D:\Cosas` -> `D:\Cosas\PathShift` (para no mezclar los archivos con otros).
fn named(picked: &Path) -> PathBuf {
    match picked.file_name() {
        Some(n) if n.eq_ignore_ascii_case("PathShift") => picked.to_path_buf(),
        _ => picked.join("PathShift"),
    }
}

fn move_in(home: &Path, new: &Path) -> Result<Change, String> {
    let old = current_in(home)?;
    if same_path(&old, new) {
        return Ok(Change::Moved(old));
    }
    if FILES.iter().any(|f| new.join(f).exists()) {
        return Ok(Change::AlreadyThere(new.to_path_buf()));
    }
    let copy = || -> io::Result<()> {
        fs::create_dir_all(new)?;
        for f in FILES {
            let bytes = match fs::read(old.join(f)) {
                Ok(b) => b,
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                Err(e) => return Err(e),
            };
            fs::write(new.join(f), &bytes)?;
            if fs::read(new.join(f))? != bytes {
                return Err(io::Error::other(t("la copia no coincide", "the copy does not match")));
            }
        }
        point_to(home, new)
    };
    copy().map_err(|e| e.to_string())?;
    // Desde aquí mandan los nuevos. Los de antes quedan con otro nombre, por si acaso.
    for f in FILES {
        let _ = fs::rename(old.join(f), old.join(format!("{f}.old")));
    }
    Ok(Change::Moved(new.to_path_buf()))
}

fn point_to(home: &Path, dir: &Path) -> io::Result<()> {
    let folder = (!same_path(home, dir)).then(|| dir.to_path_buf());
    fs::create_dir_all(home)?;
    let tmp = home.join("location.json.tmp");
    fs::write(&tmp, serde_json::to_vec_pretty(&Location { folder }).map_err(io::Error::other)?)?;
    fs::rename(tmp, home.join(POINTER))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::safe_fs::test_util::TempDir;

    #[test]
    fn data_moves_and_comes_back() {
        let tmp = TempDir::new();
        let (home, other) = (tmp.path().join("home"), tmp.path().join("disco"));
        fs::create_dir_all(&home).unwrap();
        assert_eq!(current_in(&home), Ok(home.clone()));
        fs::write(home.join(JOURNAL), "[1]").unwrap();
        fs::write(home.join(SETTINGS), "{}").unwrap();

        let new = named(&other);
        assert_eq!(new, other.join("PathShift"));
        assert_eq!(move_in(&home, &new), Ok(Change::Moved(new.clone())));
        assert_eq!(current_in(&home), Ok(new.clone()));
        assert_eq!(fs::read(new.join(JOURNAL)).unwrap(), b"[1]");
        assert!(!home.join(JOURNAL).exists() && home.join("journal.json.old").exists());

        fs::write(new.join(JOURNAL), "[1,2]").unwrap();
        assert_eq!(move_in(&home, &home), Ok(Change::Moved(home.clone())));
        assert_eq!(current_in(&home), Ok(home.clone()));
        assert_eq!(fs::read(home.join(JOURNAL)).unwrap(), b"[1,2]");
    }

    #[test]
    fn existing_data_is_never_overwritten() {
        let tmp = TempDir::new();
        let (home, new) = (tmp.path().join("home"), tmp.path().join("PathShift"));
        fs::create_dir_all(&home).unwrap();
        fs::create_dir_all(&new).unwrap();
        fs::write(home.join(JOURNAL), "[1]").unwrap();
        fs::write(new.join(JOURNAL), "[7]").unwrap();
        assert_eq!(move_in(&home, &new), Ok(Change::AlreadyThere(new.clone())));
        assert_eq!(current_in(&home), Ok(home.clone()));
        assert_eq!(fs::read(new.join(JOURNAL)).unwrap(), b"[7]");
        point_to(&home, &new).unwrap();
        assert_eq!(current_in(&home), Ok(new));
    }

    #[test]
    fn a_missing_drive_is_an_error_not_an_empty_history() {
        let tmp = TempDir::new();
        let home = tmp.path().join("home");
        point_to(&home, Path::new(r"Z:\no\existe\PathShift")).unwrap();
        assert!(current_in(&home).unwrap_err().contains(r"Z:\no\existe"));
        assert!(move_in(&home, &tmp.path().join("PathShift")).is_err());
        fs::write(home.join(POINTER), "{ roto").unwrap();
        assert!(current_in(&home).is_err());
    }
}
