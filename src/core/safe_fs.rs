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
//! - `remove_menu_file` solo borra lo que PathShift pone en el menú de aplicaciones o en Inicio, por su nombre.
//! - `delete_owned` (modo experto) borra para siempre, pero solo esos mismos
//!   respaldos propios y sin entrar en enlaces.
//!
//! Aquí se decide qué se puede borrar; `safe_fs/` solo sabe cómo lo hace cada sistema, y nadie más puede llamarlo.
#![allow(clippy::disallowed_methods)]

#[cfg(target_os = "linux")]
mod linux;
#[cfg(windows)]
mod windows;

use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use super::i18n::{t, BIN};
use super::place;
use super::preflight::{strip_verbatim, verbatim};
#[cfg(target_os = "linux")]
use linux::{recycle, refused_by_recycle_bin, remove_entry_no_follow, unlock};
#[cfg(windows)]
use windows::{recycle, refused_by_recycle_bin, remove_entry_no_follow, unlock};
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

/// Los archivos con los que PathShift sale en el menú de aplicaciones o en Inicio (`sys::app_menu`).
const MENU_FILES: [&str; 3] = ["pathshift.desktop", "pathshift.png", "PathShift.lnk"];

#[derive(Debug)]
pub enum SafeFsError {
    NotALink(PathBuf),
    NotOurs(PathBuf),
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
            SafeFsError::NotOurs(p) => {
                f.write_str(&tr!("{} no lo puso PathShift; no se borra", "{} was not made by PathShift; not deleted", p.display()))
            }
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

/// Quita a PathShift del menú de aplicaciones o de Inicio: solo un archivo normal, y con uno de esos nombres.
pub fn remove_menu_file(path: &Path) -> Result<(), SafeFsError> {
    let named = path.file_name().is_some_and(|n| MENU_FILES.iter().any(|m| n == *m));
    if !named || !fs::symlink_metadata(path)?.is_file() {
        return Err(SafeFsError::NotOurs(path.to_path_buf()));
    }
    fs::remove_file(path)?;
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
    check_no_drive_inside(path)?;
    remove_tree_no_follow(&verbatim(path))?;
    Ok(())
}

/// Con otro disco conectado dentro no se quita nada: se borraría también lo suyo.
fn check_no_drive_inside(path: &Path) -> Result<(), SafeFsError> {
    place::drive_inside(path).map_or(Ok(()), |why| Err(SafeFsError::Io(io::Error::other(why))))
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
    check_no_drive_inside(path)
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
            "the {BIN} does not take names that end in a dot or a space: {}",
            strip_verbatim(&odd).display()
        ))));
    }
    recycle(path)?;
    if fs::symlink_metadata(path).is_ok() {
        return Err(SafeFsError::Io(io::Error::other(tr!(
            "no se envió a la Papelera (¿se canceló?)",
            "it was not sent to the {BIN} (was it cancelled?)",
        ))));
    }
    Ok(())
}

/// Borrado recursivo que nunca entra en enlaces: los quita como entradas.
/// Solo se usa sobre copias temporales propias, así que puede quitar el
/// «solo lectura» de lo copiado para poder borrarlo.
fn remove_tree_no_follow(path: &Path) -> io::Result<()> {
    let meta = fs::symlink_metadata(path)?;
    // Nunca sobre un enlace: lo seguiría.
    if !meta.file_type().is_symlink() {
        unlock(path, &meta)?;
        if meta.is_dir() {
            for entry in fs::read_dir(path)? {
                remove_tree_no_follow(&entry?.path())?;
            }
        }
    }
    remove_entry_no_follow(path)
}

#[cfg(test)]
pub(crate) mod test_util {
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU32, Ordering};

    use crate::core::i18n::os;

    /// Quita una carpeta vacía, como si la hubieran borrado desde fuera.
    pub fn remove_empty(dir: &std::path::Path) {
        std::fs::remove_dir(dir).unwrap();
    }

    /// Quita un archivo, como si lo hubieran borrado desde fuera.
    #[cfg(target_os = "linux")]
    pub fn remove_file(file: &std::path::Path) {
        std::fs::remove_file(file).unwrap();
    }

    /// Un enlace de carpeta de los que no piden permiso.
    pub fn link(target: impl AsRef<Path>, link: impl AsRef<Path>) -> std::io::Result<()> {
        crate::core::mover::create_link(crate::core::sys::links::USUAL, link.as_ref(), target.as_ref())
    }

    /// Una ruta completa que no existe: `a/b` es `C:\a\b` en Windows y `/a/b` en Linux.
    pub fn full(parts: &str) -> PathBuf {
        Path::new(DRIVES[0]).join(native(parts))
    }

    /// Lo mismo en el segundo disco: `D:\a\b` o `/dev/shm/a/b`.
    pub fn other(parts: &str) -> PathBuf {
        Path::new(DRIVES[1]).join(native(parts))
    }

    /// `a/b` escrito como en este sistema.
    pub fn native(parts: &str) -> String {
        parts.replace('/', std::path::MAIN_SEPARATOR_STR)
    }

    /// Dos discos distintos. `/dev/shm` es memoria y está siempre: para Linux, otro disco.
    pub const DRIVES: [&str; 2] = os!([r"C:\", r"D:\"], ["/", "/dev/shm"]);

    /// Carpeta temporal única que se limpia sola (sin seguir enlaces).
    pub struct TempDir(PathBuf);

    impl TempDir {
        pub fn new() -> Self {
            Self::inside(&std::env::temp_dir())
        }

        #[cfg(target_os = "linux")]
        pub fn on_another_drive() -> Self {
            Self::inside(Path::new(DRIVES[1]))
        }

        pub fn inside(place: &Path) -> Self {
            static N: AtomicU32 = AtomicU32::new(0);
            let p = place.join(format!(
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
        test_util::link(&dir, &link).unwrap();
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
        test_util::link(&dir, &link).unwrap();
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
        test_util::link(&dir, &link).unwrap();
        assert!(matches!(delete_owned(&link), Err(SafeFsError::NotStaging(_))));

        // Respaldo propio con un enlace dentro: se borra, sin entrar en el enlace.
        let bak = tmp.path().join(format!("App{BACKUP_SUFFIX}"));
        fs::create_dir(&bak).unwrap();
        fs::write(bak.join("viejo.txt"), b"copia").unwrap();
        test_util::link(&dir, bak.join("enlace-interno")).unwrap();
        dispose_owned(&bak, true).unwrap();
        assert!(fs::symlink_metadata(&bak).is_err());
        assert_eq!(fs::read(&file).unwrap(), b"no me borres");
    }

    #[test]
    #[cfg_attr(not(windows), ignore = "comprueba cosas de Windows")]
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
        test_util::link(&dir, &link).unwrap();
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
        test_util::link(&dir, staging.join("sub").join("trampa")).unwrap();

        remove_staging(&staging).unwrap();

        assert!(!staging.exists(), "la copia temporal debe desaparecer");
        assert_eq!(fs::read(&file).unwrap(), b"no me borres");
    }
}
