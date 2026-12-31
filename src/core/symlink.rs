//! Crear un symlink de carpeta suelto («Solo enlazar»), comprobándolo antes y después.

use std::fs;
use std::path::Path;

use super::LinkError;

/// Crea un symlink de carpeta en `link` que apunta a `target`.
///
/// Valida antes de tocar nada y, si el enlace no se puede leer después de
/// crearlo, lo elimina (borrar el symlink nunca toca los datos del destino).
pub fn create_dir_symlink(link: &Path, target: &Path) -> Result<(), LinkError> {
    // `symlink_metadata` también detecta symlinks rotos que ya ocupan la ruta.
    if fs::symlink_metadata(link).is_ok() {
        return Err(LinkError::LinkExists(link.to_path_buf()));
    }
    if let Some(parent) = link.parent().filter(|p| !p.as_os_str().is_empty()) {
        if !parent.is_dir() {
            return Err(LinkError::LinkParentMissing(parent.to_path_buf()));
        }
    }
    if !target.exists() {
        return Err(LinkError::TargetMissing(target.to_path_buf()));
    }
    if !target.is_dir() {
        return Err(LinkError::TargetNotDir(target.to_path_buf()));
    }

    // Ruta absoluta para que el enlace no dependa del directorio actual.
    let target = std::path::absolute(target)?;
    super::sys::links::symlink_dir(&target, link)?;

    // Verificar leyendo a través del enlace.
    if let Err(e) = fs::read_dir(link) {
        let _ = super::safe_fs::remove_link(link);
        return Err(LinkError::VerifyFailed(e));
    }
    Ok(())
}
