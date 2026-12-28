//! Una ventanita sin marco para lo que no cabe dentro de la de PathShift (la lista de un selector).
//!
//! egui sabe abrir ventanas; aquí se le pide a Windows lo que le falta para portarse como una lista:
//! no quitarle el foco a la principal, no salir en la barra de tareas ni en Alt + Tab, y aparecer ya
//! dibujada. Las ideas vienen de Dear ImGui (`imgui_impl_win32.cpp`) y de Avalonia (`PopupImpl`), ambos
//! con licencia MIT; el código es propio.

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use eframe::egui::{self, Rect, ViewportBuilder, ViewportId};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_BORDER_COLOR, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND};
use windows_sys::Win32::Graphics::Gdi::{ClientToScreen, GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST};
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumThreadWindows, GetWindowLongPtrW, GetWindowTextW, SetWindowLongPtrW, SetWindowPos, GWLP_HWNDPARENT, GWL_EXSTYLE, MA_NOACTIVATE,
    SWP_FRAMECHANGED, SWP_NOACTIVATE, WM_MOUSEACTIVATE, WM_NCDESTROY, WS_EX_APPWINDOW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
};

use super::theme;

/// Por este nombre se reconoce la ventanita; no se ve en ningún sitio.
const TITLE: &str = "PathShift popup";
const SUBCLASS_ID: usize = 2;
/// Si en este tiempo no se ha dibujado, algo falla: se vuelve a la lista de dentro.
const PATIENCE: Duration = Duration::from_millis(900);

/// La ventana principal. Sin ella (p. ej. en las pruebas) no se abre ninguna otra.
static OWNER: AtomicIsize = AtomicIsize::new(0);
static BROKEN: AtomicBool = AtomicBool::new(false);

pub fn set_owner(hwnd: Option<isize>) {
    OWNER.store(hwnd.unwrap_or(0), Ordering::Relaxed);
}

/// Un sitio de la pantalla, en píxeles: izquierda, arriba, ancho y alto.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
}

impl Place {
    /// `rect`, en puntos de la ventana principal, con la esquina de esta en `origin`.
    fn new(rect: Rect, ppp: f32, origin: (i32, i32)) -> Self {
        let px = |v: f32| (v * ppp).round() as i32;
        Self { x: origin.0 + px(rect.left()), y: origin.1 + px(rect.top()), w: px(rect.width()), h: px(rect.height()) }
    }

    fn fits(&self, screen: &RECT) -> bool {
        self.x >= screen.left && self.y >= screen.top && self.x + self.w <= screen.right && self.y + self.h <= screen.bottom
    }

    fn moved(&self, now: &Self) -> bool {
        (self.x - now.x).abs().max((self.y - now.y).abs()) > 2
    }
}

/// Dónde cae `rect` en la pantalla.
fn on_screen(ctx: &egui::Context, owner: HWND, rect: Rect) -> Place {
    let mut p = POINT { x: 0, y: 0 };
    // SAFETY: ventana de este hilo; `p` es nuestro.
    unsafe { ClientToScreen(owner, &mut p) };
    Place::new(rect, ctx.pixels_per_point(), (p.x, p.y))
}

/// El sitio de `rect` si cabe entero en el monitor de la ventana, sin la barra de tareas.
pub fn place(ctx: &egui::Context, rect: Rect) -> Option<Place> {
    let owner = OWNER.load(Ordering::Relaxed) as HWND;
    if owner.is_null() || ctx.embed_viewports() || BROKEN.load(Ordering::Relaxed) {
        return None;
    }
    let place = on_screen(ctx, owner, rect);
    let empty = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, rcMonitor: empty, rcWork: empty, dwFlags: 0 };
    // SAFETY: `info` es nuestro y lleva su tamaño.
    let known = unsafe { GetMonitorInfoW(MonitorFromWindow(owner, MONITOR_DEFAULTTONEAREST), &mut info) } != 0;
    (known && place.fits(&info.rcWork)).then_some(place)
}

struct Inner {
    place: Place,
    since: Instant,
    drawn: bool,
}

/// Una ventanita abierta.
#[derive(Clone)]
pub struct Popup(Arc<Mutex<Inner>>);

