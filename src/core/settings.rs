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
    /// Modo experto: «Mover y enlazar» sin pulsar «Simular» antes (el motor
    /// repite las comprobaciones igualmente).
    #[serde(default)]
    pub one_click: bool,
    /// Modo experto: borrar respaldos para siempre en vez de a la Papelera.
    #[serde(default)]
    pub permanent_delete: bool,
    /// Modo experto: permitir subcarpetas de Program Files / ProgramData.
    #[serde(default)]
    pub allow_program_dirs: bool,
}

impl Settings {
    // Las opciones peligrosas solo cuentan con el modo experto activo.
    pub fn one_click(&self) -> bool {
        self.expert && self.one_click
    }
    pub fn permanent_delete(&self) -> bool {
        self.expert && self.permanent_delete
    }
    pub fn preflight(&self) -> super::preflight::Options {
        super::preflight::Options {
            allow_program_dirs: self.expert && self.allow_program_dirs,
        }
    }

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
        let s = Settings {
            expert: true,
            permanent_delete: true,
            ..Default::default()
        };
        s.save(&path).unwrap();
        assert_eq!(Settings::load(&path), s);
    }

    #[test]
    fn dangerous_options_need_expert_mode() {
        let mut s = Settings {
            expert: false,
            one_click: true,
            permanent_delete: true,
            allow_program_dirs: true,
        };
        assert!(!s.one_click() && !s.permanent_delete() && !s.preflight().allow_program_dirs);
        s.expert = true;
        assert!(s.one_click() && s.permanent_delete() && s.preflight().allow_program_dirs);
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
