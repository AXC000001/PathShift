//! Archivos: que lleguen al disco, abrirlos solo para nosotros y lo que dice Windows de ellos.

use std::fs::{File, Metadata, OpenOptions};
use std::io;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use std::path::Path;

use windows_sys::Wdk::Storage::FileSystem::NtFlushBuffersFileEx;
use windows_sys::Win32::System::IO::IO_STATUS_BLOCK;

/// Vacía al disco lo que Windows guarde en memoria de este archivo.
pub fn flush(file: &File) -> io::Result<()> {
    const FLUSH_FLAGS_NO_SYNC: u32 = 2;
    // SAFETY: estructura de solo datos, válida a ceros.
    let mut status: IO_STATUS_BLOCK = unsafe { std::mem::zeroed() };
    // SAFETY: el archivo sigue abierto durante la llamada, que no lleva parámetros.
    let code = unsafe { NtFlushBuffersFileEx(file.as_raw_handle().cast(), FLUSH_FLAGS_NO_SYNC, std::ptr::null(), 0, &mut status) };
    // Los discos que no son NTFS pueden no admitirlo: ahí, lo normal.
    if code >= 0 { Ok(()) } else { sync(file) }
}

/// Lo mismo, y también la memoria del propio disco.
pub fn sync(file: &File) -> io::Result<()> {
    match file.sync_all() {
        // ERROR_INVALID_FUNCTION y ERROR_NOT_SUPPORTED: ese disco no sabe hacerlo.
        Err(e) if matches!(e.raw_os_error(), Some(1 | 50)) => Ok(()),
        done => done,
    }
}

/// Abre un archivo sin compartirlo: mientras siga abierto, nadie más puede.
pub fn open_alone(how: &mut OpenOptions, path: &Path) -> io::Result<File> {
    how.share_mode(0).open(path)
}

/// Tamaño y fecha del último cambio.
pub fn stamp(meta: &Metadata) -> (u64, u64) {
    (meta.file_size(), meta.last_write_time())
}

/// El archivo está solo en la nube: leerlo lo descarga.
pub fn only_online(meta: &Metadata) -> bool {
    cloudy(meta.file_attributes())
}

fn cloudy(attributes: u32) -> bool {
    const OFFLINE: u32 = 0x1000;
    const RECALL_ON_OPEN: u32 = 0x4_0000;
    const RECALL_ON_DATA_ACCESS: u32 = 0x40_0000;
    attributes & (OFFLINE | RECALL_ON_OPEN | RECALL_ON_DATA_ACCESS) != 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_only_in_the_cloud_is_recognised() {
        assert!(cloudy(0x40_0020) && !cloudy(0x20));
    }
}
