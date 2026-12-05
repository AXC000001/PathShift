//! Ajustes del usuario (`%LOCALAPPDATA%\PathShift\settings.json`).

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::i18n::{self, Lang};
use super::LinkKind;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Settings {
    /// Carpeta donde proponer la «Nueva ubicación» (vacío = ninguna).
    #[serde(default)]
    pub default_dest: String,
    /// Tipo de enlace con el que arranca «Crear enlace».
    #[serde(default = "default_kind")]
    pub default_kind: LinkKind,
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
    /// Idioma de la interfaz (`None` = el de Windows).
    #[serde(default)]
    pub language: Option<Lang>,
    /// Tamaño de la interfaz (`None` = Normal, 90 %).
    #[serde(default)]
    pub ui_scale: Option<f32>,
}

/// Junction: funciona sin Modo de desarrollador ni administrador.
fn default_kind() -> LinkKind {
    LinkKind::Junction
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            default_dest: String::new(),
            default_kind: default_kind(),
            expert: false,
            one_click: false,
            permanent_delete: false,
            allow_program_dirs: false,
            language: None,
            ui_scale: None,
        }
    }
}

impl Settings {
    /// Nueva ubicación propuesta para mover `source`: carpeta por defecto + nombre.
    pub fn suggest_dest(&self, source: &Path) -> Option<PathBuf> {
        let root = self.default_dest.trim();
        if root.is_empty() {
            return None;
        }
        Some(Path::new(root).join(source.file_name()?))
    }

    /// Idioma efectivo: el elegido o, si no, el de Windows.
    pub fn lang(&self) -> Lang {
        self.language.unwrap_or_else(i18n::system)
    }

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
            ui_scale: Some(0.8),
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
            ..Default::default()
        };
        assert!(!s.one_click() && !s.permanent_delete() && !s.preflight().allow_program_dirs);
        s.expert = true;
        assert!(s.one_click() && s.permanent_delete() && s.preflight().allow_program_dirs);
    }

    #[test]
    fn old_settings_file_gets_new_defaults() {
        let tmp = TempDir::new();
        let path = tmp.path().join("settings.json");
        fs::write(&path, br#"{"expert": true}"#).unwrap();
        let s = Settings::load(&path);
        assert!(s.expert);
        assert_eq!(s.default_kind, LinkKind::Junction);
        assert!(s.default_dest.is_empty());
    }

    #[test]
    fn suggest_dest_joins_folder_name() {
        let mut s = Settings::default();
        let src = Path::new(r"C:\Users\X\AppData\Roaming\Discord");
        assert_eq!(s.suggest_dest(src), None);
        s.default_dest = r"D:\AppData ".into();
        assert_eq!(s.suggest_dest(src), Some(PathBuf::from(r"D:\AppData\Discord")));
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
