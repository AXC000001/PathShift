//! Rutas: limpiarlas, compararlas y proponer dónde guardar.

use std::fs;
use std::path::{Component, Path, PathBuf, Prefix};
use std::os::windows::ffi::OsStrExt;

use crate::core::safe_fs;

/// «C:» de `C:\Users\…` (vacío si la ruta no empieza por una unidad).
pub fn drive_label(p: &Path) -> String {
    match strip_verbatim(p).components().next() {
        Some(Component::Prefix(pre)) if matches!(pre.kind(), Prefix::Disk(_)) => {
            pre.as_os_str().to_string_lossy().to_uppercase()
        }
        _ => String::new(),
    }
}

/// Primer nombre libre junto a `dest`. Primero uno que diga de dónde viene la
/// carpeta («Google (x86)», «Google (Roaming)») y, si no se puede, «X (2)», «X (3)»…
/// Libre = no existe ni él ni su copia parcial. `None` si no hay nombre o están
/// todos ocupados.
pub fn free_dest(source: &Path, dest: &Path) -> Option<PathBuf> {
    let name = dest.file_name()?.to_string_lossy().into_owned();
    let parent_name = |p: &Path| Some(p.parent()?.file_name()?.to_string_lossy().into_owned());
    let origin = parent_name(source)
        // Si el destino está en una carpeta que se llama igual, no aclara nada.
        .filter(|o| !parent_name(dest).is_some_and(|d| d.eq_ignore_ascii_case(o)))
        .map(|o| if o.eq_ignore_ascii_case("Program Files (x86)") { "x86".to_owned() } else { o });
    origin
        .into_iter()
        .chain((2..=99).map(|n: u32| n.to_string()))
        .map(|tag| dest.with_file_name(format!("{name} ({tag})")))
        .find(|p| {
            fs::symlink_metadata(p).is_err()
                && fs::symlink_metadata(with_suffix(p, safe_fs::STAGING_SUFFIX)).is_err()
        })
}

/// Lo que se escribe o pega en una ruta, sin espacios ni las comillas que pone
/// «Copiar como ruta de acceso» del Explorador.
pub fn clean_path(text: &str) -> &str {
    text.trim().trim_matches('"').trim()
}

/// Si `dest` es una carpeta que ya existe, el usuario indicó DÓNDE guardar: se
/// añade el nombre de la carpeta a mover (igual que «Examinar»). Si ya termina en
/// ese nombre no se cambia: ahí el destino está ocupado de verdad.
pub fn dest_in_folder(source: &Path, dest: &Path) -> PathBuf {
    let same_name = |a: &std::ffi::OsStr, b: &std::ffi::OsStr| same_path(Path::new(a), Path::new(b));
    match source.file_name() {
        Some(name)
            if dest.is_absolute() && dest.is_dir() && !dest.file_name().is_some_and(|d| same_name(d, name)) =>
        {
            dest.join(name)
        }
        _ => dest.to_path_buf(),
    }
}

/// Ruta absoluta normalizada; solo se aceptan rutas con letra de unidad (C:\...).
pub(super) fn full_path(p: &Path) -> Option<PathBuf> {
    let has_drive = matches!(
        p.components().next(),
        Some(Component::Prefix(pre)) if matches!(pre.kind(), Prefix::Disk(_))
    );
    if !has_drive || !p.is_absolute() {
        return None;
    }
    std::path::absolute(p).ok()
}

/// Componentes en minúsculas: Windows no distingue mayúsculas en rutas.
fn key(p: &Path) -> Vec<String> {
    p.components()
        .filter(|c| !matches!(c, Component::CurDir))
        .map(|c| c.as_os_str().to_string_lossy().to_lowercase())
        .collect()
}

pub(crate) fn same_path(a: &Path, b: &Path) -> bool {
    path_key(a) == path_key(b)
}

/// Dos rutas que son la misma dan lo mismo: para buscar entre muchas.
pub(crate) fn path_key(p: &Path) -> Vec<String> {
    key(&strip_verbatim(p))
}

/// `true` si `child` está estrictamente dentro de `parent` (por componentes).
pub(crate) fn is_inside(child: &Path, parent: &Path) -> bool {
    let (c, p) = (key(child), key(parent));
    c.len() > p.len() && c.starts_with(&p)
}

pub(super) fn volume(p: &Path) -> String {
    key(p).into_iter().next().unwrap_or_default()
}

/// `D:\x` + `.pathshift-bak` -> `D:\x.pathshift-bak`.
pub(crate) fn with_suffix(p: &Path, suffix: &str) -> PathBuf {
    let mut name = p.file_name().unwrap_or_default().to_os_string();
    name.push(suffix);
    p.with_file_name(name)
}

/// Con `\\?\` delante, que es tal cual: sin él Windows no pasa de 260 letras y quita los puntos y espacios
/// del final de los nombres (abriría «a» en vez de «a.»). Para recorrer una carpeta, se pone en la de arriba.
pub(crate) fn verbatim(p: &Path) -> PathBuf {
    let full = std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf());
    let Some(Component::Prefix(pre)) = full.components().next() else { return full };
    let (mut out, rest) = match pre.kind() {
        Prefix::Disk(_) => (std::ffi::OsString::from(r"\\?\"), full.as_os_str().to_os_string()),
        // `\\servidor\sitio` pasa a `\\?\UNC\servidor\sitio`.
        Prefix::UNC(..) => {
            let rest: Vec<u16> = full.as_os_str().encode_wide().skip(1).collect();
            (r"\\?\UNC".into(), std::os::windows::ffi::OsStringExt::from_wide(&rest))
        }
        _ => return full,
    };
    out.push(rest);
    out.into()
}

/// Quita los prefijos `\\?\` y `\??\` que Windows añade al leer enlaces.
pub(crate) fn strip_verbatim(p: &Path) -> PathBuf {
    let s = p.as_os_str().to_string_lossy();
    match s.strip_prefix(r"\\?\").or_else(|| s.strip_prefix(r"\??\")) {
        Some(rest) if rest.as_bytes().get(1) == Some(&b':') => PathBuf::from(rest),
        _ => p.to_path_buf(),
    }
}
