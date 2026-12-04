//! Copia de carpetas que nunca entra en enlaces: los recrea como enlaces.
#![cfg_attr(not(test), allow(dead_code))] // se conecta a la UI en el paso 4b

use std::fs;
use std::io;
use std::os::windows::fs::MetadataExt;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use walkdir::WalkDir;

use super::preflight::strip_verbatim;

/// Recuento de lo que hay (o se copió) en un árbol de carpetas.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Tally {
    pub files: u64,
    pub dirs: u64,
    pub links: u64,
    pub bytes: u64,
}

/// Copia `src` en `dst` (que no debe existir). Devuelve lo copiado, contado en el origen.
/// `copied_bytes` avanza a medida que se copian archivos (para la barra de progreso).
pub fn copy_tree(src: &Path, dst: &Path, copied_bytes: &AtomicU64) -> io::Result<Tally> {
    fs::create_dir(dst)?;
    let mut tally = Tally::default();
    for entry in WalkDir::new(src).follow_links(false).min_depth(1) {
        let entry = entry.map_err(io::Error::from)?;
        let rel = entry
            .path()
            .strip_prefix(src)
            .map_err(io::Error::other)?;
        let target = dst.join(rel);
        let ft = entry.file_type();
        if ft.is_symlink() {
            copy_link(entry.path(), &target)?;
            tally.links += 1;
        } else if ft.is_dir() {
            fs::create_dir(&target)?;
            tally.dirs += 1;
        } else {
            // CopyFileEx: conserva atributos y fecha de modificación.
            let n = fs::copy(entry.path(), &target)?;
            tally.files += 1;
            tally.bytes += n;
            copied_bytes.fetch_add(n, Ordering::Relaxed);
        }
    }
    Ok(tally)
}

/// Cuenta lo que hay en `root` sin seguir enlaces.
pub fn tally(root: &Path) -> io::Result<Tally> {
    let mut tally = Tally::default();
    for entry in WalkDir::new(root).follow_links(false).min_depth(1) {
        let entry = entry.map_err(io::Error::from)?;
        let ft = entry.file_type();
        if ft.is_symlink() {
            tally.links += 1;
        } else if ft.is_dir() {
            tally.dirs += 1;
        } else {
            tally.files += 1;
            tally.bytes += entry.metadata().map_err(io::Error::from)?.len();
        }
    }
    Ok(tally)
}

/// Recrea el enlace `link` en `new_link`, apuntando al mismo sitio.
fn copy_link(link: &Path, new_link: &Path) -> io::Result<()> {
    if junction::exists(link)? {
        return junction::create(strip_verbatim(&junction::get_target(link)?), new_link);
    }
    let target = fs::read_link(link)?;
    const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x10;
    if fs::symlink_metadata(link)?.file_attributes() & FILE_ATTRIBUTE_DIRECTORY != 0 {
        std::os::windows::fs::symlink_dir(&target, new_link)
    } else {
        std::os::windows::fs::symlink_file(&target, new_link)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::preflight::same_path;
    use crate::core::safe_fs::{is_link, test_util::{precious_dir, TempDir}};

    #[test]
    fn copies_files_dirs_and_links_as_links() {
        let tmp = TempDir::new();
        let (outside, _) = precious_dir(tmp.path());
        let src = tmp.path().join("src");
        fs::create_dir_all(src.join("a").join("b")).unwrap();
        fs::write(src.join("raiz.txt"), b"hola").unwrap();
        fs::write(src.join("a").join("b").join("hondo.bin"), [7u8; 1000]).unwrap();
        junction::create(&outside, src.join("a").join("enlace")).unwrap();

        let dst = tmp.path().join("dst");
        let progress = AtomicU64::new(0);
        let copied = copy_tree(&src, &dst, &progress).unwrap();

        let expected = Tally {
            files: 2,
            dirs: 2,
            links: 1,
            bytes: 1004,
        };
        assert_eq!(copied, expected);
        assert_eq!(tally(&dst).unwrap(), expected);
        assert_eq!(progress.load(Ordering::Relaxed), 1004);
        assert_eq!(fs::read(dst.join("raiz.txt")).unwrap(), b"hola");

        // El enlace se copió como enlace al mismo sitio, sin duplicar su contenido.
        let new_link = dst.join("a").join("enlace");
        assert!(is_link(&new_link).unwrap());
        assert!(same_path(&junction::get_target(&new_link).unwrap(), &outside));
    }

    #[test]
    fn refuses_existing_destination() {
        let tmp = TempDir::new();
        let (dir, _) = precious_dir(tmp.path());
        let src = tmp.path().join("src");
        fs::create_dir(&src).unwrap();
        assert!(copy_tree(&src, &dir, &AtomicU64::new(0)).is_err());
        assert!(dir.join("importante.txt").exists());
    }
}
