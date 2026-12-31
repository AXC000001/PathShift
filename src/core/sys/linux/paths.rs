//! Cómo son las rutas en Linux: todas empiezan en `/`, las mayúsculas cuentan y el disco no se ve en ellas.

use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};

use super::mounts::{self, holder, main_of};
use crate::core::i18n::t;
use crate::core::volume::VolumeId;

/// El disco de `p`, por la carpeta donde está conectado: `/`, `/mnt/datos`… Vacío si la ruta no es completa. Las partes de
/// un mismo disco dicen lo mismo. No toca el disco: sirve para dibujar.
pub fn drive_label(p: &Path) -> String {
    if !p.is_absolute() {
        return String::new();
    }
    let mounts = mounts::recent();
    holder(&mounts, p).map_or_else(String::new, |m| main_of(&mounts, m).at.display().to_string())
}

/// Como se le enseña al usuario el disco que `drive_label` llama así: solo el nombre de su carpeta.
pub fn drive_name(label: &str) -> String {
    match Path::new(label).file_name() {
        Some(name) => name.to_string_lossy().into_owned(),
        None if label == "/" => t("Sistema", "System").to_owned(),
        None => label.to_owned(),
    }
}

/// La carpeta donde está conectado el disco de `p`. `None` si la ruta no es completa o es de la red, que puede tardar en
/// contestar.
pub fn drive_root(p: &Path) -> Option<PathBuf> {
    if !p.is_absolute() {
        return None;
    }
    holder(&mounts::recent(), p).filter(|m| !m.is_network()).map(|m| m.at.clone())
}

/// `/mnt/datos/algo` -> `algo`. Con el disco desconectado la ruta no dice dónde acababa él: por eso se mira lo guardado.
pub fn strip_root(p: &Path, disk: Option<&VolumeId>) -> PathBuf {
    let root = disk.and_then(|d| d.root.clone()).filter(|r| p.starts_with(r)).or_else(|| drive_root(p)).unwrap_or_else(|| "/".into());
    p.strip_prefix(root).unwrap_or(p).to_path_buf()
}

/// La ruta limpia, si es completa. Con `..` no se acepta: detrás de un enlace no lleva adonde parece.
pub fn full_path(p: &Path) -> Option<PathBuf> {
    let clear = p.is_absolute() && !p.components().any(|c| c == Component::ParentDir);
    clear.then(|| p.components().collect())
}

/// Lo que en una ruta escrita o pegada se dice de otra forma: `~` es la casa del usuario y los gestores de archivos copian
/// `file:///home/ana/Mi%20carpeta`. `None` si ya es una ruta tal cual.
pub fn spelled_out(text: &str) -> Option<String> {
    if let Some(rest) = text.strip_prefix("~/") {
        let home = std::env::var("HOME").ok().filter(|h| h.starts_with('/'))?;
        return Some(format!("{}/{rest}", home.trim_end_matches('/')));
    }
    let path = text.strip_prefix("file://")?;
    let path = path.strip_prefix("localhost").unwrap_or(path);
    // Uno que se llame «50%20» de verdad viene sin cambiar en algunos.
    let clear = unescaped(path).filter(|p| !Path::new(path).exists() || Path::new(p).exists());
    path.starts_with('/').then(|| clear.unwrap_or_else(|| path.to_owned()))
}

/// Al revés: como se le dice una ruta a otro programa del escritorio.
pub fn file_uri(path: &Path) -> String {
    let plain = |b: u8| b.is_ascii_alphanumeric() || b"/-._~".contains(&b);
    let letters = path.as_os_str().as_encoded_bytes().iter();
    letters.fold("file://".to_owned(), |uri, &b| if plain(b) { uri + char::from(b).encode_utf8(&mut [0]) } else { uri + &format!("%{b:02X}") })
}

/// Los `%20` y demás, como lo que son.
fn unescaped(text: &str) -> Option<String> {
    let mut out = Vec::with_capacity(text.len());
    let mut rest = text.as_bytes();
    while let Some((&first, after)) = rest.split_first() {
        let code = after.get(..2).filter(|_| first == b'%').and_then(|h| u8::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok());
        out.push(code.unwrap_or(first));
        rest = if code.is_some() { &after[2..] } else { after };
    }
    String::from_utf8(out).ok()
}

/// Sus partes, para comparar. «Datos» y «datos» son dos carpetas.
pub fn key(p: &Path) -> Vec<String> {
    p.components().filter(|c| !matches!(c, Component::CurDir)).map(|c| c.as_os_str().to_string_lossy().into_owned()).collect()
}

/// La ruta de verdad, sin enlaces por el camino. Lo que aún no existe se deja como está.
pub fn real(p: &Path) -> PathBuf {
    for known in p.ancestors() {
        if let Ok(real) = known.canonicalize() {
            return match p.strip_prefix(known) {
                Ok(rest) if !rest.as_os_str().is_empty() => real.join(rest),
                _ => real,
            };
        }
    }
    p.to_path_buf()
}

/// El número de disco de `p` o, si no existe, de la carpeta donde estaría.
fn device(p: &Path) -> Option<u64> {
    p.ancestors().find_map(|a| fs::metadata(a).ok()).map(|m| m.dev())
}

