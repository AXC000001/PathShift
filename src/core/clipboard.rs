//! Lo copiado en el Explorador con Ctrl + C, para pegarlo en PathShift.

use std::path::PathBuf;

use super::preflight::clean_path;
pub use super::sys::clipboard::files;

/// Las rutas que existen de un texto, una por línea («Copiar como ruta de acceso» les pone comillas).
pub fn paths_in(text: &str) -> Vec<PathBuf> {
    text.lines().map(|l| PathBuf::from(clean_path(l))).filter(|p| p.is_absolute() && p.exists()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::safe_fs::test_util::TempDir;

    #[test]
    fn a_text_gives_only_paths_that_exist() {
        let tmp = TempDir::new();
        let dir = tmp.path().display();
        assert_eq!(paths_in(&format!("\"{dir}\"\r\nhola\n{dir}\\nada\n.\n  {dir}  ")), [tmp.path(), tmp.path()]);
        assert!(paths_in("un texto cualquiera").is_empty());
    }
}
