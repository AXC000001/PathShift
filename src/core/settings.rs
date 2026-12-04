//! Ajustes del usuario (`%LOCALAPPDATA%\PathShift\settings.json`).

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq)]
pub struct Settings {
    /// «Modo experto»: sin ventanas de confirmación. Las protecciones del motor
    /// (rutas prohibidas, journal, rollback, Papelera) siguen activas.
    #[serde(default)]
    pub expert: bool,
}

impl Settings {
    pub fn default_path() -> Option<PathBuf> {
        std::env::var_os("LOCALAPPDATA")
            .map(|p| PathBuf::from(p).join("PathShift").join("settings.json"))
    }

    /// Si no existe o está dañado se usan los valores por defecto (los más
    /// prudentes), sin sobrescribir el archivo dañado.
    pub fn load(path: &Path) -> Self {
        fs::read(path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    /// Escritura atómica: archivo temporal + renombrar encima.
    pub fn save(&self, path: &Path) -> io::Result<()> {
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("json.tmp");
        fs::write(&tmp, serde_json::to_vec_pretty(self).map_err(io::Error::other)?)?;
        fs::rename(&tmp, path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::safe_fs::test_util::TempDir;

    #[test]
    fn saves_and_loads() {
        let tmp = TempDir::new();
        let path = tmp.path().join("sub").join("settings.json");
        assert_eq!(Settings::load(&path), Settings::default());
        let s = Settings { expert: true };
        s.save(&path).unwrap();
        assert_eq!(Settings::load(&path), s);
    }

    #[test]
    fn corrupt_file_means_safe_defaults() {
        let tmp = TempDir::new();
        let path = tmp.path().join("settings.json");
        fs::write(&path, b"{ roto").unwrap();
        assert!(!Settings::load(&path).expert);
        assert!(Settings::default_path().unwrap().ends_with(r"PathShift\settings.json"));
    }
}
