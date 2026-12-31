//! Lo que hay que pedirle a Windows para que una ventana de egui se porte como una lista: sin foco, sin icono en la
//! barra de tareas, siempre sobre la principal y enseñando solo un trozo. Cuándo se hace cada cosa, en `ui/popup.rs`.

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};

use eframe::egui::{self, Rect};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Dwm::{
    DwmSetWindowAttribute, DWMNCRP_DISABLED, DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE, DWMWA_NCRENDERING_POLICY, DWMWA_TRANSITIONS_FORCEDISABLED, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND, DWMWCP_ROUND,
};
use windows_sys::Win32::Graphics::Gdi::{
    ClientToScreen, CombineRgn, CreateRoundRectRgn, CreateSolidBrush, DeleteObject, FillRect, GetMonitorInfoW, MonitorFromWindow, RedrawWindow, ScreenToClient, SetWindowRgn, HDC, HRGN, MONITORINFO, MONITOR_DEFAULTTONEAREST,
    RDW_ERASE, RDW_ERASENOW, RDW_INVALIDATE, RGN_DIFF,
};
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, EnumThreadWindows, GetClientRect, GetCursorPos, GetWindowLongPtrW, GetWindowTextW, PostMessageW, RegisterClassW, SetWindowLongPtrW, SetWindowPos, ShowWindow, WindowFromPoint,
    GWLP_HINSTANCE, GWLP_HWNDPARENT, GWLP_USERDATA, GWL_EXSTYLE, HTTRANSPARENT, MA_NOACTIVATE, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW, SW_HIDE, WM_ERASEBKGND, WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_NCDESTROY, WM_NCHITTEST, WM_PAINT, WNDCLASSW, WS_EX_APPWINDOW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP,
};

use crate::ui::popup::{Place, ROUND};
use crate::ui::theme;

const SUBCLASS_ID: usize = 2;

/// La que se está yendo ya no se entera del ratón: le llega a lo que tenga detrás.
static LEAVING: AtomicBool = AtomicBool::new(false);

pub fn set_leaving(on: bool) {
    LEAVING.store(on, Ordering::Relaxed);
}

/// La esquina de dentro de la ventana, en la pantalla.
pub fn corner(owner: isize) -> (i32, i32) {
    let mut p = POINT { x: 0, y: 0 };
    // SAFETY: ventana de este hilo; `p` es nuestro.
    unsafe { ClientToScreen(owner as HWND, &mut p) };
    (p.x, p.y)
}

/// El monitor donde está la ventana, sin la barra de tareas.
pub fn room(owner: isize) -> Option<Place> {
    let empty = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, rcMonitor: empty, rcWork: empty, dwFlags: 0 };
    // SAFETY: `info` es nuestro y lleva su tamaño.
    let known = unsafe { GetMonitorInfoW(MonitorFromWindow(owner as HWND, MONITOR_DEFAULTTONEAREST), &mut info) } != 0;
    let RECT { left, top, right, bottom } = info.rcWork;
    known.then_some(Place { x: left, y: top, w: right - left, h: bottom - top })
}

/// La ventanita que se llama así, entre las de este hilo.
pub fn find(title: &str) -> Option<isize> {
    struct Look {
        title: String,
        found: HWND,
    }
    unsafe extern "system" fn look(hwnd: HWND, wanted: LPARAM) -> i32 {
        let wanted = &mut *(wanted as *mut Look);
        let mut text = [0u16; 48];
        let len = GetWindowTextW(hwnd, text.as_mut_ptr(), text.len() as i32).max(0) as usize;
        if String::from_utf16_lossy(&text[..len]) == wanted.title {
            wanted.found = hwnd;
            return 0;
        }
        1
    }
    let mut wanted = Look { title: title.to_owned(), found: std::ptr::null_mut() };
    // SAFETY: `wanted` vive hasta que acaba la llamada, que es inmediata.
    unsafe { EnumThreadWindows(GetCurrentThreadId(), Some(look), &raw mut wanted as LPARAM) };
    (!wanted.found.is_null()).then_some(wanted.found as isize)
}

/// Deja a la vista solo `band` (`None`: entera) de una lista de ancho `width`, en puntos, a `px` píxeles por punto.
pub fn cut(hwnd: isize, band: Option<Rect>, width: f32, px: f32, redraw: bool) {
    // SAFETY: ventana de este hilo. Al ponerla, la región pasa a ser de Windows.
    unsafe {
        let region = band.map_or(std::ptr::null_mut(), |b| shape(b, width, px, 0));
        SetWindowRgn(hwnd as HWND, region, i32::from(redraw));
    }
}

