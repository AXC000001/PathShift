//! Cómo borra Linux. Solo lo usa `safe_fs`, después de comprobar que se puede. La Papelera falta (etapa 4): mientras, se
//! niega y no quita nada.

use std::fs::{self, Permissions};
use std::io;
use std::path::{Path, PathBuf};

use crate::core::i18n::t;

/// La de Linux admite cualquier nombre.
pub(super) fn refused_by_recycle_bin(_root: &Path) -> Option<PathBuf> {
    None
}

pub(super) fn recycle(_path: &Path) -> io::Result<()> {
    Err(io::Error::new(io::ErrorKind::Unsupported, t("PathShift todavía no sabe usar la Papelera de Linux", "PathShift cannot use the Linux trash yet")))
}

/// Borra una sola entrada. Si es un enlace, borra solo el enlace.
pub(super) fn remove_entry_no_follow(path: &Path) -> io::Result<()> {
    // Aquí un enlace nunca cuenta como carpeta, y así se quita.
    if fs::symlink_metadata(path)?.is_dir() { fs::remove_dir(path) } else { fs::remove_file(path) }
}

/// En Linux un archivo de solo lectura se deja borrar: manda su carpeta.
pub(super) fn unlock(_path: &Path, _permissions: Permissions) -> io::Result<()> {
    Ok(())
}
