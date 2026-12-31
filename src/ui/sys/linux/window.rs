//! La ventana de PathShift vista por Linux. En Wayland no se puede saber dónde está ni ponerla en un sitio.

use std::convert::Infallible;

use eframe::egui;
use raw_window_handle::{DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, WindowHandle};

use super::window_bar::system_bar;
use crate::core::settings::WindowPlace;

/// Identificador de la ventana para el sistema: aquí no hace falta ninguno.
pub fn id(_cc: &eframe::CreationContext<'_>) -> Option<isize> {
    Some(0)
}

/// Cómo pide PathShift su ventana: sin la barra del escritorio y con el nombre por el que este busca su icono.
pub fn builder() -> egui::ViewportBuilder {
    egui::ViewportBuilder::default().with_app_id("pathshift").with_decorations(system_bar())
}

/// Se pueden soltar carpetas en ella desde otro programa: winit todavía no lo recibe en Wayland.
pub fn takes_drops() -> bool {
    ["WAYLAND_DISPLAY", "WAYLAND_SOCKET"].iter().all(|v| std::env::var_os(v).is_none_or(|v| v.is_empty()))
}

/// Se abrió otra vez, o hay algo que ver. En Wayland ningún programa se puede poner delante: al menos, su icono avisa.
pub fn come_front(ctx: &egui::Context) {
    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
    ctx.send_viewport_cmd(egui::ViewportCommand::RequestUserAttention(egui::UserAttentionType::Informational));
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