/// La lleva a ese punto de la pantalla.
pub fn shift(hwnd: isize, x: i32, y: i32) {
    // SAFETY: ventana de este hilo.
    unsafe { SetWindowPos(hwnd as HWND, std::ptr::null_mut(), x, y, 0, 0, SWP_NOACTIVATE | SWP_NOSIZE | SWP_NOZORDER) };
}

/// `false` si ya no se veía.
pub fn hide(hwnd: isize) -> bool {
    // SAFETY: ventana de este hilo.
    unsafe { ShowWindow(hwnd as HWND, SW_HIDE) != 0 }
}

/// La enseña en su sitio.
pub fn appear(hwnd: isize, at: Place) {
    // SAFETY: ventana de este hilo.
    unsafe { SetWindowPos(hwnd as HWND, std::ptr::null_mut(), at.x, at.y, at.w, at.h, SWP_NOACTIVATE | SWP_FRAMECHANGED | SWP_SHOWWINDOW) };
}

/// Sin foco, sin botón en la barra de tareas, siempre sobre la principal y con las esquinas de Windows.
pub fn dress(hwnd: isize, owner: isize) {
    let hwnd = hwnd as HWND;
    // SAFETY: ventana de este hilo; no se guarda ningún puntero.
    unsafe {
        SetWindowSubclass(hwnd, Some(window_proc), SUBCLASS_ID, 0);
        SetWindowLongPtrW(hwnd, GWLP_HWNDPARENT, owner);
        let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) & !(WS_EX_APPWINDOW as isize);
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, style | (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE) as isize);
        let edge = theme::list_edge();
        let color = u32::from_le_bytes([edge.r(), edge.g(), edge.b(), 0]);
        let corner = DWMWCP_ROUND;
        let no_animation: i32 = 1;
        DwmSetWindowAttribute(hwnd, DWMWA_TRANSITIONS_FORCEDISABLED as u32, std::ptr::from_ref(&no_animation).cast::<c_void>(), 4);
        // En un Windows que no lo conozca se queda con esquinas rectas.
        DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE as u32, std::ptr::from_ref(&corner).cast::<c_void>(), 4);
        DwmSetWindowAttribute(hwnd, DWMWA_BORDER_COLOR as u32, std::ptr::from_ref(&color).cast::<c_void>(), 4);
    }
}

/// Le quita el borde, la sombra y las esquinas de Windows: seguirían alrededor de la ventana entera al recogerse.
pub fn undress(hwnd: isize) {
    let hwnd = hwnd as HWND;
    // SAFETY: ventana de este hilo; no se guarda ningún puntero.
    unsafe {
        let set = |what: i32, value: u32| DwmSetWindowAttribute(hwnd, what as u32, std::ptr::from_ref(&value).cast::<c_void>(), 4);
        set(DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE);
        set(DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND as u32);
        set(DWMWA_NCRENDERING_POLICY, DWMNCRP_DISABLED as u32);
    }
}

/// winit calla un movimiento que acabe donde el último, y sin él la principal no sabe dónde está el ratón cuando la
/// ventanita se quita de encima, y pierde el clic siguiente. Se le cuenta uno a un píxel de ahí.
pub fn wake(owner: isize) {
    let owner = owner as HWND;
    let mut p = POINT { x: 0, y: 0 };
    // SAFETY: ventana de este hilo; `p` es nuestro.
    unsafe {
        if !owner.is_null() && GetCursorPos(&mut p) != 0 && WindowFromPoint(p) == owner && ScreenToClient(owner, &mut p) != 0 {
            PostMessageW(owner, WM_MOUSEMOVE, 0, ((p.y << 16) | ((p.x + 1) & 0xffff)) as LPARAM);
        }
    }
}

/// La forma de un trozo (`band`) de una lista de ancho `width`, en puntos, a `px` píxeles por punto. `thin`: encogida
/// eso por cada lado, en píxeles.
unsafe fn shape(band: Rect, width: f32, px: f32, thin: i32) -> HRGN {
    let at = |v: f32| (v * px).round() as i32;
    let round = (at(2.0 * ROUND) - 2 * thin).max(0);
    CreateRoundRectRgn(thin, at(band.top()) + thin, at(width) + 1 - thin, at(band.bottom()) + 1 - thin, round, round)
}

