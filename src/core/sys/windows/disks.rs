//! Qué discos hay, cuáles son, cuánto les cabe y qué admiten.

use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use windows_sys::Win32::Storage::FileSystem::{GetDriveTypeW, GetVolumeInformationW};

use super::paths::drive_root;
use crate::core::place::{Drive, Plug};
use crate::core::volume::{Disk, VolumeId};

/// Nº de serie y etiqueta del volumen donde está `path`.
pub fn volume_of(path: &Path) -> Option<VolumeId> {
    let root = drive_root(path)?;
    let wide: Vec<u16> = root
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let mut label = [0u16; 261];
    let mut serial = 0u32;
    // SAFETY: `wide` termina en 0; `label` tiene el tamaño indicado; el resto son
    // punteros de salida válidos o nulos.
    let ok = unsafe {
        GetVolumeInformationW(
            wide.as_ptr(),
            label.as_mut_ptr(),
            label.len() as u32,
            &mut serial,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            0,
        )
    };
    if ok == 0 {
        return None;
    }
    let len = label.iter().position(|&c| c == 0).unwrap_or(label.len());
    Some(VolumeId {
        serial,
        label: String::from_utf16_lossy(&label[..len]),
        root: None,
    })
}

/// Unidades montadas ahora mismo (`A:\` … `Z:\`) con su identidad, si se puede leer.
pub fn mounted() -> Vec<(PathBuf, Option<VolumeId>)> {
    use windows_sys::Win32::Storage::FileSystem::GetLogicalDrives;
    // SAFETY: sin argumentos; devuelve una máscara de bits.
    let mask = unsafe { GetLogicalDrives() };
    (0..26u8)
        .filter(|i| mask & (1 << i) != 0)
        .map(|i| {
            let root = PathBuf::from(format!("{}:\\", char::from(b'A' + i)));
            let id = volume_of(&root);
            (root, id)
        })
        .collect()
}

/// ¿Está conectado el disco de `path`? Se mira su letra; si ahora es de otro disco, lo dice su nº de serie aparte.
pub fn is_here(path: &Path, _disk: Option<&VolumeId>) -> bool {
    drive_root(path).is_some_and(|r| r.exists())
}

/// Un disco conectado en `path` o más adentro. En Windows eso es un enlace, y como tal se trata.
pub fn mounted_inside(_path: &Path) -> Option<PathBuf> {
    None
}

/// Discos internos y externos con su espacio. No se miran las unidades de red
/// (si no responden, Windows tarda muchos segundos) ni los lectores de CD.
pub fn disks() -> Vec<Disk> {
    use windows_sys::Win32::Storage::FileSystem::{GetDiskFreeSpaceExW, GetLogicalDrives};
    const REMOVABLE: u32 = 2;
    const FIXED: u32 = 3;
    // SAFETY: sin argumentos; devuelve una máscara de bits.
    let mask = unsafe { GetLogicalDrives() };
    (0..26u8)
        .filter(|i| mask & (1 << i) != 0)
        .filter_map(|i| {
            let letter = format!("{}:", char::from(b'A' + i));
            let root: Vec<u16> = format!("{letter}\\\0").encode_utf16().collect();
            let (mut free, mut total) = (0u64, 0u64);
            // SAFETY: `root` termina en 0; los punteros de salida son válidos o nulos.
            let ok = unsafe {
                matches!(GetDriveTypeW(root.as_ptr()), REMOVABLE | FIXED)
                    && GetDiskFreeSpaceExW(root.as_ptr(), &mut free, &mut total, std::ptr::null_mut()) != 0
            };
            (ok && total > 0).then(|| Disk { root: format!("{letter}\\").into(), label: letter, open: true, free, total })
        })
        .collect()
}

