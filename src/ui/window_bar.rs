//! Barra de arriba propia: logo y nombre, el menú si está arriba, y los botones de la ventana.
//!
//! La ventana sigue siendo normal para Windows. Solo se le quita el hueco de su
//! barra (`WM_NCCALCSIZE`) y se le dice qué hay en cada punto (`WM_NCHITTEST`); así
//! mover, estirar, doble clic, acomodar ventanas, sombra y animaciones los hace él.

use std::cell::Cell;
use std::ffi::c_void;

use eframe::egui::{self, Color32, Rect, Vec2};
use egui_phosphor::regular as icon;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::ScreenToClient;
use windows_sys::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow, GetSystemMetricsForDpi};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, TrackMouseEvent, TME_LEAVE, TME_NONCLIENT, TRACKMOUSEEVENT, VK_CONTROL, VK_MENU, VK_SHIFT, VK_V};
use windows_sys::Win32::UI::Shell::{
    DefSubclassProc, RemoveWindowSubclass, SHAppBarMessage, SetWindowSubclass, ABM_GETSTATE, ABS_AUTOHIDE, APPBARDATA,
};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use super::theme;
use crate::core::i18n::t;

/// Alto de la barra (y de la del menú, si va abajo).
pub const HEIGHT: f32 = 48.0;
/// Ancho de cada botón.
const BUTTON_W: f32 = 50.0;
/// Sitio del logo, solo y con el nombre.
const LOGO_W: f32 = 48.0;
const NAME_W: f32 = 120.0;
const CLOSE_RED: Color32 = Color32::from_rgb(196, 43, 28);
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

pub struct WindowBar {
    hwnd: isize,
    shared: &'static Shared,
    logo: Option<egui::TextureHandle>,
}

impl WindowBar {
    /// Cambia la barra de Windows por la nuestra. `None` si no se pudo: queda la suya.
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
        let logo = eframe::icon_data::from_png_bytes(include_bytes!("../../assets/icon.png")).ok().map(|i| {
            let image = egui::ColorImage::from_rgba_unmultiplied([i.width as usize, i.height as usize], &i.rgba);
            let smooth = egui::TextureOptions { mipmap_mode: Some(egui::TextureFilter::Linear), ..egui::TextureOptions::LINEAR };
            ctx.load_texture("logo", image, smooth)
        });
        Some(Self { hwnd: id, shared, logo })
    }

    /// Se pulsó Ctrl + V desde la última vez.
    pub fn take_paste(&self) -> bool {
        self.shared.paste.take()
    }

    /// Que la ventana no se haga más pequeña que lo que cabe; si ya lo es, crece.
    pub fn keep_min_size(&self, ctx: &egui::Context) {
        // Al abrir, la escala de la app aún no está aplicada.
        if ctx.cumulative_pass_nr() < 5 {
            return;
        }
        let min = theme::MIN_WINDOW * ctx.pixels_per_point();
        let min = (min.x.round() as i32, min.y.round() as i32);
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

    /// Logo y, si cabe, el nombre.
    fn show_name(&self, ui: &egui::Ui, bar: Rect, whole: bool) {
        let left = bar.left_center() + Vec2::new(28.0, 0.0);
        if let Some(logo) = &self.logo {
            let at = Rect::from_center_size(left, Vec2::splat(24.0));
            let uv = Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
            ui.painter().image(logo.id(), at, uv, Color32::WHITE);
        }
        if whole {
            let font = theme::strong_font(theme::SIZE_BODY);
            ui.painter().text(left + Vec2::new(20.0, 0.0), egui::Align2::LEFT_CENTER, "PathShift", font, text_color(ui));
        }
    }

    fn show_buttons(&self, ui: &mut egui::Ui, bar: Rect) {
        let ctx = &ui.ctx().clone();
        let text = text_color(ui);
        let maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
        if button(ui, slot(bar, 0.0), icon::X, t("Cerrar", "Close"), Some(CLOSE_RED), text, false) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        // Con el ratón lo pulsa Windows (enseña cómo acomodar la ventana); con teclado, egui.
        let (glyph, name) = if maximized {
            (icon::COPY, t("Restaurar", "Restore"))
        } else {
            (icon::SQUARE, t("Maximizar", "Maximize"))
        };
        if button(ui, slot(bar, 1.0), glyph, name, None, text, self.shared.hover.get()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
        }
        if button(ui, slot(bar, 2.0), icon::MINUS, t("Minimizar", "Minimize"), None, text, false) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
        }
        let ppp = ctx.pixels_per_point();
        self.shared.maximize.set(to_pixels(slot(bar, 1.0), ppp));
        self.shared.drag.set(to_pixels(bar.with_max_x(slot(bar, 2.0).left()), ppp));
    }
}