/// El borde de la lista mientras se recoge. El que pone Windows rodea la ventana entera, no el trozo a la vista, y
/// dibujar otro dentro haría esperar a la principal: es otra ventanita, encima, con forma de marco y de un solo color.
#[derive(Clone, Copy)]
pub struct Edge {
    hwnd: isize,
    /// Píxeles por punto.
    px: f32,
}

impl Edge {
    pub fn new(over: isize, place: Place, band: Rect, size: egui::Vec2) -> Option<Self> {
        let over = over as HWND;
        let name: Vec<u16> = "PathShiftEdge\0".encode_utf16().collect();
        let color = theme::list_edge();
        // SAFETY: ventana de este hilo; los textos y las estructuras viven toda la llamada. Registrar la clase otra
        // vez no hace nada.
        unsafe {
            let exe = GetWindowLongPtrW(over, GWLP_HINSTANCE) as _;
            let mut class: WNDCLASSW = std::mem::zeroed();
            class.lpfnWndProc = Some(edge_proc);
            class.hInstance = exe;
            class.lpszClassName = name.as_ptr();
            RegisterClassW(&class);
            let style = WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
            let hwnd = CreateWindowExW(style, name.as_ptr(), std::ptr::null(), WS_POPUP, place.x, place.y, place.w, place.h, over, std::ptr::null_mut(), exe, std::ptr::null());
            if hwnd.is_null() {
                return None;
            }
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, u32::from_le_bytes([color.r(), color.g(), color.b(), 0]) as isize);
            let edge = Self { hwnd: hwnd as isize, px: place.h as f32 / size.y };
            edge.put(band, size);
            SetWindowPos(hwnd, std::ptr::null_mut(), place.x, place.y, place.w, place.h, SWP_NOACTIVATE | SWP_SHOWWINDOW);
            Some(edge)
        }
    }

    /// Lo pone alrededor de `band`.
    pub fn put(self, band: Rect, size: egui::Vec2) {
        let hwnd = self.hwnd as HWND;
        // SAFETY: ventana de este hilo. Al ponerla, la forma pasa a ser de Windows; la otra se suelta aquí.
        unsafe {
            let all = shape(band, size.x, self.px, 0);
            let inside = shape(band, size.x, self.px, self.px.round().max(1.0) as i32);
            CombineRgn(all, all, inside, RGN_DIFF);
            DeleteObject(inside);
            SetWindowRgn(hwnd, all, 1);
            RedrawWindow(hwnd, std::ptr::null(), std::ptr::null_mut(), RDW_INVALIDATE | RDW_ERASE | RDW_ERASENOW);
        }
    }

    pub fn close(self) {
        // SAFETY: ventana de este hilo; si ya se fue con la lista, falla sin más.
        unsafe { DestroyWindow(self.hwnd as HWND) };
    }
}

unsafe extern "system" fn edge_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_ERASEBKGND => {
            let mut all = RECT { left: 0, top: 0, right: 0, bottom: 0 };
            GetClientRect(hwnd, &mut all);
            let brush = CreateSolidBrush(GetWindowLongPtrW(hwnd, GWLP_USERDATA) as u32);
            FillRect(wparam as HDC, &all, brush);
            DeleteObject(brush);
            1
        }
        WM_NCHITTEST => HTTRANSPARENT as LRESULT,
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

/// Pulsarla no le quita el foco a la principal.
unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM, _id: usize, _data: usize) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => MA_NOACTIVATE as LRESULT,
        WM_NCHITTEST if LEAVING.load(Ordering::Relaxed) => HTTRANSPARENT as LRESULT,
        // Los que ya venían de camino: cada uno la volvería a dibujar.
        WM_MOUSEMOVE if LEAVING.load(Ordering::Relaxed) => 0,
        // Ni se dibuja más: ya enseña lo elegido, y cada dibujo haría esperar a la principal.
        WM_PAINT if LEAVING.load(Ordering::Relaxed) => DefWindowProcW(hwnd, msg, wparam, lparam),
        WM_NCDESTROY => {
            RemoveWindowSubclass(hwnd, Some(window_proc), SUBCLASS_ID);
            DefSubclassProc(hwnd, msg, wparam, lparam)
        }
        _ => DefSubclassProc(hwnd, msg, wparam, lparam),
    }
}
