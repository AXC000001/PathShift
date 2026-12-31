//! La ventana sin la barra del sistema. Falta (etapa 5): mientras, queda la del sistema.

use std::convert::Infallible;

use eframe::egui::{self, Rect};

/// No se puede crear.
pub struct Frame(Infallible);

impl Frame {
    pub fn new(_ctx: &egui::Context, _id: isize) -> Option<Self> {
        None
    }

    pub fn take_paste(&self) -> bool {
        match self.0 {}
    }

    pub fn on_maximize(&self) -> bool {
        match self.0 {}
    }

    pub fn set_zones(&self, _drag: Rect, _maximize: Rect, _ppp: f32) {
        match self.0 {}
    }

    pub fn set_holes(&self, _holes: [Rect; 1], _ppp: f32) {
        match self.0 {}
    }

    pub fn keep_min_size(&self, _min: (i32, i32)) {
        match self.0 {}
    }
}
