//! Dónde va el menú y cómo se ven los atajos y los discos (lo elige el usuario).

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MenuPlace {
    #[default]
    Left,
    Top,
    Right,
    Bottom,
}

impl MenuPlace {
    /// De pie, a un lado (si no, acostado).
    pub fn beside(self) -> bool {
        matches!(self, MenuPlace::Left | MenuPlace::Right)
    }
}

/// Cómo se ven los atajos y los discos.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PanelView {
    /// Tarjeta estrecha que se abre al pasar el ratón.
    #[default]
    Hover,
    Always,
    /// Una flecha al final del menú los enseña, como la bandeja de Windows.
    Tray,
    /// Solo con la combinación de teclas.
    Hidden,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TrayContent {
    #[default]
    Both,
    Shortcuts,
    Drives,
}

/// Combinación de teclas. `key`: el nombre que le da egui.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Combo {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub key: String,
}

impl Default for Combo {
    fn default() -> Self {
        Self { ctrl: true, alt: false, shift: false, key: "B".into() }
    }
}

/// Lo que ya hace otra cosa: edición de texto y tamaño de la interfaz.
const TAKEN: [&str; 10] = ["A", "C", "H", "K", "U", "V", "W", "X", "Y", "Z"];

impl Combo {
    /// Si no estorba al escribir ni pisa otra función. Ctrl + Alt es AltGr: escribe símbolos.
    pub fn is_free(&self) -> bool {
        let function = self.key.len() > 1 && self.key.starts_with('F') && self.key[1..].bytes().all(|b| b.is_ascii_digit());
        let letter = self.key.len() == 1 && self.key.bytes().all(|b| b.is_ascii_alphanumeric());
        let taken = self.ctrl && (TAKEN.contains(&self.key.as_str()) || self.key == "0");
        let closes = self.alt && self.key == "F4";
        (function || letter && self.ctrl != self.alt) && !taken && !closes && !(self.ctrl && self.alt)
    }

    pub fn text(&self, shift: &str) -> String {
        let parts = [(self.ctrl, "Ctrl"), (self.alt, "Alt"), (self.shift, shift), (true, &self.key)];
        parts.iter().filter(|p| p.0).map(|p| p.1).collect::<Vec<_>>().join(" + ")
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Interface {
    pub menu: MenuPlace,
    /// Nombres del menú siempre a la vista (si no, al pasar el ratón).
    pub names: bool,
    pub panel: PanelView,
    /// Lado de la tarjeta, y su altura como parte del sitio libre (0.0 arriba, 1.0 abajo).
    pub panel_right: bool,
    pub panel_y: f32,
    pub panel_width: f32,
    /// Alto elegido para «Desde», «Hacia» y «Discos» (`None`: el de su contenido).
    pub panel_zones: Zones,
    pub tray: TrayContent,
    /// Atajos de la bandeja en lista (si no, iconos).
    pub tray_list: bool,
    /// La bandeja se abre al pasar el ratón (si no, con un clic).
    pub tray_hover: bool,
    pub tray_width: f32,
    pub tray_zones: Zones,
    pub combo: Combo,
}

pub type Zones = [Option<f32>; 3];

/// Límites del ancho de la tarjeta y de la bandeja.
pub const PANEL_MIN: f32 = 200.0;
pub const PANEL_MAX: f32 = 360.0;

impl Default for Interface {
    fn default() -> Self {
        Self {
            menu: MenuPlace::default(),
            names: false,
            panel: PanelView::default(),
            panel_right: false,
            panel_y: 0.0,
            panel_width: 240.0,
            panel_zones: Zones::default(),
            tray: TrayContent::default(),
            tray_list: false,
            tray_hover: false,
            tray_width: 280.0,
            tray_zones: Zones::default(),
            combo: Combo::default(),
        }
    }
}

impl Interface {
    /// Medidas dentro de lo que se puede usar, por si el archivo se tocó a mano.
    pub fn sane(mut self) -> Self {
        let within = |v: f32, min: f32, max: f32, other: f32| if v.is_finite() { v.clamp(min, max) } else { other };
        self.panel_y = within(self.panel_y, 0.0, 1.0, 0.0);
        self.panel_width = within(self.panel_width, PANEL_MIN, PANEL_MAX, 240.0);
        self.tray_width = within(self.tray_width, PANEL_MIN, PANEL_MAX, 280.0);
        for zone in self.panel_zones.iter_mut().chain(&mut self.tray_zones) {
            *zone = zone.filter(|h| h.is_finite() && *h > 0.0);
        }
        if !self.combo.is_free() {
            self.combo = Combo::default();
        }
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_combo_cannot_get_in_the_way() {
        let free = |ctrl, alt, shift, key: &str| Combo { ctrl, alt, shift, key: key.into() }.is_free();
        assert!(Combo::default().is_free());
        assert!(free(true, false, true, "B") && free(false, true, false, "D") && free(false, false, false, "F6"));
        assert!(!free(false, false, false, "B") && !free(false, false, true, "B"), "se dispararía al escribir");
        assert!(!free(true, false, false, "C") && !free(true, false, false, "0") && !free(true, false, true, "Z"));
        assert!(!free(true, true, false, "Q"), "AltGr");
        assert!(!free(false, true, false, "F4") && !free(true, false, false, "Space") && !free(true, false, false, "Escape"));
        assert_eq!(Combo { shift: true, ..Combo::default() }.text("Mayús"), "Ctrl + Mayús + B");
    }

    #[test]
    fn odd_values_are_brought_back() {
        let odd = Interface { panel_width: 9000.0, tray_width: f32::NAN, panel_y: -3.0, panel_zones: [Some(-1.0), Some(90.0), None], combo: Combo { key: "C".into(), ..Combo::default() }, ..Interface::default() };
        let sane = odd.sane();
        assert_eq!((sane.panel_width, sane.tray_width, sane.panel_y), (PANEL_MAX, 280.0, 0.0));
        assert_eq!(sane.panel_zones, [None, Some(90.0), None]);
        assert_eq!(sane.combo, Combo::default());
        let some: Interface = serde_json::from_str(r#"{"menu":"Bottom"}"#).unwrap();
        assert_eq!(some, Interface { menu: MenuPlace::Bottom, ..Interface::default() });
    }
}
