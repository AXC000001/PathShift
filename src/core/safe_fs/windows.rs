//! Cómo borra y manda a la Papelera Windows. Solo lo usa `safe_fs`, después de comprobar que se puede.

use std::fs::{self, Metadata};
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use crate::core::i18n::t;
use crate::core::sys::links::of_folder;
use crate::core::sys::paths::verbatim;
use crate::tr;

/// Lo primero cuyo nombre no admite la Papelera. Windows enseñaría «ya no está ubicado en…», que confunde.
pub(super) fn refused_by_recycle_bin(root: &Path) -> Option<PathBuf> {
    walkdir::WalkDir::new(verbatim(root))
        .follow_links(false)
        .into_iter()
        .filter_map(Result::ok)
        .find(|e| matches!(e.file_name().encode_wide().last(), Some(0x20 | 0x2E)))
        .map(walkdir::DirEntry::into_path)
}

/// Manda `path` a la Papelera. Si no cabe, Windows pregunta.
pub(super) fn recycle(path: &Path) -> io::Result<()> {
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
pub(super) fn remove_entry_no_follow(path: &Path) -> io::Result<()> {
    if of_folder(path, &fs::symlink_metadata(path)?) {
        // Para symlinks de carpeta y junctions, RemoveDirectory quita solo el enlace.
        fs::remove_dir(path)
    } else {
        fs::remove_file(path)
    }
}

/// Quita el «solo lectura» de un archivo, que en Windows no deja borrarlo. En una carpeta no estorba.
pub(super) fn unlock(path: &Path, meta: &Metadata) -> io::Result<()> {
    let mut permissions = meta.permissions();
    if meta.is_dir() || !permissions.readonly() {
        return Ok(());
    }
    #[allow(clippy::permissions_set_readonly_false)] // en Windows es solo el atributo
    permissions.set_readonly(false);
    fs::set_permissions(path, permissions)
}
