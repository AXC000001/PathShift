//! La ventana de PathShift vista por Windows: cuál es, dónde cae y dónde está el ratón.

use eframe::egui;
use raw_window_handle::{DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, RawWindowHandle, Win32WindowHandle, WindowHandle};
use windows_sys::Win32::Foundation::POINT;
use windows_sys::Win32::Graphics::Gdi::{MonitorFromPoint, MONITOR_DEFAULTTONULL};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetActiveWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::{AllowSetForegroundWindow, GetCursorPos, ASFW_ANY};

use crate::core::settings::WindowPlace;

/// Identificador de la ventana para Windows.
pub fn id(cc: &eframe::CreationContext<'_>) -> Option<isize> {
    match cc.window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(w) => Some(w.hwnd.get()),
        _ => None,
    }
}

/// Cómo pide PathShift su ventana. La barra de Windows se quita después: hace falta para la sombra y las animaciones.
pub fn builder() -> egui::ViewportBuilder {
    egui::ViewportBuilder::default()
}

/// Se pueden soltar carpetas en ella desde otro programa.
pub fn takes_drops() -> bool {
    true
}

/// La ventana, delante y sin minimizar.
pub fn come_front(ctx: &egui::Context) {
    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
}

/// ¿Sigue conectado el monitor donde estaba la barra de título? Si no, la ventana
/// se abriría donde no se ve.
pub fn on_a_monitor(place: &WindowPlace) -> bool {
    let [x, y] = place.title_px;
    // SAFETY: se pasa por valor; solo consulta.
    !unsafe { MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONULL) }.is_null()
}

/// Deja que la ventana que ya estaba abierta se ponga delante.
pub fn let_others_in_front() {
    // SAFETY: sin punteros.
    unsafe { AllowSetForegroundWindow(ASFW_ANY) };
}

/// Dónde está el ratón dentro de la ventana, preguntado a Windows.
pub fn mouse(ctx: &egui::Context) -> Option<egui::Pos2> {
    let mut p = POINT { x: 0, y: 0 };
    // SAFETY: Windows escribe el punto en `p`, que vive toda la llamada.
    if unsafe { GetCursorPos(&raw mut p) } == 0 {
        return None;
    }
    let window = ctx.input(|i| i.viewport().inner_rect)?;
    let scale = ctx.pixels_per_point();
    Some((egui::pos2(p.x as f32 / scale, p.y as f32 / scale) - window.min).to_pos2())
}

/// La ventana de PathShift, como dueña de un diálogo.
pub struct Owner(std::num::NonZeroIsize);

impl Owner {
    /// La que está en uso.
    pub fn current() -> Option<Self> {
        // SAFETY: solo pregunta por la ventana activa de este hilo.
        let hwnd = unsafe { GetActiveWindow() };
        std::num::NonZeroIsize::new(hwnd as isize).map(Self)
    }
}

impl HasWindowHandle for Owner {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        let raw = Win32WindowHandle::new(self.0);
        // SAFETY: es la ventana de la app, que sigue abierta mientras dura el diálogo.
        Ok(unsafe { WindowHandle::borrow_raw(raw.into()) })
    }
}

impl HasDisplayHandle for Owner {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        Ok(DisplayHandle::windows())
    }
}
