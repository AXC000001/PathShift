//! Quita a la ventana la barra de Windows sin que deje de ser una ventana normal.
//!
//! Solo se le quita el hueco de su barra (`WM_NCCALCSIZE`) y se le dice qué hay en cada punto (`WM_NCHITTEST`); así
//! mover, estirar, doble clic, acomodar ventanas, sombra y animaciones los hace Windows. La barra propia la dibuja
//! `ui/window_bar.rs`.

use std::cell::Cell;
use std::ffi::c_void;

use eframe::egui::{self, Rect};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::ScreenToClient;
use windows_sys::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow, GetSystemMetricsForDpi};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, TrackMouseEvent, TME_LEAVE, TME_NONCLIENT, TRACKMOUSEEVENT, VK_CONTROL, VK_MENU, VK_SHIFT, VK_V};
use windows_sys::Win32::UI::Shell::{
    DefSubclassProc, RemoveWindowSubclass, SHAppBarMessage, SetWindowSubclass, ABM_GETSTATE, ABS_AUTOHIDE, APPBARDATA,
};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const SUBCLASS_ID: usize = 1;

/// No está en las secciones de windows-sys que usamos.
const WM_NCMOUSELEAVE: u32 = 0x02A2;

/// Lo que comparten el dibujo y los mensajes de Windows (los dos en el mismo hilo).
struct Shared {
    ctx: egui::Context,
    /// En píxeles de la ventana: por dónde se arrastra y el botón de agrandar.
    drag: Cell<RECT>,
    maximize: Cell<RECT>,
    /// Lo que se pulsa dentro de la barra: ahí no se arrastra.
    holes: Cell<[RECT; 1]>,
    /// El ratón está sobre «agrandar» (esa zona es de Windows: egui no lo ve).
    hover: Cell<bool>,
    pressed: Cell<bool>,
    /// Tamaño mínimo del contenido, en píxeles (cambia con el tamaño de la interfaz).
    min: Cell<(i32, i32)>,
    /// Se pulsó Ctrl + V: si lo copiado son archivos, a egui no le llega nada.
    paste: Cell<bool>,
}

/// La ventana sin la barra de Windows.
pub struct Frame {
    hwnd: isize,
    shared: &'static Shared,
}

impl Frame {
    /// `None` si no se pudo: queda la barra de Windows.
    pub fn new(ctx: &egui::Context, id: isize) -> Option<Self> {
        let hwnd = id as HWND;
        let empty = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        // Vive tanto como la ventana, que dura lo que la app.
        let shared: &'static Shared = Box::leak(Box::new(Shared {
            ctx: ctx.clone(),
            drag: Cell::new(empty),
            maximize: Cell::new(empty),
            holes: Cell::new([empty; 1]),
            hover: Cell::new(false),
            pressed: Cell::new(false),
            min: Cell::new((0, 0)),
            paste: Cell::new(false),
        }));
        // SAFETY: ventana de este hilo; `shared` no se libera nunca.
        if unsafe { SetWindowSubclass(hwnd, Some(window_proc), SUBCLASS_ID, std::ptr::from_ref(shared) as usize) } == 0 {
            return None;
        }
        // El contenido gana el alto de la barra quitada: se le resta a la ventana.
        // SAFETY: ventana válida de este hilo.
        unsafe { shrink(hwnd, GetDpiForWindow(hwnd)) };
        Some(Self { hwnd: id, shared })
    }

    /// Se pulsó Ctrl + V desde la última vez.
    pub fn take_paste(&self) -> bool {
        self.shared.paste.take()
    }

    /// El ratón está sobre «agrandar».
    pub fn on_maximize(&self) -> bool {
        self.shared.hover.get()
    }

    /// Por dónde se arrastra y dónde está «agrandar», en puntos; `ppp`, píxeles por punto.
    pub fn set_zones(&self, drag: Rect, maximize: Rect, ppp: f32) {
        self.shared.maximize.set(to_pixels(maximize, ppp));
        self.shared.drag.set(to_pixels(drag, ppp));
    }

    /// Lo que se pulsa dentro de la barra.
    pub fn set_holes(&self, holes: [Rect; 1], ppp: f32) {
        self.shared.holes.set(holes.map(|r| if r.is_positive() { to_pixels(r, ppp) } else { RECT { left: 0, top: 0, right: 0, bottom: 0 } }));
    }

    /// Lo menos que puede medir el contenido, en píxeles; si ya mide menos, crece.
    pub fn keep_min_size(&self, min: (i32, i32)) {
        if self.shared.min.replace(min) != min {
            let hwnd = self.hwnd as HWND;
            let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
            // SAFETY: ventana válida de este hilo. Pedir su mismo tamaño hace que
            // Windows le aplique el mínimo nuevo.
            unsafe {
                if IsZoomed(hwnd) == 0 && IsIconic(hwnd) == 0 && GetWindowRect(hwnd, &mut r) != 0 {
                    let (w, h) = with_border(hwnd, min);
                    let size = ((r.right - r.left).max(w), (r.bottom - r.top).max(h));
                    SetWindowPos(hwnd, std::ptr::null_mut(), 0, 0, size.0, size.1, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
                }
            }
        }
    }
}

