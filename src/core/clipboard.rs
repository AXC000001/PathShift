//! Lo copiado en el Explorador o en el gestor de archivos con Ctrl + C, para pegarlo en PathShift.

use std::path::PathBuf;

use super::preflight::{clean_path, spelled_out};
pub use super::sys::clipboard::files;

/// Las rutas que existen de un texto, una por línea («Copiar como ruta de acceso» les pone comillas).
pub fn paths_in(text: &str) -> Vec<PathBuf> {
    let path = |line| spelled_out(clean_path(line)).unwrap_or_else(|| clean_path(line).to_owned());
    text.lines().map(|l| PathBuf::from(path(l))).filter(|p| p.is_absolute() && p.exists()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::safe_fs::test_util::TempDir;

    #[test]
    #[cfg(target_os = "linux")]
    fn what_a_file_manager_copies_is_understood() {
        let tmp = TempDir::new();
        let dir = tmp.path().join("Mis juegos");
        std::fs::create_dir(&dir).unwrap();
        let link = format!("file://{}", dir.display().to_string().replace(' ', "%20"));
        assert_eq!(paths_in(&format!("{link}\nfile:///no/existe\n{}", dir.display())), [dir.clone(), dir]);
    }

    #[test]
    fn a_text_gives_only_paths_that_exist() {
        let tmp = TempDir::new();
        let dir = tmp.path().display();
        assert_eq!(paths_in(&format!("\"{dir}\"\r\nhola\n{dir}\\nada\n.\n  {dir}  ")), [tmp.path(), tmp.path()]);
        assert!(paths_in("un texto cualquiera").is_empty());
    }
}
