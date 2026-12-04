//! Único módulo autorizado a borrar del disco (ver CLAUDE.md, regla 1).
//!
//! Garantías:
//! - `remove_link` solo borra enlaces (symlinks / junctions), nunca su contenido.
//! - `remove_staging` solo borra carpetas temporales propias de la app y, si
//!   encuentra un enlace dentro, quita el enlace sin entrar en él.
//! - `remove_empty_dir` solo borra carpetas reales vacías.
#![allow(clippy::disallowed_methods)]

use std::fmt;
use std::fs;
use std::io;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};

/// Sufijo de las copias en curso; solo esas carpetas puede borrar `remove_staging`.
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

impl std::error::Error for SafeFsError {}

impl From<io::Error> for SafeFsError {
    fn from(e: io::Error) -> Self {
        SafeFsError::Io(e)
    }
}

/// `true` si `path` es un symlink o una junction (no sigue el enlace).
///
/// Otros reparse points (p. ej. archivos de OneDrive que solo están en la nube)
/// NO cuentan como enlace: son datos del usuario.
pub fn is_link(path: &Path) -> io::Result<bool> {
    Ok(fs::symlink_metadata(path)?.file_type().is_symlink())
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

/// Borra una carpeta real solo si está vacía (si no, falla sin tocar nada).
pub fn remove_empty_dir(path: &Path) -> Result<(), SafeFsError> {
    if is_link(path)? {
        return Err(SafeFsError::Io(io::Error::other("es un enlace, no una carpeta")));
    }
    fs::remove_dir(path)?;
    Ok(())
}

/// Borra una copia temporal propia (`*.pathshift-partial`) sin seguir enlaces.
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
    // Ojo: `Metadata::is_dir()` es `false` para symlinks/junctions de carpeta,
    // así que se mira el atributo de Windows directamente.
    const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x10;
    if fs::symlink_metadata(path)?.file_attributes() & FILE_ATTRIBUTE_DIRECTORY != 0 {
        // Para symlinks de carpeta y junctions, RemoveDirectory quita solo el enlace.
        fs::remove_dir(path)
    } else {
        fs::remove_file(path)
    }
}

/// Borrado recursivo que nunca entra en enlaces: los quita como entradas.
/// Solo se usa sobre copias temporales propias, así que puede quitar el
/// atributo de solo lectura de los archivos copiados para poder borrarlos.
fn remove_tree_no_follow(path: &Path) -> io::Result<()> {
    let meta = fs::symlink_metadata(path)?;
    let is_link = meta.file_type().is_symlink();
    if meta.is_dir() && !is_link {
        for entry in fs::read_dir(path)? {
            remove_tree_no_follow(&entry?.path())?;
        }
    } else if !is_link && meta.permissions().readonly() {
        // Nunca sobre un enlace: set_permissions seguiría el enlace.
        let mut perms = meta.permissions();
        #[allow(clippy::permissions_set_readonly_false)] // en Windows es solo el atributo
        perms.set_readonly(false);
        fs::set_permissions(path, perms)?;
    }
    remove_entry_no_follow(path)
}

#[cfg(test)]
pub(crate) mod test_util {
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU32, Ordering};

    /// Carpeta temporal única que se limpia sola (sin seguir enlaces).
    pub struct TempDir(PathBuf);

    impl TempDir {
        pub fn new() -> Self {
            static N: AtomicU32 = AtomicU32::new(0);
            let p = std::env::temp_dir().join(format!(
                "pathshift-test-{}-{}",
                std::process::id(),
                N.fetch_add(1, Ordering::Relaxed)
            ));
            std::fs::create_dir_all(&p).unwrap();
            TempDir(p)
        }
        pub fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = super::remove_tree_no_follow(&self.0);
        }
    }

    /// Carpeta con un archivo "valioso" que ningún borrado debe tocar.
    pub fn precious_dir(root: &Path) -> (PathBuf, PathBuf) {
        let dir = root.join("datos-reales");
        std::fs::create_dir(&dir).unwrap();
        let file = dir.join("importante.txt");
        std::fs::write(&file, b"no me borres").unwrap();
        (dir, file)
    }
}

#[cfg(test)]
mod tests {
    use super::test_util::{precious_dir, TempDir};
    use super::*;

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
    fn remove_empty_dir_refuses_non_empty() {
        let tmp = TempDir::new();
        let (dir, file) = precious_dir(tmp.path());
        assert!(remove_empty_dir(&dir).is_err());
        assert!(file.exists());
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
    fn remove_staging_handles_readonly_files() {
        let tmp = TempDir::new();
        let staging = tmp.path().join(format!("App{STAGING_SUFFIX}"));
        fs::create_dir(&staging).unwrap();
        let file = staging.join("solo-lectura.txt");
        fs::write(&file, b"x").unwrap();
        let mut perms = fs::metadata(&file).unwrap().permissions();
        perms.set_readonly(true);
        fs::set_permissions(&file, perms).unwrap();

        remove_staging(&staging).unwrap();
        assert!(!staging.exists());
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