fn to_pixels(r: Rect, ppp: f32) -> RECT {
    let px = |v: f32| (v * ppp).round() as i32;
    RECT { left: px(r.left()), top: px(r.top()), right: px(r.right()), bottom: px(r.bottom()) }
}

fn inside(r: &RECT, p: POINT) -> bool {
    p.x >= r.left && p.x < r.right && p.y >= r.top && p.y < r.bottom
}

/// Qué hay en un punto del interior de la ventana, para Windows. `edge`: grosor del
/// borde de arriba por el que se estira (0 si está maximizada).
fn hit(p: POINT, width: i32, edge: i32, drag: &RECT, maximize: &RECT, holes: &[RECT]) -> u32 {
    if p.y < edge {
        return if p.x < edge {
            HTTOPLEFT
        } else if p.x >= width - edge {
            HTTOPRIGHT
        } else {
            HTTOP
        };
    }
    if inside(maximize, p) {
        HTMAXBUTTON
    } else if inside(drag, p) && !holes.iter().any(|h| inside(h, p)) {
        HTCAPTION
    } else {
        HTCLIENT
    }
}

/// Grosor del borde por el que se estira la ventana.
unsafe fn edge(hwnd: HWND) -> i32 {
    let dpi = GetDpiForWindow(hwnd);
    GetSystemMetricsForDpi(SM_CYSIZEFRAME, dpi) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi)
}

/// Quita a la ventana el alto que Windows reservó para su barra, para que el
/// contenido mida lo que se pidió. Maximizada, lo hace en el tamaño que tendrá al restaurar.
unsafe fn shrink(hwnd: HWND, dpi: u32) {
    let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    let style = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32 & !(WS_MAXIMIZE | WS_MINIMIZE);
    let extra = if AdjustWindowRectExForDpi(&mut r, style, 0, 0, dpi) != 0 { -r.top } else { 0 };
    let refresh = SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE;
    if IsZoomed(hwnd) != 0 {
        SetWindowPos(hwnd, std::ptr::null_mut(), 0, 0, 0, 0, refresh | SWP_NOSIZE);
        let mut place: WINDOWPLACEMENT = std::mem::zeroed();
        place.length = size_of::<WINDOWPLACEMENT>() as u32;
        if GetWindowPlacement(hwnd, &mut place) != 0 {
            place.rcNormalPosition.bottom -= extra;
            SetWindowPlacement(hwnd, &place);
        }
    } else if GetWindowRect(hwnd, &mut r) != 0 {
        SetWindowPos(hwnd, std::ptr::null_mut(), 0, 0, r.right - r.left, r.bottom - r.top - extra, refresh);
    }
}

/// Tamaño de la ventana para un contenido dado: suma los bordes, sin la barra de título.
unsafe fn with_border(hwnd: HWND, content: (i32, i32)) -> (i32, i32) {
    let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    let style = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32 & !(WS_MAXIMIZE | WS_MINIMIZE);
    AdjustWindowRectExForDpi(&mut r, style, 0, 0, GetDpiForWindow(hwnd));
    (content.0 + r.right - r.left, content.1 + r.bottom)
}

unsafe fn taskbar_hides() -> bool {
    let mut data: APPBARDATA = std::mem::zeroed();
    data.cbSize = size_of::<APPBARDATA>() as u32;
    SHAppBarMessage(ABM_GETSTATE, &mut data) as u32 & ABS_AUTOHIDE != 0
}