impl Popup {
    pub fn new(place: Place) -> Self {
        Self(Arc::new(Mutex::new(Inner { place, since: Instant::now(), drawn: false })))
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Lo que señalaba (`rect`) ya no está donde estaba, o la ventana principal ya no es la activa.
    pub fn stale(&self, ctx: &egui::Context, rect: Rect) -> bool {
        let owner = OWNER.load(Ordering::Relaxed) as HWND;
        self.lock().place.moved(&on_screen(ctx, owner, rect)) || !ctx.input(|i| i.focused)
    }

    /// Hay que llamarlo en cada fotograma mientras esté abierta. `false`: Windows no la abrió, y ya no se
    /// intentará más.
    pub fn show(&self, ctx: &egui::Context, id: egui::Id, size: egui::Vec2, add: impl Fn(&mut egui::Ui) + Send + Sync + 'static) -> bool {
        {
            let inner = self.lock();
            if !inner.drawn && inner.since.elapsed() > PATIENCE {
                BROKEN.store(true, Ordering::Relaxed);
                return false;
            }
            if !inner.drawn {
                ctx.request_repaint_after(PATIENCE);
            }
        }
        // Nace lejos de la pantalla: se trae cuando ya tiene algo dibujado, y así no parpadea.
        let builder = ViewportBuilder::default()
            .with_title(TITLE)
            .with_position([-30_000.0, -30_000.0])
            .with_inner_size(size)
            .with_decorations(false)
            .with_resizable(false)
            .with_active(false)
            .with_taskbar(false);
        let this = self.clone();
        ctx.show_viewport_deferred(ViewportId(id), builder, move |ctx, _| {
            egui::CentralPanel::default().frame(egui::Frame::none().fill(theme::colors().control)).show(ctx, &add);
            this.settle(ctx);
        });
        true
    }

    /// Tras dibujarse la primera vez, se viste de lista; a la segunda, se trae a su sitio.
    fn settle(&self, ctx: &egui::Context) {
        if ctx.cumulative_pass_nr_for(ctx.viewport_id()) < 1 {
            ctx.request_repaint();
            return;
        }
        let mut inner = self.lock();
        if inner.drawn {
            return;
        }
        let Some(hwnd) = find() else {
            ctx.request_repaint();
            return;
        };
        inner.drawn = true;
        let Place { x, y, w, h } = inner.place;
        // Mover la ventana hace que Windows le hable: que no haya nada cogido.
        drop(inner);
        // SAFETY: ventanas de este hilo; `dress` no guarda punteros.
        unsafe {
            dress(hwnd, OWNER.load(Ordering::Relaxed));
            SetWindowPos(hwnd, std::ptr::null_mut(), x, y, w, h, SWP_NOACTIVATE | SWP_FRAMECHANGED);
        }
        ctx.request_repaint();
    }
}

/// La ventanita, entre las de este hilo.
fn find() -> Option<HWND> {
    unsafe extern "system" fn look(hwnd: HWND, found: LPARAM) -> i32 {
        let mut text = [0u16; 32];
        let len = GetWindowTextW(hwnd, text.as_mut_ptr(), text.len() as i32).max(0) as usize;
        if String::from_utf16_lossy(&text[..len]) == TITLE {
            *(found as *mut HWND) = hwnd;
            return 0;
        }
        1
    }
    let mut found: HWND = std::ptr::null_mut();
    // SAFETY: `found` vive hasta que acaba la llamada, que es inmediata.
    unsafe { EnumThreadWindows(GetCurrentThreadId(), Some(look), &raw mut found as LPARAM) };
    (!found.is_null()).then_some(found)
}

/// Sin foco, sin botón en la barra de tareas, siempre sobre la principal y con las esquinas de Windows.
unsafe fn dress(hwnd: HWND, owner: isize) {
    SetWindowSubclass(hwnd, Some(window_proc), SUBCLASS_ID, 0);
    SetWindowLongPtrW(hwnd, GWLP_HWNDPARENT, owner);
    let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) & !(WS_EX_APPWINDOW as isize);
    SetWindowLongPtrW(hwnd, GWL_EXSTYLE, style | (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE) as isize);
    let edge = theme::list_edge();
    let color = u32::from_le_bytes([edge.r(), edge.g(), edge.b(), 0]);
    let corner = DWMWCP_ROUND;
    // En un Windows que no lo conozca se queda con esquinas rectas.
    DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE as u32, std::ptr::from_ref(&corner).cast::<c_void>(), 4);
    DwmSetWindowAttribute(hwnd, DWMWA_BORDER_COLOR as u32, std::ptr::from_ref(&color).cast::<c_void>(), 4);
}

/// Pulsarla no le quita el foco a la principal.
unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM, _id: usize, _data: usize) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => MA_NOACTIVATE as LRESULT,
        WM_NCDESTROY => {
            RemoveWindowSubclass(hwnd, Some(window_proc), SUBCLASS_ID);
            DefSubclassProc(hwnd, msg, wparam, lparam)
        }
        _ => DefSubclassProc(hwnd, msg, wparam, lparam),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{pos2, vec2};

    #[test]
    fn it_opens_only_where_it_fits_whole() {
        let screen = RECT { left: 0, top: 0, right: 1920, bottom: 1040 };
        let list = |y: f32, origin: (i32, i32)| Place::new(Rect::from_min_size(pos2(100.0, y), vec2(300.0, 240.0)), 1.5, origin);
        // Se sale por arriba de la ventana, pero no de la pantalla.
        assert_eq!(list(-100.0, (200, 200)), Place { x: 350, y: 50, w: 450, h: 360 });
        assert!(list(-100.0, (200, 200)).fits(&screen));
        assert!(!list(-100.0, (200, 100)).fits(&screen), "se saldría por arriba");
        assert!(!list(500.0, (0, 0)).fits(&screen), "taparía la barra de tareas");
        assert!(!list(0.0, (-300, 0)).fits(&screen));
        // Un redondeo no es moverse.
        assert!(!list(0.0, (0, 0)).moved(&list(1.0, (0, 0))) && list(0.0, (0, 0)).moved(&list(0.0, (0, 9))));
    }

    #[test]
    fn without_a_main_window_it_stays_inside() {
        assert!(place(&egui::Context::default(), Rect::from_min_size(pos2(0.0, 0.0), vec2(10.0, 10.0))).is_none());
    }
}