/// Lo que queda libre donde está `path`.
pub fn free_space(path: &Path) -> Option<u64> {
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let wide: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let mut free = 0u64;
    // SAFETY: `wide` es UTF-16 terminado en 0; los punteros de salida son válidos o nulos.
    let ok = unsafe {
        GetDiskFreeSpaceExW(
            wide.as_ptr(),
            &mut free,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    (ok != 0).then_some(free)
}

/// Qué admite el disco de `path` y cómo está conectado.
pub fn drive(path: &Path) -> Option<Drive> {
    let root = drive_root(path)?;
    let name = root.to_string_lossy().trim_end_matches('\\').to_owned();
    let wide: Vec<u16> = format!("{}\0", root.display()).encode_utf16().collect();
    let (mut flags, mut system) = (0u32, [0u16; 64]);
    // SAFETY: `wide` termina en 0; `system` tiene el tamaño indicado; el resto, válidos o nulos.
    let known = unsafe {
        GetVolumeInformationW(
            wide.as_ptr(),
            std::ptr::null_mut(),
            0,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &mut flags,
            system.as_mut_ptr(),
            system.len() as u32,
        )
    } != 0;
    const FILE_SUPPORTS_REPARSE_POINTS: u32 = 0x80;
    let len = system.iter().position(|&c| c == 0).unwrap_or(system.len());
    // SAFETY: `wide` termina en 0.
    let plug = match unsafe { GetDriveTypeW(wide.as_ptr()) } {
        2 => Plug::External,
        4 => Plug::Network,
        _ if is_usb(&name) => Plug::External,
        _ => Plug::Inside,
    };
    Some(Drive { name, system: String::from_utf16_lossy(&system[..len]), links: !known || flags & FILE_SUPPORTS_REPARSE_POINTS != 0, plug })
}

/// Un disco duro externo dice ser fijo: hay que preguntarle por dónde está conectado. Solo pregunta, sin permisos.
fn is_usb(name: &str) -> bool {
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::AsRawHandle;
    const IOCTL_STORAGE_QUERY_PROPERTY: u32 = 0x002D_1400;
    // Dónde va `BusType` en STORAGE_DEVICE_DESCRIPTOR, y los que se desenchufan: 1394, USB, SD y MMC.
    const BUS_AT: usize = 28;
    const OUTSIDE: [u32; 4] = [4, 7, 12, 13];
    let Ok(disk) = std::fs::OpenOptions::new().access_mode(0).share_mode(7).open(format!(r"\\.\{name}")) else { return false };
    // StorageDeviceProperty, PropertyStandardQuery.
    let query = [0u32; 3];
    let mut answer = [0u32; 256];
    let mut got = 0u32;
    // SAFETY: el disco sigue abierto; los tamaños son los de cada búfer, alineados a 4 bytes.
    let ok = unsafe {
        windows_sys::Win32::System::IO::DeviceIoControl(
            disk.as_raw_handle().cast(),
            IOCTL_STORAGE_QUERY_PROPERTY,
            query.as_ptr().cast(),
            size_of_val(&query) as u32,
            answer.as_mut_ptr().cast(),
            size_of_val(&answer) as u32,
            &mut got,
            std::ptr::null_mut(),
        )
    };
    ok != 0 && got as usize >= BUS_AT + 4 && OUTSIDE.contains(&answer[BUS_AT / 4])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::place::FAT32_LIMIT;

    #[test]
    fn disks_include_the_windows_drive() {
        let windir = PathBuf::from(std::env::var_os("SystemRoot").unwrap());
        let root = drive_root(&windir).unwrap();
        let disks = disks();
        let d = disks.iter().find(|d| root == Path::new(&format!("{}\\", d.label))).unwrap();
        assert!(d.free <= d.total);
    }

    #[test]
    fn system_drive_has_identity() {
        let sys = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
        let id = volume_of(&PathBuf::from(format!("{sys}\\"))).expect("C: debe tener serie");
        assert_ne!(id.serial, 0);
        assert!(mounted().iter().any(|(r, _)| r.to_string_lossy().starts_with(&sys)));
    }

    #[test]
    fn the_windows_drive_can_hold_links() {
        let c = Drive::of(Path::new(&std::env::var("SystemRoot").unwrap())).unwrap();
        assert!(c.links && c.system == "NTFS" && !c.too_big(FAT32_LIMIT) && c.name.len() == 2, "{c:?}");
        // Un disco que no está no se acusa de nada.
        assert!(Drive::of(Path::new("relativa")).is_none());
    }
}
