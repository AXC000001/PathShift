//! Único módulo autorizado a borrar del disco (ver CLAUDE.md, regla 1).
//!
//! Garantías:
//! - `remove_link` solo borra enlaces (symlinks / junctions), nunca su contenido.
//! - `remove_staging` solo borra carpetas temporales propias de la app y, si
//!   encuentra un enlace dentro, quita el enlace sin entrar en él.
#![allow(clippy::disallowed_methods)]

use std::fmt;
use std::fs;
use std::io;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};

const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x10;
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;

/// Sufijo de las copias en curso; solo esas carpetas puede borrar `remove_staging`.
#[allow(dead_code)] // se usa en el paso "Mover y enlazar"
pub const STAGING_SUFFIX: &str = ".pathshift-partial";

#[derive(Debug)]
pub enum SafeFsError {
    NotALink(PathBuf),
    NotStaging(PathBuf),
    Io(io::Error),
}

impl fmt::Display for SafeFsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SafeFsError::NotALink(p) => {
                write!(f, "{} no es un enlace; no se borra", p.display())
            }
            SafeFsError::NotStaging(p) => write!(
                f,
                "{} no es una copia temporal de PathShift; no se borra",
                p.display()
            ),
            SafeFsError::Io(e) => write!(f, "{e}"),
        }
    }
}

impl From<io::Error> for SafeFsError {
    fn from(e: io::Error) -> Self {
        SafeFsError::Io(e)
    }
}

/// `true` si `path` es un symlink o junction (no sigue el enlace).
pub fn is_link(path: &Path) -> io::Result<bool> {
    let attrs = fs::symlink_metadata(path)?.file_attributes();
    Ok(attrs & FILE_ATTRIBUTE_REPARSE_POINT != 0)
}

/// Borra el enlace `path` sin tocar aquello a lo que apunta.
/// Se niega si `path` es una carpeta o archivo normal.
pub fn remove_link(path: &Path) -> Result<(), SafeFsError> {
    if !is_link(path)? {
        return Err(SafeFsError::NotALink(path.to_path_buf()));
    }
    remove_entry_no_follow(path)?;
    Ok(())
}

/// Borra una copia temporal propia (`*.pathshift-partial`) sin seguir enlaces.
#[allow(dead_code)] // se usa en el paso "Mover y enlazar"
pub fn remove_staging(path: &Path) -> Result<(), SafeFsError> {
    let is_staging = path
        .file_name()
        .is_some_and(|n| n.to_string_lossy().ends_with(STAGING_SUFFIX));
    if !is_staging || is_link(path)? {
        return Err(SafeFsError::NotStaging(path.to_path_buf()));
    }
    remove_tree_no_follow(path)?;
    Ok(())
}

/// Borra una sola entrada. Si es un enlace, borra solo el enlace.
fn remove_entry_no_follow(path: &Path) -> io::Result<()> {
    let attrs = fs::symlink_metadata(path)?.file_attributes();
    if attrs & FILE_ATTRIBUTE_DIRECTORY != 0 {
        // Para symlinks de carpeta y junctions, RemoveDirectory quita solo el enlace.
        fs::remove_dir(path)
    } else {
        fs::remove_file(path)
    }
}

/// Borrado recursivo que nunca entra en enlaces: los quita como entradas.
#[allow(dead_code)] // se usa en el paso "Mover y enlazar"
fn remove_tree_no_follow(path: &Path) -> io::Result<()> {
    let attrs = fs::symlink_metadata(path)?.file_attributes();
    let is_real_dir =
        attrs & FILE_ATTRIBUTE_DIRECTORY != 0 && attrs & FILE_ATTRIBUTE_REPARSE_POINT == 0;
    if is_real_dir {
        for entry in fs::read_dir(path)? {
            remove_tree_no_follow(&entry?.path())?;
        }
    }
    remove_entry_no_follow(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    /// Carpeta temporal única que se limpia sola (sin seguir enlaces).
    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            static N: AtomicU32 = AtomicU32::new(0);
            let p = std::env::temp_dir().join(format!(
                "pathshift-test-{}-{}",
                std::process::id(),
                N.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir_all(&p).unwrap();
            TempDir(p)
        }
        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = remove_tree_no_follow(&self.0);
        }
    }

    /// Carpeta con un archivo "valioso" que ningún borrado debe tocar.
    fn precious_dir(root: &Path) -> (PathBuf, PathBuf) {
        let dir = root.join("datos-reales");
        fs::create_dir(&dir).unwrap();
        let file = dir.join("importante.txt");
        fs::write(&file, b"no me borres").unwrap();
        (dir, file)
    }

    #[test]
    fn remove_link_refuses_real_dir() {
        let tmp = TempDir::new();
        let (dir, file) = precious_dir(tmp.path());
        assert!(matches!(remove_link(&dir), Err(SafeFsError::NotALink(_))));
        assert!(file.exists());
    }

    #[test]
    fn remove_link_refuses_real_file() {
        let tmp = TempDir::new();
        let (_, file) = precious_dir(tmp.path());
        assert!(matches!(remove_link(&file), Err(SafeFsError::NotALink(_))));
        assert!(file.exists());
    }

    #[test]
    fn remove_link_removes_only_the_junction() {
        let tmp = TempDir::new();
        let (dir, file) = precious_dir(tmp.path());
        let link = tmp.path().join("enlace");
        junction::create(&dir, &link).unwrap();
        assert!(is_link(&link).unwrap());
        assert!(link.join("importante.txt").exists());

        remove_link(&link).unwrap();

        assert!(fs::symlink_metadata(&link).is_err(), "el enlace debe desaparecer");
        assert_eq!(fs::read(&file).unwrap(), b"no me borres");
    }

    #[test]
    fn remove_staging_refuses_wrong_suffix() {
        let tmp = TempDir::new();
        let (dir, file) = precious_dir(tmp.path());
        assert!(matches!(remove_staging(&dir), Err(SafeFsError::NotStaging(_))));
        assert!(file.exists());
    }

    #[test]
    fn remove_staging_refuses_when_staging_is_a_link() {
        let tmp = TempDir::new();
        let (dir, file) = precious_dir(tmp.path());
        let link = tmp.path().join(format!("x{STAGING_SUFFIX}"));
        junction::create(&dir, &link).unwrap();
        assert!(matches!(remove_staging(&link), Err(SafeFsError::NotStaging(_))));
        assert!(file.exists());
    }

    #[test]
    fn remove_staging_never_follows_inner_links() {
        let tmp = TempDir::new();
        let (dir, file) = precious_dir(tmp.path());

        let staging = tmp.path().join(format!("Discord{STAGING_SUFFIX}"));
        fs::create_dir_all(staging.join("sub")).unwrap();
        fs::write(staging.join("sub").join("copia.bin"), b"copia").unwrap();
        // Un enlace dentro de la copia que apunta a datos reales de fuera.
        junction::create(&dir, staging.join("sub").join("trampa")).unwrap();

        remove_staging(&staging).unwrap();

        assert!(!staging.exists(), "la copia temporal debe desaparecer");
        assert_eq!(fs::read(&file).unwrap(), b"no me borres");
    }
}
