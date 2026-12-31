//! Archivos: que lleguen al disco, abrirlos solo para nosotros y lo que dice Windows de ellos.

use std::fs::{self, File, Metadata, OpenOptions};
use std::io;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use std::path::Path;

use walkdir::WalkDir;
use windows_sys::Wdk::Storage::FileSystem::NtFlushBuffersFileEx;
use windows_sys::Win32::Storage::FileSystem::{FileIdInfo, GetFileInformationByHandleEx, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_ID_INFO};
use windows_sys::Win32::System::IO::IO_STATUS_BLOCK;

use super::paths::verbatim;
use crate::core::durable::failed;
use crate::core::journal::FolderId;
use crate::core::place::Owner;

/// Vacía al disco lo que Windows guarde en memoria de este archivo.
fn flush(file: &File) -> io::Result<()> {
    const FLUSH_FLAGS_NO_SYNC: u32 = 2;
    // SAFETY: estructura de solo datos, válida a ceros.
    let mut status: IO_STATUS_BLOCK = unsafe { std::mem::zeroed() };
    // SAFETY: el archivo sigue abierto durante la llamada, que no lleva parámetros.
    let code = unsafe { NtFlushBuffersFileEx(file.as_raw_handle().cast(), FLUSH_FLAGS_NO_SYNC, std::ptr::null(), 0, &mut status) };
    // Los discos que no son NTFS pueden no admitirlo: ahí, lo normal.
    if code >= 0 { Ok(()) } else { sync(file) }
}

/// Lo mismo, y también la memoria del propio disco.
fn sync(file: &File) -> io::Result<()> {
    match file.sync_all() {
        // ERROR_INVALID_FUNCTION y ERROR_NOT_SUPPORTED: ese disco no sabe hacerlo.
        Err(e) if matches!(e.raw_os_error(), Some(1 | 50)) => Ok(()),
        done => done,
    }
}

/// Lleva al disco lo que quede en memoria de una carpeta. Se llama antes de quitar la otra copia.
/// Lo que no se puede abrir (de solo lectura o en uso) se salta; un fallo del disco, no.
pub fn flush_tree(root: &Path) -> io::Result<()> {
    let mut last = None;
    for entry in WalkDir::new(verbatim(root)).follow_links(false) {
        let entry = entry.map_err(io::Error::from)?;
        if !entry.file_type().is_file() {
            continue;
        }
        let Ok(file) = OpenOptions::new().write(true).open(entry.path()) else { continue };
        flush(&file).map_err(|e| failed(entry.path(), &e))?;
        last = Some((file, entry.into_path()));
    }
    // Uno a uno solo se vacía la memoria de Windows; la del propio disco, una vez al final.
    last.map_or(Ok(()), |(file, path)| sync(&file).map_err(|e| failed(&path, &e)))
}

/// Que el nombre nuevo de algo de `dir` aguante un apagón. NTFS ya apunta los cambios de nombre en su registro.
pub fn sync_dir(_dir: &Path) -> io::Result<()> {
    Ok(())
}

/// Cambia el nombre de una carpeta. Windows no pisa una que tenga algo.
pub fn rename_new(from: &Path, to: &Path) -> io::Result<()> {
    fs::rename(from, to)
}

/// ¿Se negó a mover al instante porque son dos discos? Aquí no pasa: la letra ya lo dice.
pub fn must_copy(_e: &io::Error) -> bool {
    false
}

/// Abre un archivo sin compartirlo: mientras siga abierto, nadie más puede.
pub fn open_alone(how: &mut OpenOptions, path: &Path) -> io::Result<File> {
    how.share_mode(0).open(path)
}

/// Qué carpeta es: el número que le da el disco. No cambia con el nombre, y no hay dos iguales a la vez.
pub fn id(path: &Path) -> io::Result<FolderId> {
    let file = OpenOptions::new().access_mode(0).custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT).open(path)?;
    // SAFETY: estructura de solo datos, válida a ceros.
    let mut info: FILE_ID_INFO = unsafe { std::mem::zeroed() };
    // SAFETY: `info` es del tipo que pide `FileIdInfo` y se le dice su tamaño; el archivo sigue abierto.
    let ok = unsafe { GetFileInformationByHandleEx(file.as_raw_handle().cast(), FileIdInfo, (&raw mut info).cast(), size_of::<FILE_ID_INFO>() as u32) };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    let number = u128::from_le_bytes(info.FileId.Identifier);
    Ok((number as u64, (number >> 64) as u64))
}

/// Tamaño y fecha del último cambio.
pub fn stamp(meta: &Metadata) -> (u64, u64) {
    (meta.file_size(), meta.last_write_time())
}

/// La copia toma los permisos de donde va, no los del original: de quién fuera da igual.
pub fn owner(_meta: &Metadata) -> Owner {
    Owner::Me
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
    use crate::core::safe_fs::test_util::{precious_dir, TempDir};

    #[test]
    fn a_folder_is_the_same_with_another_name() {
        let tmp = TempDir::new();
        let (dir, _) = precious_dir(tmp.path());
        let (first, moved) = (id(&dir).unwrap(), tmp.path().join("otro nombre"));
        fs::rename(&dir, &moved).unwrap();
        fs::create_dir(&dir).unwrap();
        assert!(id(&moved).unwrap() == first && id(&dir).unwrap() != first);
        assert!(id(&tmp.path().join("no existe")).is_err());
    }

    #[test]
    fn what_is_only_in_the_cloud_is_recognised() {
        assert!(cloudy(0x40_0020) && !cloudy(0x20));
    }
}
