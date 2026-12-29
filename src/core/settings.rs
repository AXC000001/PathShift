//! Ajustes del usuario (`settings.json`, en la carpeta de datos).

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::data_dir;
use super::durable;
use super::effects::Effects;
use super::i18n::{self, Lang};
use super::interface::Interface;
use super::keys::{Act, Keys};
use super::LinkKind;

/// Orden de «Mis enlaces». Lo que necesita atención va arriba con cualquiera.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LinksOrder {
    #[default]
    Recent,
    Name,
    Size,
    /// Por disco de destino.
    Drive,
}

/// Dónde estaba la ventana al cerrar.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct WindowPlace {
    /// Esquina y tamaño, sin contar el tamaño de la interfaz.
    pub pos: [f32; 2],
    pub size: [f32; 2],
    pub maximized: bool,
    /// Un punto de la barra de título en píxeles, para saber si ese monitor sigue ahí.
    pub title_px: [i32; 2],
}

/// Carpeta a un clic en el menú.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Shortcut {
    pub name: String,
    pub path: PathBuf,
}

impl Shortcut {
    /// Con el nombre de la carpeta (o la letra, si es un disco).
    pub fn new(path: PathBuf) -> Self {
        let name = path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned());
        Self { name, path }
    }
}

/// Colores de la app.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ColorMode {
    /// El azul del icono, casi negro. Antes la de serie se llamaba «PathShift».
    #[serde(alias = "PathShift")]
    Abyss,
    Deep,
    /// Los colores de las primeras versiones.
    Retro,
    Dark,
    Light,
    /// Claro u oscuro, lo que tenga puesto Windows. De fábrica (decidido por el usuario).
    #[default]
    Windows,
}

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
    /// Modo experto: «Mover carpeta» sin esperar a la revisión (el motor
    /// repite las comprobaciones igualmente).
    #[serde(default)]
    pub one_click: bool,
    /// Modo experto: borrar respaldos para siempre en vez de a la Papelera.
    #[serde(default)]
    pub permanent_delete: bool,
    /// Modo experto: permitir subcarpetas de Program Files / ProgramData.
    #[serde(default)]
    pub allow_program_dirs: bool,
    /// Modo experto: al terminar de mover, quitar el original en vez de guardarlo
    /// como respaldo.
    #[serde(default)]
    pub no_backups: bool,
    /// Idioma de la interfaz (`None` = el de Windows).
    #[serde(default)]
    pub language: Option<Lang>,
    /// Escala real de la interfaz (`None` = Normal). En pantalla se enseña como parte
    /// de la normal (`theme::percent`).
    #[serde(default)]
    pub ui_scale: Option<f32>,
    /// Último tamaño que no es de los que se ofrecen, para poder volver a él.
    #[serde(default)]
    pub custom_scale: Option<f32>,
    #[serde(default)]
    pub links_order: LinksOrder,
    /// Dónde va el menú y cómo se ven los atajos y los discos.
    #[serde(default)]
    pub interface: Interface,
    #[serde(default)]
    pub keys: Keys,
    /// Efectos de movimiento.
    #[serde(default)]
    pub effects: Effects,
    /// Atajos: de dónde se suelen sacar cosas.
    #[serde(default = "appdata")]
    pub shortcuts_from: Vec<Shortcut>,
    /// Dónde se suelen guardar.
    #[serde(default)]
    pub shortcuts_to: Vec<Shortcut>,
    /// Colores de la app.
    #[serde(default)]
    pub colors: ColorMode,
    /// Al cerrar la ventana, PathShift se queda junto al reloj en vez de cerrarse.
    #[serde(default)]
    pub close_to_tray: bool,
    /// Tamaño y posición de la ventana (`None` = los de fábrica).
    #[serde(default)]
    pub window: Option<WindowPlace>,
}

/// Junction: funciona sin Modo de desarrollador ni administrador.
fn default_kind() -> LinkKind {
    LinkKind::Junction
}

