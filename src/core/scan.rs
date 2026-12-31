//! «Buscar enlaces»: recorre una carpeta y encuentra symlinks y junctions de
//! carpeta. SOLO LECTURA: no entra en los enlaces ni toca nada.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use walkdir::WalkDir;

use super::preflight::{same_path, strip_verbatim};
use super::sys::links;
use super::LinkKind;

#[derive(Debug, Clone)]
pub struct FoundLink {
    /// Dónde está el enlace.
    pub path: PathBuf,
    /// A dónde apunta (ruta absoluta).
    pub target: PathBuf,
    pub kind: LinkKind,
    /// Ya está en el registro de PathShift.
    pub known: bool,
}

#[derive(Debug, Default)]
pub struct ScanResult {
    pub links: Vec<FoundLink>,
    /// Enlaces que Windows crea por compatibilidad (ocultos + de sistema).
    pub system_skipped: usize,
    /// Enlaces a archivos (no a carpetas): no se vigilan.
    pub file_links: usize,
    /// Carpetas que no se pudieron leer (permisos).
    pub unreadable: usize,
    pub cancelled: bool,
}

/// Busca enlaces de carpeta dentro de `root`. `known` son los orígenes ya
/// registrados; `visited` cuenta entradas revisadas (para la UI).
pub fn find_links(
    root: &Path,
    known: &[PathBuf],
    visited: &AtomicU64,
    cancel: &AtomicBool,
) -> ScanResult {
    let mut out = ScanResult::default();
    for entry in WalkDir::new(root).follow_links(false) {
        if cancel.load(Ordering::Relaxed) {
            out.cancelled = true;
            break;
        }
        visited.fetch_add(1, Ordering::Relaxed);
        let entry = match entry {
            Ok(e) => e,
            Err(_) => {
                out.unreadable += 1;
                continue;
            }
        };
        if !entry.file_type().is_symlink() {
            continue;
        }
        let path = entry.path();
        let meta = match fs::symlink_metadata(path) {
            Ok(m) => m,
            Err(_) => {
                out.unreadable += 1;
                continue;
            }
        };
        if links::made_by_system(&meta) {
            out.system_skipped += 1;
            continue;
        }
        if !links::of_folder(path, &meta) {
            out.file_links += 1;
            continue;
        }
        let Some(target) = link_target(path) else {
            out.unreadable += 1;
            continue;
        };
        let kind = if links::is_junction(path).unwrap_or(false) {
            LinkKind::Junction
        } else {
            LinkKind::Symlink
        };
        out.links.push(FoundLink {
            known: known.iter().any(|k| same_path(k, path)),
            path: path.to_path_buf(),
            target,
            kind,
        });
    }
    out
}

/// Destino absoluto de un enlace (los symlinks relativos se resuelven
/// respecto a la carpeta que contiene el enlace).
pub fn link_target(link: &Path) -> Option<PathBuf> {
    let t = strip_verbatim(&fs::read_link(link).ok()?);
    if t.is_absolute() {
        Some(t)
    } else {
        Some(link.parent()?.join(t))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::safe_fs::test_util::{precious_dir, TempDir};

    fn scan(root: &Path, known: &[PathBuf]) -> ScanResult {
        find_links(root, known, &AtomicU64::new(0), &AtomicBool::new(false))
    }

    #[test]
    fn finds_junctions_without_entering_them() {
        let tmp = TempDir::new();
        let (data, _) = precious_dir(tmp.path());
        let root = tmp.path().join("Roaming");
        fs::create_dir_all(root.join("App1")).unwrap();
        fs::create_dir_all(root.join("App2").join("sub")).unwrap();
        crate::core::safe_fs::test_util::link(&data, root.join("App1").join("Cache")).unwrap();
        crate::core::safe_fs::test_util::link(&data, root.join("App2").join("sub").join("Datos")).unwrap();

        let r = scan(&root, &[]);
        assert_eq!(r.links.len(), 2, "{:?}", r.links);
        assert!(r.links.iter().all(|l| l.kind == crate::core::sys::links::USUAL && !l.known));
        assert!(r.links.iter().all(|l| same_path(&l.target, &data)));
        assert_eq!(r.unreadable, 0);
    }

    #[test]
    fn marks_already_registered_links() {
        let tmp = TempDir::new();
        let (data, _) = precious_dir(tmp.path());
        let root = tmp.path().join("R");
        fs::create_dir(&root).unwrap();
        let link = root.join("App");
        crate::core::safe_fs::test_util::link(&data, &link).unwrap();

        let r = scan(&root, std::slice::from_ref(&link));
        assert_eq!(r.links.len(), 1);
        assert!(r.links[0].known);
    }

    #[test]
    #[cfg_attr(not(windows), ignore = "comprueba cosas de Windows")]
    fn hidden_system_links_are_skipped() {
        let tmp = TempDir::new();
        let (data, _) = precious_dir(tmp.path());
        let root = tmp.path().join("R");
        fs::create_dir(&root).unwrap();
        let link = root.join("Application Data");
        crate::core::safe_fs::test_util::link(&data, &link).unwrap();
        let ok = std::process::Command::new("attrib")
            .args(["+h", "+s", "/l"])
            .arg(&link)
            .status()
            .unwrap()
            .success();
        assert!(ok);

        let r = scan(&root, &[]);
        assert!(r.links.is_empty(), "{:?}", r.links);
        assert_eq!(r.system_skipped, 1);
    }

    #[test]
    fn cancel_stops_the_scan() {
        let tmp = TempDir::new();
        let r = find_links(tmp.path(), &[], &AtomicU64::new(0), &AtomicBool::new(true));
        assert!(r.cancelled);
    }
}
