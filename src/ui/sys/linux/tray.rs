//! La bandeja: no está en la 0.4.0 de Linux. Cerrar la ventana cierra PathShift.

use std::convert::Infallible;

use eframe::egui;

pub const OFFERED: bool = false;

/// No se puede crear.
pub struct Tray(Infallible);

impl Tray {
    pub fn new(_ctx: &egui::Context, _id: isize) -> Option<Self> {
        None
    }

    pub fn take_quit(&self) -> bool {
        match self.0 {}
    }

    pub fn hide(&self) -> bool {
        match self.0 {}
    }

    pub fn arrive(&self) {
        match self.0 {}
    }

    pub fn show(&self) {
        match self.0 {}
    }

    pub fn tell(&self, _text: &str) {
        match self.0 {}
    }

    pub fn remove(&self) {
        match self.0 {}
    }
}
