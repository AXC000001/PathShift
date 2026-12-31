//! Cómo son las rutas en Windows: letras de unidad, `\\?\` y mayúsculas que dan igual.

use std::os::windows::ffi::OsStrExt;
use std::path::{Component, Path, PathBuf, Prefix};

use crate::core::volume::VolumeId;

/// «C:» de `C:\Users\…` (vacío si la ruta no empieza por una unidad).
pub fn drive_label(p: &Path) -> String {
    match strip_verbatim(p).components().next() {
        Some(Component::Prefix(pre)) if matches!(pre.kind(), Prefix::Disk(_)) => {
            pre.as_os_str().to_string_lossy().to_uppercase()
        }
        _ => String::new(),
    }
}

/// Como se le enseña al usuario el disco que `drive_label` llama así.
pub fn drive_name(label: &str) -> String {
    label.to_owned()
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

/// `D:\algo\más` -> `algo\más` (la ruta sin la unidad). La letra ya dice dónde acaba: no hace falta el disco.
pub fn strip_root(p: &Path, _disk: Option<&VolumeId>) -> PathBuf {
    p.components()
        .filter(|c| !matches!(c, Component::Prefix(_) | Component::RootDir))
        .collect()
}

/// Ruta absoluta normalizada; solo se aceptan rutas con letra de unidad (C:\...).
pub fn full_path(p: &Path) -> Option<PathBuf> {
    let has_drive = matches!(
        p.components().next(),
        Some(Component::Prefix(pre)) if matches!(pre.kind(), Prefix::Disk(_))
    );
    if !has_drive || !p.is_absolute() {
        return None;
    }
    std::path::absolute(p).ok()
}

/// Lo que en una ruta escrita o pegada se dice de otra forma. En Windows, nada.
pub fn spelled_out(_text: &str) -> Option<String> {
    None
}

/// Componentes en minúsculas: Windows no distingue mayúsculas en rutas.
pub fn key(p: &Path) -> Vec<String> {
    p.components()
        .filter(|c| !matches!(c, Component::CurDir))
        .map(|c| c.as_os_str().to_string_lossy().to_lowercase())
        .collect()
}

/// En qué disco está, por su letra.
fn volume(p: &Path) -> String {
    key(p).into_iter().next().unwrap_or_default()
}

/// ¿Están en el mismo disco? Entonces se mueve al instante, sin copiar.
pub fn same_disk(a: &Path, b: &Path) -> bool {
    volume(a) == volume(b)
}

/// ¿`child` es `parent`, o está dentro, aunque sus rutas no lo digan? En Windows solo se miran las rutas.
pub fn holds(_parent: &Path, _child: &Path) -> bool {
    false
}

/// Con `\\?\` delante, que es tal cual: sin él Windows no pasa de 260 letras y quita los puntos y espacios
/// del final de los nombres (abriría «a» en vez de «a.»). Para recorrer una carpeta, se pone en la de arriba.
pub fn verbatim(p: &Path) -> PathBuf {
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
pub fn strip_verbatim(p: &Path) -> PathBuf {
    let s = p.as_os_str().to_string_lossy();
    match s.strip_prefix(r"\\?\").or_else(|| s.strip_prefix(r"\??\")) {
        Some(rest) if rest.as_bytes().get(1) == Some(&b':') => PathBuf::from(rest),
        _ => p.to_path_buf(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn root_helpers() {
        let p = Path::new(r"D:\PruebaPathShift\App");
        assert_eq!(drive_root(p).unwrap(), PathBuf::from(r"D:\"));
        assert_eq!(strip_root(p, None), PathBuf::from(r"PruebaPathShift\App"));
        assert!(drive_root(Path::new("relativa")).is_none());
    }
}
