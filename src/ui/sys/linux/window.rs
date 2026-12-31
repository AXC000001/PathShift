//! La ventana de PathShift vista por Linux. En Wayland no se puede saber dónde está ni ponerla en un sitio.

use std::convert::Infallible;

use eframe::egui;
use raw_window_handle::{DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, WindowHandle};

use crate::core::settings::WindowPlace;

/// Identificador de la ventana para el sistema: aquí no lo usa nadie.
pub fn id(_cc: &eframe::CreationContext<'_>) -> Option<isize> {
    None
}

/// Se recuerda el tamaño, no el sitio.
pub fn on_a_monitor(_place: &WindowPlace) -> bool {
    false
}

pub fn let_others_in_front() {}

/// Dónde está el ratón, preguntado al sistema.
pub fn mouse(_ctx: &egui::Context) -> Option<egui::Pos2> {
    None
}

/// La ventana de PathShift, como dueña de un diálogo. No se puede crear.
pub struct Owner(Infallible);

impl Owner {
    pub fn current() -> Option<Self> {
        None
    }
}

impl HasWindowHandle for Owner {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        match self.0 {}
    }
}

impl HasDisplayHandle for Owner {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        match self.0 {}
    }
}
