//! Lo que puede dar problemas del sitio donde está o adonde va una carpeta: el disco, la nube y la batería.

use std::path::{Path, PathBuf};

use windows_sys::Win32::Storage::FileSystem::{GetDriveTypeW, GetVolumeInformationW};
use windows_sys::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};

use super::preflight::is_inside;
use super::volume::drive_root;

/// Un archivo de FAT32 no llega a 4 GB.
pub const FAT32_LIMIT: u64 = 4 << 30;

/// Cómo está conectado un disco.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Plug {
    #[default]
    Inside,
    /// Se puede desenchufar: USB, tarjeta…
    External,
    Network,
}

/// Un disco, para saber qué admite. Lo que no se pueda averiguar se da por bueno.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Drive {
    /// `D:`
    pub name: String,
    /// NTFS, exFAT, FAT32…
    pub system: String,
    /// Admite symlinks y junctions.
    pub links: bool,
    pub plug: Plug,
}

impl Drive {
    pub fn of(path: &Path) -> Option<Self> {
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
        Some(Self { name, system: String::from_utf16_lossy(&system[..len]), links: !known || flags & FILE_SUPPORTS_REPARSE_POINTS != 0, plug })
    }

    /// Un archivo de este tamaño no cabe por el formato del disco, aunque haya sitio.
    pub fn too_big(&self, bytes: u64) -> bool {
        self.system.eq_ignore_ascii_case("FAT32") && bytes >= FAT32_LIMIT
    }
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

/// Las carpetas de OneDrive de este usuario.
pub fn cloud_folders() -> Vec<PathBuf> {
    ["OneDrive", "OneDriveConsumer", "OneDriveCommercial"].iter().filter_map(std::env::var_os).filter(|p| !p.is_empty()).map(PathBuf::from).collect()
}

pub fn in_cloud(path: &Path, clouds: &[PathBuf]) -> bool {
    clouds.iter().any(|c| is_inside(path, c))
}

/// El archivo está solo en la nube: leerlo lo descarga.
pub fn only_online(attributes: u32) -> bool {
    const OFFLINE: u32 = 0x1000;
    const RECALL_ON_OPEN: u32 = 0x4_0000;
    const RECALL_ON_DATA_ACCESS: u32 = 0x40_0000;
    attributes & (OFFLINE | RECALL_ON_OPEN | RECALL_ON_DATA_ACCESS) != 0
}

/// Lo que queda de batería, en %, si la PC no está enchufada.
pub fn battery() -> Option<u8> {
    let mut now = SYSTEM_POWER_STATUS::default();
    // SAFETY: estructura de salida válida durante la llamada.
    let ok = unsafe { GetSystemPowerStatus(&mut now) } != 0;
    // 255: no se sabe.
    (ok && now.ACLineStatus == 0 && now.BatteryLifePercent <= 100).then_some(now.BatteryLifePercent)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_windows_drive_can_hold_links() {
        let c = Drive::of(Path::new(&std::env::var("SystemRoot").unwrap())).unwrap();
        assert!(c.links && c.system == "NTFS" && !c.too_big(FAT32_LIMIT) && c.name.len() == 2, "{c:?}");
        // Un disco que no está no se acusa de nada.
        assert!(Drive::of(Path::new("relativa")).is_none());
    }

    #[test]
    fn fat32_cannot_hold_huge_files() {
        let usb = Drive { name: "E:".into(), system: "FAT32".into(), links: false, plug: Plug::External };
        assert!(usb.too_big(FAT32_LIMIT) && !usb.too_big(FAT32_LIMIT - 1));
        assert!(!Drive { system: "exFAT".into(), ..usb }.too_big(FAT32_LIMIT));
    }

    #[test]
    fn the_cloud_is_recognised() {
        let clouds = [PathBuf::from(r"C:\Users\X\OneDrive")];
        assert!(in_cloud(Path::new(r"c:\users\x\onedrive\Fotos"), &clouds));
        assert!(!in_cloud(Path::new(r"C:\Users\X\OneDrive viejo"), &clouds));
        assert!(only_online(0x40_0020) && !only_online(0x20));
    }
}
