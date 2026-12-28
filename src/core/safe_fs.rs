//! Único módulo autorizado a borrar del disco (ver CLAUDE.md, regla 1).
//!
//! Garantías:
//! - `remove_link` solo borra enlaces (symlinks / junctions), nunca su contenido.
//! - `remove_staging` solo borra carpetas temporales propias de la app y, si
//!   encuentra un enlace dentro, quita el enlace sin entrar en él.
//! - `remove_empty_dir` solo borra carpetas reales vacías.
//! - `recycle_owned` solo manda a la Papelera respaldos propios
//!   (`*.pathshift-bak`, `*.pathshift-old`); nunca borra de forma definitiva sin
//!   que Windows lo pregunte.
//! - `delete_owned` (modo experto) borra para siempre, pero solo esos mismos
//!   respaldos propios y sin entrar en enlaces.
#![allow(clippy::disallowed_methods)]

use std::fmt;
use std::fs;
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};

use super::i18n::t;
use super::preflight::{strip_verbatim, verbatim};
use crate::tr;

/// Sufijo de las copias en curso; solo esas carpetas puede borrar `remove_staging`.
pub const STAGING_SUFFIX: &str = ".pathshift-partial";
/// Original apartado tras mover (mismo valor que `preflight::BACKUP_SUFFIX`).
pub const BACKUP_SUFFIX: &str = ".pathshift-bak";
/// Copia que sobró tras deshacer.
pub const OLD_SUFFIX: &str = ".pathshift-old";
/// Carpeta que un programa creó donde iba el enlace, apartada al repararlo. Es del
/// usuario: PathShift nunca la borra (no está en `is_owned`).
pub const REPLACED_SUFFIX: &str = ".pathshift-new";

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
                f.write_str(&tr!("{} no es un enlace; no se borra", "{} is not a link; not deleted", p.display()))
            }
            SafeFsError::NotStaging(p) => f.write_str(&tr!(
                "{} no es una copia temporal de PathShift; no se borra",
                "{} is not a PathShift temporary copy; not deleted",
                p.display()
            )),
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
        return Err(SafeFsError::Io(io::Error::other(t("es un enlace, no una carpeta", "it is a link, not a folder"))));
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
    remove_tree_no_follow(&verbatim(path))?;
    Ok(())
}

/// Solo los respaldos propios (`*.pathshift-bak` / `*.pathshift-old`), nunca un enlace.
fn check_owned_backup(path: &Path) -> Result<(), SafeFsError> {
    let owned = path.file_name().is_some_and(|n| {
        let n = n.to_string_lossy();
        n.ends_with(BACKUP_SUFFIX) || n.ends_with(OLD_SUFFIX)
    });
    if !owned || is_link(path)? {
        return Err(SafeFsError::NotStaging(path.to_path_buf()));
    }
    Ok(())
}

/// Se deshace de un respaldo propio: a la Papelera, o borrado definitivo si
/// `permanent` (opción del modo experto). Mismas restricciones en ambos casos.
pub fn dispose_owned(path: &Path, permanent: bool) -> Result<(), SafeFsError> {
    if permanent {
        delete_owned(path)
    } else {
        recycle_owned(path)
    }
}

/// Borra para siempre un respaldo propio, sin entrar en enlaces internos.
pub fn delete_owned(path: &Path) -> Result<(), SafeFsError> {
    check_owned_backup(path)?;
    remove_tree_no_follow(&verbatim(path))?;
    Ok(())
}

/// Manda a la Papelera un respaldo propio (`*.pathshift-bak` / `*.pathshift-old`).
///
/// Si no cabe en la Papelera, Windows avisa antes de borrarlo de forma definitiva.
pub fn recycle_owned(path: &Path) -> Result<(), SafeFsError> {
    check_owned_backup(path)?;
    if let Some(odd) = refused_by_recycle_bin(path) {
        return Err(SafeFsError::Io(io::Error::other(tr!(
            "la Papelera no admite nombres que acaban en punto o espacio: {}",
            "the Recycle Bin does not take names that end in a dot or a space: {}",
            strip_verbatim(&odd).display()
        ))));
    }
    shell_recycle(path)?;
    if fs::symlink_metadata(path).is_ok() {
        return Err(SafeFsError::Io(io::Error::other(t(
            "no se envió a la Papelera (¿se canceló?)",
            "it was not sent to the Recycle Bin (was it cancelled?)",
        ))));
    }
    Ok(())
}

