//! Si algo está abierto, quién lo tiene y qué permisos hay. Solo pregunta: no lee ni cambia nada.

use std::fs;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};

use windows_sys::Wdk::Storage::FileSystem::{FileProcessIdsUsingFileInformation, NtQueryInformationFile};
use windows_sys::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_SHARING_VIOLATION};
use windows_sys::Win32::Storage::FileSystem::{
    DELETE, FILE_ADD_SUBDIRECTORY, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_LIST_DIRECTORY, FILE_READ_ATTRIBUTES,
};
use windows_sys::Win32::System::IO::IO_STATUS_BLOCK;

use crate::core::busy::Access;

/// ¿Impide el sistema apartar una carpeta con algo abierto dentro? Windows sí.
pub const BLOCKS_RENAME: bool = true;

/// ¿Se puede leer `path`, y está libre? Se intenta abrir sin compartir: si otro ya lo
/// tiene, Windows lo niega. Se cierra al instante y no se lee ni cambia nada.
/// Cualquier otro error (ya no existe…) cuenta como libre.
pub fn access(path: &Path) -> Access {
    let opened = fs::OpenOptions::new()
        .access_mode(FILE_LIST_DIRECTORY) // en archivos equivale a «leer datos»
        .share_mode(0)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path);
    match opened.err().and_then(|e| e.raw_os_error()).map(|code| code as u32) {
        Some(ERROR_SHARING_VIOLATION) => Access::Open,
        Some(ERROR_ACCESS_DENIED) => Access::Denied,
        _ => Access::Free,
    }
}

/// ¿Dejaría Windows cambiarle el nombre a la carpeta `path`? Hace falta permiso sobre
/// ella y para crear carpetas a su lado. Solo pregunta: no cambia nada.
pub fn may_rename(path: &Path) -> bool {
    allowed(path, DELETE) && path.parent().is_none_or(may_create_in)
}

/// ¿Dejaría Windows crear carpetas dentro de `dir`?
pub fn may_create_in(dir: &Path) -> bool {
    allowed(dir, FILE_ADD_SUBDIRECTORY)
}

/// Solo un «acceso denegado» cuenta como que no: lo demás ya se mira aparte.
fn allowed(path: &Path, permission: u32) -> bool {
    !fs::OpenOptions::new()
        .access_mode(permission)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
        .is_err_and(|e| e.raw_os_error() == Some(ERROR_ACCESS_DENIED as i32))
}

/// Windows no lo dice de una vez: hay que probar cada cosa con `access`.
pub fn all_open(_root: &Path) -> Option<Vec<PathBuf>> {
    None
}

/// Los que siguen abiertos, y qué procesos los tienen.
pub fn who_has(_root: &Path, mut paths: Vec<PathBuf>) -> Vec<(PathBuf, Vec<u32>)> {
    paths.retain(|p| access(p) == Access::Open);
    paths.into_iter().map(|p| (users_of(&p), p)).map(|(pids, p)| (p, pids)).collect()
}

/// ¿Sigue abierto? Da igual por quién.
pub fn still_open(path: &Path, _pids: &[u32]) -> bool {
    access(path) == Access::Open
}

/// Procesos que tienen abierto `path` ahora mismo (vacío si no se puede saber).
fn users_of(path: &Path) -> Vec<u32> {
    let Ok(file) = fs::OpenOptions::new()
        .access_mode(FILE_READ_ATTRIBUTES)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
    else {
        return Vec::new();
    };
    // Formato: cuántos (u32, alineado a usize) y luego esa cantidad de usize.
    let mut buf = vec![0usize; 1024];
    // SAFETY: IO_STATUS_BLOCK es un struct C que admite ceros.
    let mut io: IO_STATUS_BLOCK = unsafe { std::mem::zeroed() };
    // SAFETY: `file` sigue abierto; el búfer está alineado a usize y se pasa su
    // tamaño real en bytes.
    let status = unsafe {
        NtQueryInformationFile(
            file.as_raw_handle(),
            &mut io,
            buf.as_mut_ptr().cast(),
            std::mem::size_of_val(buf.as_slice()) as u32,
            FileProcessIdsUsingFileInformation,
        )
    };
    if status != 0 {
        return Vec::new();
    }
    let count = buf[0] as u32 as usize;
    buf[1..].iter().take(count).map(|pid| *pid as u32).collect()
}