/// ¿Están en el mismo disco? Entonces se mueve al instante, sin copiar. Dos partes de un disco (`/` y `/home` en btrfs)
/// no valen: Linux solo mueve dentro de una. Ante la duda, no: copiar siempre funciona.
pub fn same_disk(a: &Path, b: &Path) -> bool {
    let (a, b) = (real(a), real(b));
    let mounts = mounts::now();
    let same_mount = matches!((holder(&mounts, &a), holder(&mounts, &b)), (Some(x), Some(y)) if x.at == y.at);
    same_mount && device(&a).is_some_and(|d| device(&b) == Some(d))
}

/// ¿`child` es `parent`, o está dentro, aunque sus rutas no lo digan? Pasa con los enlaces y con una carpeta conectada
/// en dos sitios. Se compara la carpeta en sí, no su nombre.
pub fn holds(parent: &Path, child: &Path) -> bool {
    let same = |m: &fs::Metadata| (m.dev(), m.ino());
    let Ok(wanted) = fs::metadata(parent).map(|m| same(&m)) else { return false };
    real(child).ancestors().any(|a| fs::metadata(a).is_ok_and(|m| same(&m) == wanted))
}

/// En Linux las rutas ya son tal cual.
pub fn verbatim(p: &Path) -> PathBuf {
    std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf())
}

pub fn strip_verbatim(p: &Path) -> PathBuf {
    p.to_path_buf()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::safe_fs::test_util::{link, precious_dir, TempDir};

    #[test]
    fn a_drive_is_called_by_its_folder() {
        assert_eq!(["/", "/mnt/datos", "/run/media/ana/Mi USB", ""].map(drive_name), ["Sistema", "datos", "Mi USB", ""]);
    }

    #[test]
    fn what_is_written_or_pasted_becomes_a_path() {
        let home = std::env::var("HOME").unwrap();
        assert_eq!(spelled_out("~/Juegos"), Some(format!("{home}/Juegos")));
        for (text, path) in [
            ("file:///home/ana/Mi%20carpeta%C3%B1", "/home/ana/Mi carpetañ"), ("file:///home/ana/Mi carpeta", "/home/ana/Mi carpeta"),
            ("file://localhost/x", "/x"), ("file:///x/100%", "/x/100%"), ("file:///x/%zz", "/x/%zz"),
        ] {
            assert_eq!(spelled_out(text).as_deref(), Some(path), "{text}");
        }
        for same in ["/home/ana", "~", "~ana/x", "", "file://servidor/x", "Juegos"] {
            assert_eq!(spelled_out(same), None, "{same}");
        }
        let tmp = TempDir::new();
        let odd = tmp.path().join("a%20b");
        fs::create_dir(&odd).unwrap();
        assert_eq!(spelled_out(&format!("file://{}", odd.display())), Some(odd.display().to_string()));
        assert_eq!(spelled_out(&file_uri(&odd)), Some(odd.display().to_string()));
        assert_eq!(file_uri(Path::new("/home/ana/Mi #1 (ñ)?")), "file:///home/ana/Mi%20%231%20%28%C3%B1%29%3F");
    }

    #[test]
    fn only_clear_paths_are_taken() {
        assert_eq!(full_path(Path::new("/home/ana//x/./y/")), Some("/home/ana/x/y".into()));
        for bad in ["", "x", "./x", "~/x", "/home/ana/../otra", r"C:\Users"] {
            assert_eq!(full_path(Path::new(bad)), None, "{bad}");
        }
    }

    #[test]
    fn capitals_make_another_folder() {
        assert_ne!(key(Path::new("/a/Datos")), key(Path::new("/a/datos")));
        assert_eq!(key(Path::new("/a/datos/")), key(Path::new("/a/datos")));
    }

    #[test]
    fn the_way_inside_the_drive_survives_unplugging_it() {
        let usb = VolumeId { serial: 1, label: "USB".into(), root: Some("/run/media/ana/USB".into()) };
        assert_eq!(strip_root(Path::new("/run/media/ana/USB/a/b"), Some(&usb)), Path::new("a/b"));
        // Uno que no es el suyo no cuenta, y nunca queda una ruta completa: al unirla taparía a la nueva.
        assert!(strip_root(Path::new("/otra/a"), Some(&usb)).is_relative());
        assert!(strip_root(Path::new("/otra/a"), None).is_relative());
    }

    #[test]
    fn a_folder_reached_through_a_link_is_the_same() {
        let tmp = TempDir::new();
        let (dir, _) = precious_dir(tmp.path());
        let other = tmp.path().join("enlace");
        link(&dir, &other).unwrap();
        let inside = other.join("nueva").join("más");
        assert_eq!(real(&inside), real(&dir).join("nueva").join("más"));
        assert!(holds(&dir, &inside) && holds(&dir, &other) && holds(tmp.path(), &inside));
        assert!(!holds(&inside, &dir) && !holds(&dir, tmp.path()));
        assert!(!holds(&dir, &tmp.path().join("datos-reales-2")));
    }

    #[test]
    fn the_same_drive_is_told_apart_by_asking() {
        let tmp = TempDir::new();
        assert!(same_disk(&tmp.path().join("a"), &tmp.path().join("b").join("c")));
        // `/proc` empieza por `/` como todo lo demás, y es otro.
        assert!(!same_disk(tmp.path(), Path::new("/proc/algo")));
        assert!(!drive_label(tmp.path()).is_empty() && drive_label(Path::new("relativa")).is_empty());
    }
}