/// Hueco de un botón de la ventana, contando desde la derecha.
fn slot(bar: Rect, n: f32) -> Rect {
    let right = bar.right() - n * BUTTON_W;
    Rect::from_min_max(egui::pos2(right - BUTTON_W, bar.top()), egui::pos2(right, bar.bottom()))
}

/// La barra de arriba. `note`: aviso junto al nombre (modo experto). `tabs`: ancho del menú,
/// si va aquí. `add` lo dibuja en el sitio libre y dice qué zonas se pulsan. Sin `bar`,
/// la ventana conserva la barra de Windows y esta solo lleva el menú. `height`: menos de `HEIGHT` mientras se va.
pub fn show(ctx: &egui::Context, bar: Option<&WindowBar>, note: Option<&str>, tabs: Option<f32>, height: f32, add: impl FnOnce(&mut egui::Ui, Rect) -> [Rect; 1]) {
    let frame = egui::Frame::none().fill(theme::colors().surface);
    egui::TopBottomPanel::top("window_bar").exact_height(height).show_separator_line(false).frame(frame).show(ctx, |ui| {
        let all = ui.max_rect();
        let mut room = all.shrink2(Vec2::new(8.0, 0.0));
        if let Some(bar) = bar {
            room.max.x = slot(all, 2.0).left() - 8.0;
            let note_w = if note.is_some() { 24.0 } else { 0.0 };
            let whole = tabs.is_none_or(|w| w + NAME_W + note_w <= room.max.x - all.left() - theme::CONTROL_H - 8.0);
            bar.show_name(ui, all, whole);
            room.min.x = all.left() + if whole { NAME_W + 8.0 } else { LOGO_W };
            if let Some(note) = note {
                let text = if tabs.is_some() { icon::LIGHTNING.to_owned() } else { format!("{} {note}", icon::LIGHTNING) };
                let at = egui::pos2(room.min.x + 4.0, all.center().y);
                ui.painter().text(at, egui::Align2::LEFT_CENTER, text, egui::FontId::proportional(theme::SIZE_SMALL), theme::colors().warn);
                room.min.x += note_w;
            }
        }
        let holes = add(ui, room);
        if let Some(bar) = bar {
            let ppp = ctx.pixels_per_point();
            bar.shared.holes.set(holes.map(|r| if r.is_positive() { to_pixels(r.intersect(all), ppp) } else { RECT { left: 0, top: 0, right: 0, bottom: 0 } }));
            bar.show_buttons(ui, all);
        }
        ui.painter().hline(all.x_range(), all.bottom() - 0.5, egui::Stroke::new(1.0_f32, theme::colors().border));
    });
}

/// Apagado si la ventana no es la activa, como hace Windows.
fn text_color(ui: &egui::Ui) -> Color32 {
    if ui.input(|i| i.focused) { theme::colors().text } else { theme::colors().text_weak }
}

fn button(ui: &mut egui::Ui, rect: Rect, glyph: &str, name: &str, hot: Option<Color32>, text: Color32, hover: bool) -> bool {
    let resp = ui.interact(rect, ui.id().with(name), egui::Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, name));
    let (mut fill, mut color) = (Color32::TRANSPARENT, text);
    if hover || resp.hovered() || resp.has_focus() {
        fill = hot.unwrap_or(theme::colors().control_hover);
        color = if hot.is_some() { Color32::WHITE } else { theme::colors().text };
    }
    ui.painter().rect_filled(rect, 0.0, fill);
    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, glyph, egui::FontId::proportional(theme::SIZE_BODY), color);
    resp.clicked()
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