/// Mensajes de la ventana que cambian; los demás siguen su camino normal.
unsafe extern "system" fn window_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    data: usize,
) -> LRESULT {
    let shared = &*(data as *const c_void).cast::<Shared>();
    let next = || DefSubclassProc(hwnd, msg, wparam, lparam);
    let on_maximize = wparam == HTMAXBUTTON as usize;
    let set_hover = |on: bool| {
        if !on {
            shared.pressed.set(false);
        }
        if shared.hover.replace(on) != on {
            shared.ctx.request_repaint();
        }
    };
    match msg {
        WM_NCCALCSIZE if wparam != 0 => {
            let params = lparam as *mut NCCALCSIZE_PARAMS;
            let top = (*params).rgrc[0].top;
            // Lados y abajo como siempre; arriba, sin barra.
            let result = next();
            let client = &mut (*params).rgrc[0];
            client.top = top;
            if IsZoomed(hwnd) != 0 {
                // Maximizada, la ventana sobresale de la pantalla lo que mide el borde.
                client.top += edge(hwnd);
                if taskbar_hides() {
                    // Un hueco para que la barra de tareas oculta pueda salir.
                    client.bottom -= 2;
                }
            }
            result
        }
        WM_GETMINMAXINFO => {
            let result = next();
            let min = shared.min.get();
            if min.0 > 0 {
                let (x, y) = with_border(hwnd, min);
                (*(lparam as *mut MINMAXINFO)).ptMinTrackSize = POINT { x, y };
            }
            result
        }
        WM_NCHITTEST => {
            let result = next();
            if result != HTCLIENT as LRESULT {
                return result;
            }
            let mut p = POINT { x: lparam as i16 as i32, y: (lparam >> 16) as i16 as i32 };
            let mut client = RECT { left: 0, top: 0, right: 0, bottom: 0 };
            ScreenToClient(hwnd, &mut p);
            GetClientRect(hwnd, &mut client);
            let edge = if IsZoomed(hwnd) != 0 { 0 } else { edge(hwnd) };
            hit(p, client.right, edge, &shared.drag.get(), &shared.maximize.get(), &shared.holes.get()) as LRESULT
        }
        WM_NCMOUSEMOVE => {
            set_hover(on_maximize);
            if on_maximize {
                let mut track = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE | TME_NONCLIENT,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                TrackMouseEvent(&mut track);
            }
            next()
        }
        WM_NCMOUSELEAVE => {
            set_hover(false);
            next()
        }
        // Sin esto, Windows dibujaría su botón antiguo encima.
        WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK if on_maximize => {
            shared.pressed.set(true);
            0
        }
        WM_NCLBUTTONUP if on_maximize => {
            if shared.pressed.replace(false) {
                let command = if IsZoomed(hwnd) != 0 { SC_RESTORE } else { SC_MAXIMIZE };
                PostMessageW(hwnd, WM_SYSCOMMAND, command as usize, 0);
            }
            0
        }
        // La primera vez, no al dejarla pulsada. AltGr llega como Ctrl + Alt.
        WM_KEYDOWN if wparam == usize::from(VK_V) && lparam & (1 << 30) == 0 => {
            let down = |key: u16| GetKeyState(i32::from(key)) < 0;
            if down(VK_CONTROL) && !down(VK_SHIFT) && !down(VK_MENU) {
                shared.paste.set(true);
            }
            next()
        }
        WM_DPICHANGED => {
            // Al pasar a un monitor con otra escala, winit vuelve a sumar la barra.
            let result = next();
            if IsZoomed(hwnd) == 0 {
                shrink(hwnd, (wparam & 0xFFFF) as u32);
            }
            result
        }
        WM_NCDESTROY => {
            RemoveWindowSubclass(hwnd, Some(window_proc), SUBCLASS_ID);
            next()
        }
        _ => next(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_knows_what_is_under_the_mouse() {
        let drag = RECT { left: 0, top: 0, right: 850, bottom: 38 };
        let maximize = RECT { left: 900, top: 0, right: 950, bottom: 38 };
        let at = |x, y, edge| hit(POINT { x, y }, 1000, edge, &drag, &maximize, &[RECT { left: 200, top: 4, right: 300, bottom: 44 }]);
        assert_eq!(at(400, 20, 8), HTCAPTION);
        assert_eq!(at(250, 20, 8), HTCLIENT, "una pestaña del menú");
        assert_eq!(at(920, 20, 8), HTMAXBUTTON);
        assert_eq!(at(870, 20, 8), HTCLIENT, "minimizar es de egui");
        assert_eq!(at(980, 20, 8), HTCLIENT, "cerrar es de egui");
        assert_eq!(at(400, 60, 8), HTCLIENT, "contenido");
        assert_eq!((at(3, 2, 8), at(400, 2, 8), at(998, 2, 8)), (HTTOPLEFT, HTTOP, HTTOPRIGHT));
        // Maximizada no se estira: la esquina superior derecha cierra.
        assert_eq!((at(400, 0, 0), at(999, 0, 0)), (HTCAPTION, HTCLIENT));
    }
}
