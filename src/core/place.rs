//! Lo que puede dar problemas del sitio donde está o adonde va una carpeta: el disco, la nube y la batería.

use std::path::{Path, PathBuf};

use super::preflight::is_inside;
use super::sys::disks;
pub use super::sys::places::cloud_folders;
pub use super::sys::power::battery;
use crate::tr;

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

/// De quién es un archivo. Sin ser administrador, su copia sería siempre nuestra.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(windows, allow(dead_code))]
pub enum Owner {
    Me,
    /// Del administrador: los suele dejar un programa que se abrió con sus permisos.
    System,
    /// De otro usuario, o de un contenedor.
    Other,
}

pub fn in_cloud(path: &Path, clouds: &[PathBuf]) -> bool {
    clouds.iter().any(|c| is_inside(path, c))
}

/// Por qué no se mueve, copia ni borra `folder`: hay otro disco conectado dentro, y lo suyo no es de ella. En Windows,
/// nunca.
pub fn drive_inside(folder: &Path) -> Option<String> {
    let at = disks::mounted_inside(folder)?;
    Some(tr!(
        "Hay otro disco conectado en {}. PathShift no mueve una carpeta con un disco dentro: desconéctalo antes.",
        "There is another drive connected at {}. PathShift does not move a folder with a drive inside: disconnect it first.",
        at.display()
    ))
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
