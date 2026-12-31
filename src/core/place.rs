//! Lo que puede dar problemas del sitio donde está o adonde va una carpeta: el disco, la nube y la batería.

use std::path::{Path, PathBuf};

use super::preflight::is_inside;
use super::sys::disks;
pub use super::sys::places::cloud_folders;
pub use super::sys::power::battery;

/// Un archivo de FAT32 no llega a 4 GB.
pub const FAT32_LIMIT: u64 = 4 << 30;

/// Cómo está conectado un disco.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Plug {
    #[default]
    Inside,
    /// Se puede desenchufar: USB, tarjeta…
    External,
    /// Se conecta al abrirlo en el gestor de archivos: tras reiniciar no está. (Solo en Linux.)
    #[cfg_attr(windows, allow(dead_code))]
    ByHand,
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
        disks::drive(path)
    }

    /// Un archivo de este tamaño no cabe por el formato del disco, aunque haya sitio.
    pub fn too_big(&self, bytes: u64) -> bool {
        self.system.eq_ignore_ascii_case("FAT32") && bytes >= FAT32_LIMIT
    }
}

pub fn in_cloud(path: &Path, clouds: &[PathBuf]) -> bool {
    clouds.iter().any(|c| is_inside(path, c))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fat32_cannot_hold_huge_files() {
        let usb = Drive { name: "E:".into(), system: "FAT32".into(), links: false, plug: Plug::External };
        assert!(usb.too_big(FAT32_LIMIT) && !usb.too_big(FAT32_LIMIT - 1));
        assert!(!Drive { system: "exFAT".into(), ..usb }.too_big(FAT32_LIMIT));
    }

    #[test]
    #[cfg_attr(not(windows), ignore = "comprueba cosas de Windows")]
    fn the_cloud_is_recognised() {
        let clouds = [PathBuf::from(r"C:\Users\X\OneDrive")];
        assert!(in_cloud(Path::new(r"c:\users\x\onedrive\Fotos"), &clouds));
        assert!(!in_cloud(Path::new(r"C:\Users\X\OneDrive viejo"), &clouds));
    }
}