/// Atajos de fábrica: las dos carpetas de AppData.
fn appdata() -> Vec<Shortcut> {
    [("Roaming", "APPDATA"), ("Local", "LOCALAPPDATA")]
        .iter()
        .filter_map(|(name, var)| Some(Shortcut { name: (*name).to_owned(), path: std::env::var_os(var)?.into() }))
        .collect()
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
            no_backups: false,
            language: None,
            ui_scale: None,
            custom_scale: None,
            links_order: LinksOrder::default(),
            interface: Interface::default(),
            keys: Keys::default(),
            effects: Effects::default(),
            shortcuts_from: appdata(),
            shortcuts_to: Vec::new(),
            colors: ColorMode::default(),
            close_to_tray: false,
            window: None,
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
            no_backups: self.expert && self.no_backups,
            permanent: self.permanent_delete(),
        }
    }

    pub fn default_path() -> Option<PathBuf> {
        data_dir::file(data_dir::SETTINGS)
    }

    /// Si no existe o está dañado se usan los valores por defecto (los más
    /// prudentes), sin sobrescribir el archivo dañado.
    /// Si el archivo está dañado, guarda una copia aparte (el siguiente guardado lo pisaría) y dice dónde.
    pub fn rescue(path: &Path) -> Option<PathBuf> {
        let bytes = fs::read(path).ok()?;
        serde_json::from_slice::<Self>(&bytes).err()?;
        let aside = path.with_extension("json.bad");
        durable::save(&aside, &bytes).ok()?;
        Some(aside)
    }

    pub fn load(path: &Path) -> Self {
        let mut s: Self = fs::read(path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        s.interface = s.interface.sane();
        s.keys = s.keys.sane();
        s.effects = s.effects.sane();
        if let Some(combo) = s.interface.combo.take().filter(|c| c.is_free()) {
            let _ = s.keys.set(Act::Panel, combo);
        }
        s
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        durable::save(path, &serde_json::to_vec_pretty(self).map_err(io::Error::other)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::interface::MenuPlace;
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
            links_order: LinksOrder::Size,
            interface: Interface { menu: MenuPlace::Top, panel_y: 0.5, ..Default::default() },
            shortcuts_from: vec![Shortcut::new(r"D:\Juegos".into())],
            shortcuts_to: vec![Shortcut::new(r"D:\".into())],
            ..Default::default()
        };
        s.save(&path).unwrap();
        assert_eq!(Settings::load(&path), s);
    }

    #[test]
    fn a_damaged_file_is_kept_aside() {
        let tmp = TempDir::new();
        let path = tmp.path().join("settings.json");
        assert_eq!(Settings::rescue(&path), None);
        Settings::default().save(&path).unwrap();
        assert_eq!(Settings::rescue(&path), None);
        fs::write(&path, b"{ roto").unwrap();
        let aside = Settings::rescue(&path).unwrap();
        Settings::load(&path).save(&path).unwrap();
        assert_eq!(fs::read(aside).unwrap(), b"{ roto");
    }

    #[test]
    fn dangerous_options_need_expert_mode() {
        let mut s = Settings {
            expert: false,
            one_click: true,
            permanent_delete: true,
            allow_program_dirs: true,
            no_backups: true,
            ..Default::default()
        };
        assert!(!s.one_click() && !s.permanent_delete() && s.preflight() == Default::default());
        s.expert = true;
        assert!(s.one_click() && s.permanent_delete() && s.preflight().allow_program_dirs);
        assert!(s.preflight().no_backups && s.preflight().permanent);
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
        assert_eq!(s.shortcuts_from.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["Roaming", "Local"]);
    }

    /// Quien viene de una versión sin menú ni colores a elegir se encuentra las pestañas arriba y los colores de Windows.
    #[test]
    fn older_settings_get_the_menu_on_top_and_the_colors_of_windows() {
        let tmp = TempDir::new();
        let path = tmp.path().join("settings.json");
        fs::write(&path, br#"{"expert": true}"#).unwrap();
        let s = Settings::load(&path);
        assert_eq!((s.interface.menu, s.interface.panel_right, s.colors), (MenuPlace::Top, true, ColorMode::Windows));
    }

    /// La beta guardaba cosas que ya no existen (bandeja, vista): lo demás se conserva.
    #[test]
    fn settings_from_the_beta_still_load() {
        let tmp = TempDir::new();
        let path = tmp.path().join("settings.json");
        fs::write(&path, br#"{"expert": true, "move_view": "Simple", "colors": "PathShift", "interface": {"menu": "Right", "panel": "Tray",
            "tray": "Drives", "tray_list": true, "tray_zones": [null, 90.0, null], "combo": {"ctrl": true, "alt": false, "shift": false, "key": "J"}}}"#).unwrap();
        let s = Settings::load(&path);
        assert!(s.expert);
        assert_eq!(s.colors, ColorMode::Abyss);
        assert_eq!(s.interface, Interface { menu: MenuPlace::Right, ..Default::default() });
        assert_eq!(s.keys.get(Act::Panel).key, "J", "la tecla que se eligió en la beta");
        s.save(&path).unwrap();
        assert_eq!(Settings::load(&path), s);
    }

    #[test]
    fn a_shortcut_is_named_after_its_folder() {
        assert_eq!(Shortcut::new(r"D:\Mis juegos".into()).name, "Mis juegos");
        assert_eq!(Shortcut::new(r"D:\".into()).name, r"D:\");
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
    }
}
