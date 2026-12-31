//! La ventanita de las listas: en Linux no hay. Como `room` no da sitio, la lista se abre dentro de la ventana.

use eframe::egui::{self, Rect};

use crate::ui::popup::Place;

pub fn set_leaving(_on: bool) {}

pub fn corner(_owner: isize) -> (i32, i32) {
    (0, 0)
}

pub fn room(_owner: isize) -> Option<Place> {
    None
}

pub fn find(_title: &str) -> Option<isize> {
    None
}

pub fn cut(_id: isize, _band: Option<Rect>, _width: f32, _px: f32, _redraw: bool) {}

pub fn shift(_id: isize, _x: i32, _y: i32) {}

pub fn hide(_id: isize) -> bool {
    false
}

pub fn appear(_id: isize, _at: Place) {}

pub fn dress(_id: isize, _owner: isize) {}

pub fn undress(_id: isize) {}

pub fn wake(_owner: isize) {}

/// El borde de la lista mientras se recoge. No se puede crear.
#[derive(Clone, Copy)]
pub struct Edge(std::convert::Infallible);

impl Edge {
    pub fn new(_over: isize, _place: Place, _band: Rect, _size: egui::Vec2) -> Option<Self> {
        None
    }

    pub fn put(self, _band: Rect, _size: egui::Vec2) {
        match self.0 {}
    }

    pub fn close(self) {
        match self.0 {}
    }
}