/// Lo primero cuyo nombre no admite la Papelera. Windows enseñaría «ya no está ubicado en…», que confunde.
fn refused_by_recycle_bin(root: &Path) -> Option<PathBuf> {
    walkdir::WalkDir::new(verbatim(root))
        .follow_links(false)
        .into_iter()
        .filter_map(Result::ok)
        .find(|e| matches!(e.file_name().encode_wide().last(), Some(0x20 | 0x2E)))
        .map(walkdir::DirEntry::into_path)
}

fn shell_recycle(path: &Path) -> io::Result<()> {
    use windows_sys::Win32::UI::Shell::{
        SHFileOperationW, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_WANTNUKEWARNING, FO_DELETE,
        SHFILEOPSTRUCTW,
    };
    // Lista terminada en doble 0, como exige la API.
    let mut from: Vec<u16> = path.as_os_str().encode_wide().collect();
    from.extend([0, 0]);
    // SAFETY: estructura C simple; todo a cero es un valor válido (punteros nulos).
    let mut op: SHFILEOPSTRUCTW = unsafe { std::mem::zeroed() };
    op.wFunc = FO_DELETE;
    op.pFrom = from.as_ptr();
    // ALLOWUNDO = Papelera. WANTNUKEWARNING = si no cabe, Windows pregunta antes
    // de borrar definitivamente (anula NOCONFIRMATION para ese caso).
    op.fFlags = (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_WANTNUKEWARNING) as _;
    // SAFETY: `op` está inicializada y `from` vive hasta después de la llamada.
    let code = unsafe { SHFileOperationW(&mut op) };
    if code != 0 {
        return Err(io::Error::other(tr!(
            "la Papelera rechazó la operación (código {code})",
            "the Recycle Bin refused the operation (code {code})"
        )));
    }
    if op.fAnyOperationsAborted != 0 {
        return Err(io::Error::other(t("operación cancelada", "operation cancelled")));
    }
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

    /// Quita una carpeta vacía, como si la hubieran borrado desde fuera.
    pub fn remove_empty(dir: &std::path::Path) {
        std::fs::remove_dir(dir).unwrap();
    }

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
    fn recycle_refuses_foreign_folders_and_links() {
        let tmp = TempDir::new();
        let (dir, file) = precious_dir(tmp.path());
        assert!(matches!(recycle_owned(&dir), Err(SafeFsError::NotStaging(_))));
        let link = tmp.path().join(format!("x{BACKUP_SUFFIX}"));
        junction::create(&dir, &link).unwrap();
        assert!(matches!(recycle_owned(&link), Err(SafeFsError::NotStaging(_))));
        assert!(file.exists());
    }

    #[test]
    fn delete_owned_only_deletes_own_backups_and_not_through_links() {
        let tmp = TempDir::new();
        let (dir, file) = precious_dir(tmp.path());
        // Carpeta ajena y enlace con sufijo: se niega.
        assert!(matches!(delete_owned(&dir), Err(SafeFsError::NotStaging(_))));
        let link = tmp.path().join(format!("x{BACKUP_SUFFIX}"));
        junction::create(&dir, &link).unwrap();
        assert!(matches!(delete_owned(&link), Err(SafeFsError::NotStaging(_))));

        // Respaldo propio con un enlace dentro: se borra, sin entrar en el enlace.
        let bak = tmp.path().join(format!("App{BACKUP_SUFFIX}"));
        fs::create_dir(&bak).unwrap();
        fs::write(bak.join("viejo.txt"), b"copia").unwrap();
        junction::create(&dir, bak.join("enlace-interno")).unwrap();
        dispose_owned(&bak, true).unwrap();
        assert!(fs::symlink_metadata(&bak).is_err());
        assert_eq!(fs::read(&file).unwrap(), b"no me borres");
    }

    #[test]
    fn names_the_recycle_bin_refuses_are_said_before_trying() {
        let tmp = TempDir::new();
        let bak = tmp.path().join(format!("App{BACKUP_SUFFIX}"));
        fs::create_dir_all(bak.join("sub")).unwrap();
        fs::write(bak.join("sub").join("normal.txt"), b"x").unwrap();
        assert_eq!(refused_by_recycle_bin(&bak), None);
        fs::write(verbatim(&bak).join("sub").join("raro."), b"x").unwrap();
        assert!(recycle_owned(&bak).unwrap_err().to_string().contains("raro."));
        assert!(bak.join("sub").join("normal.txt").exists(), "no se tocó nada");
        delete_owned(&bak).unwrap();
        assert!(!bak.exists());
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
