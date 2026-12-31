//! Symlinks: crearlos y distinguirlos. En Linux no hay otra clase de enlace para carpetas. Quitarlos es cosa de `safe_fs`.

use std::fs::{self, Metadata};
use std::io;
use std::path::{Component, Path};

use crate::core::LinkKind;

/// El de carpeta que se usa si no se elige otro.
pub const USUAL: LinkKind = LinkKind::Symlink;
/// Los que se ofrecen: para carpetas no hay otro.
pub const KINDS: &[LinkKind] = &[LinkKind::Symlink];
/// Cualquiera puede crear uno donde pueda escribir.
pub const ASKS_PERMISSION: bool = false;

pub fn symlink_dir(target: &Path, link: &Path) -> io::Result<()> {
    std::os::unix::fs::symlink(target, link)
}

/// Solo existen en Windows.
pub fn junction(_target: &Path, _link: &Path) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

pub fn is_junction(_link: &Path) -> io::Result<bool> {
    Ok(false)
}

/// ¿Es de carpeta? El enlace no lo dice: se mira adónde lleva. Uno roto no se sabe, y cuenta como que no.
pub fn of_folder(path: &Path, _link: &Metadata) -> bool {
    fs::metadata(path).is_ok_and(|m| m.is_dir())
}

/// Windows crea algunos por compatibilidad; Linux no.
pub fn made_by_system(_link: &Metadata) -> bool {
    false
}

/// ¿Busca algo de fuera de la carpeta contando desde su propio sitio (`../../otra`)? Al moverla dejaría de encontrarlo.
/// `inside`: dónde está el enlace, dentro de la carpeta.
pub fn leaves(inside: &Path, target: &Path) -> bool {
    let mut depth = inside.components().count().saturating_sub(1);
    !target.is_absolute()
        && target.components().any(|part| match part {
            Component::ParentDir if depth == 0 => true,
            Component::ParentDir => {
                depth -= 1;
                false
            }
            Component::Normal(_) => {
                depth += 1;
                false
            }
            _ => false,
        })
}

/// Recrea el enlace `link` en `new_link`, apuntando al mismo sitio.
pub fn copy(link: &Path, new_link: &Path) -> io::Result<()> {
    symlink_dir(&fs::read_link(link)?, new_link)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_links_that_go_out_are_affected_by_moving() {
        let leaves = |inside: &str, target: &str| leaves(Path::new(inside), Path::new(target));
        assert!(leaves("enlace", "../otra") && leaves("a/enlace", "../../otra") && leaves("a/enlace", "b/../../../otra") && leaves("enlace", ".."));
        assert!(!leaves("a/enlace", "../b/archivo") && !leaves("enlace", "archivo") && !leaves("a/b/enlace", "./../../x"));
        assert!(!leaves("enlace", "/home/ana/otra"), "uno completo sigue valiendo");
    }
}
