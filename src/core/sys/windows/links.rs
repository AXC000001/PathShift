//! Symlinks y junctions: crearlos y distinguirlos. Quitarlos es cosa de `safe_fs`.

use std::fs::{self, Metadata};
use std::io;
use std::os::windows::fs::MetadataExt;
use std::path::Path;

use super::paths::strip_verbatim;
use crate::core::LinkKind;

/// El de carpeta que se usa si no se elige otro: no pide permiso.
pub const USUAL: LinkKind = LinkKind::Junction;
/// Los que se ofrecen.
pub const KINDS: &[LinkKind] = &[LinkKind::Symlink, LinkKind::Junction, LinkKind::Hardlink];
/// Crear symlinks pide permiso: hay que explicarlo.
pub const ASKS_PERMISSION: bool = true;

const HIDDEN: u32 = 0x2;
const SYSTEM: u32 = 0x4;
const DIRECTORY: u32 = 0x10;

pub fn symlink_dir(target: &Path, link: &Path) -> io::Result<()> {
    std::os::windows::fs::symlink_dir(target, link)
}

pub fn junction(target: &Path, link: &Path) -> io::Result<()> {
    junction::create(target, link)
}

pub fn is_junction(link: &Path) -> io::Result<bool> {
    junction::exists(link)
}

/// ¿Es de carpeta? `Metadata::is_dir()` es `false` para los enlaces, así que se mira el atributo de Windows.
pub fn of_folder(_path: &Path, link: &Metadata) -> bool {
    link.file_attributes() & DIRECTORY != 0
}

/// Los que Windows crea por compatibilidad: ocultos y de sistema.
pub fn made_by_system(link: &Metadata) -> bool {
    let attributes = link.file_attributes();
    attributes & HIDDEN != 0 && attributes & SYSTEM != 0
}

/// ¿Dejaría de encontrar lo suyo al mover la carpeta donde está? Las junctions llevan la ruta completa: no.
pub fn leaves(_inside: &Path, _target: &Path) -> bool {
    false
}

/// Recrea el enlace `link` en `new_link`, apuntando al mismo sitio.
pub fn copy(link: &Path, new_link: &Path) -> io::Result<()> {
    if is_junction(link)? {
        return junction(&strip_verbatim(&junction::get_target(link)?), new_link);
    }
    let target = fs::read_link(link)?;
    if of_folder(link, &fs::symlink_metadata(link)?) {
        symlink_dir(&target, new_link)
    } else {
        std::os::windows::fs::symlink_file(&target, new_link)
    }
}
