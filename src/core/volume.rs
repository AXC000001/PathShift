//! Identificar discos (volúmenes) aunque cambien de letra.

use std::os::windows::ffi::OsStrExt;
use std::path::{Component, Path, PathBuf, Prefix};

use serde::{Deserialize, Serialize};

/// Identidad de un volumen: el nº de serie no cambia al cambiar la letra o el nombre.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct VolumeId {
    pub serial: u32,
    pub label: String,
}

/// `D:\algo\más` -> `D:\`.
pub fn drive_root(p: &Path) -> Option<PathBuf> {
    match p.components().next()? {
        Component::Prefix(pre) => match pre.kind() {
            Prefix::Disk(letter) | Prefix::VerbatimDisk(letter) => {
                Some(PathBuf::from(format!("{}:\\", char::from(letter))))
            }
            _ => None,
        },
        _ => None,
    }
}

/// `D:\algo\más` -> `algo\más` (la ruta sin la unidad).
pub fn strip_root(p: &Path) -> PathBuf {
    p.components()
        .filter(|c| !matches!(c, Component::Prefix(_) | Component::RootDir))
        .collect()
}

/// Nº de serie y etiqueta del volumen donde está `path`.
pub fn volume_of(path: &Path) -> Option<VolumeId> {
    use windows_sys::Win32::Storage::FileSystem::GetVolumeInformationW;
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

/// Espacio de un disco, para el menú lateral.
#[derive(Clone, Debug, PartialEq)]
pub struct Disk {
    /// `C:`
    pub letter: String,
    pub free: u64,
    pub total: u64,
}

impl Disk {
    /// Parte ocupada, de 0.0 a 1.0.
    pub fn used(&self) -> f32 {
        if self.total == 0 { 0.0 } else { self.total.saturating_sub(self.free) as f32 / self.total as f32 }
    }
}

/// Discos internos y externos con su espacio. No se miran las unidades de red
/// (si no responden, Windows tarda muchos segundos) ni los lectores de CD.
pub fn disks() -> Vec<Disk> {
    use windows_sys::Win32::Storage::FileSystem::{GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives};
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
            (ok && total > 0).then_some(Disk { letter, free, total })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disks_include_the_windows_drive() {
        let windir = PathBuf::from(std::env::var_os("SystemRoot").unwrap());
        let root = drive_root(&windir).unwrap();
        let disks = disks();
        let d = disks.iter().find(|d| root == Path::new(&format!("{}\\", d.letter))).unwrap();
        assert!(d.free <= d.total);
    }

    #[test]
    fn root_helpers() {
        let p = Path::new(r"D:\PruebaPathShift\App");
        assert_eq!(drive_root(p).unwrap(), PathBuf::from(r"D:\"));
        assert_eq!(strip_root(p), PathBuf::from(r"PruebaPathShift\App"));
        assert!(drive_root(Path::new("relativa")).is_none());
    }

    #[test]
    fn system_drive_has_identity() {
        let sys = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
        let id = volume_of(&PathBuf::from(format!("{sys}\\"))).expect("C: debe tener serie");
        assert_ne!(id.serial, 0);
        assert!(mounted().iter().any(|(r, _)| r.to_string_lossy().starts_with(&sys)));
    }
}
