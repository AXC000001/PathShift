//! Avance de la copia en el icono: en Linux no hay una forma común, y la app funciona igual sin él.

use std::convert::Infallible;

use crate::ui::taskbar::Progress;

/// No se puede crear.
pub struct Taskbar(Infallible);

impl Taskbar {
    pub fn new(_id: isize) -> Option<Self> {
        None
    }

    pub fn set(&mut self, _progress: Option<Progress>) {
        match self.0 {}
    }
}
