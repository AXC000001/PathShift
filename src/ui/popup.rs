//! Una ventanita sin marco para lo que no cabe dentro de la de PathShift (la lista de un selector).
//!
//! egui sabe abrir ventanas; aquí se le pide a Windows lo que le falta para portarse como una lista:
//! no quitarle el foco a la principal, no salir en la barra de tareas ni en Alt + Tab, y aparecer ya
//! dibujada. Las ideas vienen de Dear ImGui (`imgui_impl_win32.cpp`) y de Avalonia (`PopupImpl`), ambos
//! con licencia MIT; el código es propio.

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use eframe::egui::{self, Rect, ViewportBuilder, ViewportId};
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

use super::{motion, theme};

/// Por este nombre, con su número detrás, se reconoce la ventanita; no se ve en ningún sitio.
const TITLE: &str = "PathShift popup";
const SUBCLASS_ID: usize = 2;
/// Las esquinas mientras se mueve; quieta, las pone Windows.
const ROUND: f32 = 8.0;
/// Si en este tiempo no se ha dibujado, algo falla: se vuelve a la lista de dentro.
const PATIENCE: Duration = Duration::from_millis(900);

/// La ventana principal. Sin ella (p. ej. en las pruebas) no se abre ninguna otra.
static OWNER: AtomicIsize = AtomicIsize::new(0);
static BROKEN: AtomicBool = AtomicBool::new(false);
/// Cuántas se han abierto: cada una es una ventana nueva, aunque la anterior aún se esté yendo.
static COUNT: AtomicUsize = AtomicUsize::new(0);
/// La que se está yendo ya no se entera del ratón: le llega a lo que tenga detrás.
static LEAVING: AtomicBool = AtomicBool::new(false);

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
    /// Lo que mide en puntos y la fila de la que sale, si se mueve.
    size: egui::Vec2,
    row: Option<Rect>,
    /// Desde cuándo está a la vista, en la hora de las animaciones.
    shown: Option<f64>,
    /// El trozo que se ve, en puntos de la ventanita. `None`: entera.
    seen: Option<Rect>,
    leaving: bool,
}

/// Lo que se dibuja en ella.
pub type Draw = Arc<dyn Fn(&mut egui::Ui) + Send + Sync>;

/// La que se está recogiendo.
#[derive(Clone)]
struct Going {
    popup: Popup,
    /// Su borde.
    edge: Option<Edge>,
    size: egui::Vec2,
    draw: Draw,
    /// De dónde a dónde.
    from: Rect,
    row: Rect,
    /// Lo que baja lo de dentro mientras tanto.
    slide: f32,
    /// Desde cuándo. `None`: aún no; antes la principal dibuja lo que cambió al elegir.
    since: Option<f64>,
    pass: u64,
}

fn going_id() -> egui::Id {
    egui::Id::new("popup_going")
}

/// En cada fotograma de la principal: sigue recogiendo la lista que se cerró.
pub fn going(ctx: &egui::Context) {
    let Some(mut g) = ctx.data(|d| d.get_temp::<Going>(going_id())) else { return };
    if g.since.is_none() && ctx.cumulative_pass_nr() > g.pass + 1 {
        g.since = Some(motion::now(ctx));
        if let Some(hwnd) = g.popup.find() {
            // SAFETY: ventana de este hilo.
            unsafe { undress(hwnd) };
        }
        let started = g.clone();
        ctx.data_mut(|d| d.insert_temp(going_id(), started));
    }
    let (_, seconds) = motion::list_times(ctx);
    let t = if seconds > 0.0 { g.since.map_or(0.0, |at| (motion::now(ctx) - at) as f32 / seconds) } else { 1.0 };
    if t >= 1.0 {
        stop_going(ctx);
        return;
    }
    // Solo se recorta: volver a dibujarla le quitaría turnos a la principal.
    let band = motion::band(g.from, g.row, t, true);
    g.popup.roll(band, g.size, g.slide * motion::away(t));
    if let Some(edge) = g.edge {
        edge.put(band, g.size);
    }
    g.popup.show(ctx, g.size, g.draw);
    ctx.request_repaint();
}

fn stop_going(ctx: &egui::Context) {
    if let Some(g) = ctx.data(|d| d.get_temp::<Going>(going_id())) {
        ctx.data_mut(|d| d.remove::<Going>(going_id()));
        if let Some(edge) = g.edge {
            edge.close();
        }
        g.popup.hide();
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
struct Edge {
    hwnd: isize,
    /// Píxeles por punto.
    px: f32,
}

impl Edge {
    fn new(over: HWND, place: Place, band: Rect, size: egui::Vec2) -> Option<Self> {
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
    fn put(self, band: Rect, size: egui::Vec2) {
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

    fn close(self) {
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

/// Una ventanita abierta.
#[derive(Clone)]
pub struct Popup(Arc<Mutex<Inner>>, usize);

impl Popup {
    pub fn new(ctx: &egui::Context, place: Place, size: egui::Vec2, row: Rect) -> Self {
        stop_going(ctx);
        LEAVING.store(false, Ordering::Relaxed);
        let row = (motion::list_times(ctx).0 > 0.0).then_some(row);
        let inner = Inner { place, since: Instant::now(), drawn: false, size, row, shown: None, seen: None, leaving: false };
        Self(Arc::new(Mutex::new(inner)), COUNT.fetch_add(1, Ordering::Relaxed))
    }

    pub fn viewport(&self) -> ViewportId {
        ViewportId(egui::Id::new(("popup", self.1)))
    }

    fn title(&self) -> String {
        format!("{TITLE} {}", self.1)
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Lo que señalaba (`rect`) ya no está donde estaba.
    pub fn moved(&self, ctx: &egui::Context, rect: Rect) -> bool {
        self.lock().place.moved(&on_screen(ctx, OWNER.load(Ordering::Relaxed) as HWND, rect))
    }

    /// Hay que llamarlo en cada fotograma mientras esté abierta. `false`: Windows no la abrió, y ya no se
    /// intentará más.
    pub fn show(&self, ctx: &egui::Context, size: egui::Vec2, draw: Draw) -> bool {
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
            .with_title(self.title())
            .with_position([-30_000.0, -30_000.0])
            .with_inner_size(size)
            .with_decorations(false)
            .with_resizable(false)
            .with_active(false)
            .with_taskbar(false);
        let this = self.clone();
        ctx.show_viewport_deferred(self.viewport(), builder, move |ctx, _| {
            egui::CentralPanel::default().frame(egui::Frame::none().fill(theme::colors().control)).show(ctx, |ui| draw(ui));
            this.settle(ctx);
        });
        true
    }

    /// La expande desde `row`, hacia arriba y hacia abajo. Hay que llamarlo cada vez que se dibuja.
    pub fn unfold(&self, ui: &egui::Ui, row: Rect) {
        let all = ui.max_rect();
        let (seconds, _) = motion::list_times(ui.ctx());
        let (shown, seen) = {
            let inner = self.lock();
            if inner.leaving {
                return;
            }
            (inner.shown, inner.seen)
        };
        let t = shown.map_or(0.0, |at| if seconds > 0.0 { (motion::now(ui.ctx()) - at) as f32 / seconds } else { 1.0 });
        if t < 1.0 {
            let band = motion::band(row, all, t, false);
            // El borde de Windows no sale hasta que se ve entera.
            let edge = egui::Stroke::new(1.0_f32, theme::list_edge());
            ui.painter().rect_stroke(band.shrink(0.5), ROUND, edge);
            self.cut(Some(band), all.size(), true);
            ui.ctx().request_repaint();
        } else if seen.is_some() {
            self.cut(None, all.size(), true);
        }
    }

    /// Deja a la vista solo `band`; con `None`, entera y con las esquinas y el borde de Windows.
    fn cut(&self, band: Option<Rect>, size: egui::Vec2, redraw: bool) {
        let px = {
            let mut inner = self.lock();
            inner.seen = band;
            inner.place.h as f32 / size.y
        };
        // Recortarla hace que Windows le hable: que no haya nada cogido.
        let Some(hwnd) = self.find() else { return };
        // SAFETY: ventana de este hilo. Al ponerla, la región pasa a ser de Windows.
        unsafe {
            let region = band.map_or(std::ptr::null_mut(), |b| shape(b, size.x, px, 0));
            SetWindowRgn(hwnd, region, i32::from(redraw));
        }
    }

    /// Como `cut`, con lo de dentro `down` puntos más abajo. No se vuelve a dibujar: se mueve la ventanita entera y el
    /// recorte, al revés, así que a la vista solo se mueve lo de dentro.
    fn roll(&self, band: Rect, size: egui::Vec2, down: f32) {
        let Place { x, y, h, .. } = self.lock().place;
        let px = h as f32 / size.y;
        // En píxeles enteros los dos, o el recorte temblaría.
        let steps = (down * px).round();
        if let Some(hwnd) = self.find() {
            // SAFETY: ventana de este hilo.
            unsafe { SetWindowPos(hwnd, std::ptr::null_mut(), x, y + steps as i32, 0, 0, SWP_NOACTIVATE | SWP_NOSIZE | SWP_NOZORDER) };
        }
        self.cut(Some(band.translate(egui::Vec2::new(0.0, -steps / px))), size, false);
    }

    /// Ya no recibe el ratón. Mientras se mueve sobre la ventanita, Windows le da a ella todos los turnos de dibujo y
    /// la principal, que es la que aplica lo elegido, espera (medido: más de medio segundo).
    pub fn let_go(&self) {
        self.lock().leaving = true;
        LEAVING.store(true, Ordering::Relaxed);
        wake();
    }

    /// Se cierra recogiéndose en `row` mientras lo de dentro baja `slide`. `still`: sigue en su sitio; si no, se quita sin más.
    pub fn leave(&self, ctx: &egui::Context, size: egui::Vec2, draw: Draw, row: Rect, slide: f32, still: bool) {
        self.let_go();
        let (shown, seen) = {
            let inner = self.lock();
            (inner.shown, inner.seen)
        };
        if !still || shown.is_none() || motion::list_times(ctx).1 <= 0.0 {
            self.hide();
            return;
        }
        let from = seen.unwrap_or(Rect::from_min_size(egui::Pos2::ZERO, size));
        let place = self.lock().place;
        // El de Windows se quita al empezar a moverse: con los dos un instante, no parpadea.
        let edge = self.find().and_then(|hwnd| Edge::new(hwnd, place, from, size));
        let new = Going { popup: self.clone(), edge, size, draw, from, row, slide, since: None, pass: ctx.cumulative_pass_nr() };
        ctx.data_mut(|d| d.insert_temp(going_id(), new));
        ctx.request_repaint();
    }

    /// La quita de la vista ya, sin esperar a la ventana principal.
    fn hide(&self) {
        let Some(hwnd) = self.find() else { return };
        // SAFETY: ventana de este hilo.
        if unsafe { ShowWindow(hwnd, SW_HIDE) } != 0 {
            wake();
        }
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
        let Some(hwnd) = self.find() else {
            ctx.request_repaint();
            return;
        };
        inner.drawn = true;
        let Place { x, y, w, h } = inner.place;
        let (size, row) = (inner.size, inner.row);
        // Mover la ventana hace que Windows le hable: que no haya nada cogido.
        drop(inner);
        // SAFETY: ventanas de este hilo; `dress` no guarda punteros.
        unsafe {
            // Nació visible, y Windows sigue con su animación de abrir ventanas: se esconde para cortarla y sale
            // ya en su sitio, sin otra (`dress` la quita).
            dress(hwnd, OWNER.load(Ordering::Relaxed));
            ShowWindow(hwnd, SW_HIDE);
        }
        if let Some(row) = row {
            self.cut(Some(row), size, false);
        }
        // SAFETY: como arriba.
        unsafe {
            SetWindowPos(hwnd, std::ptr::null_mut(), x, y, w, h, SWP_NOACTIVATE | SWP_FRAMECHANGED | SWP_SHOWWINDOW);
        }
        self.lock().shown = Some(motion::now(ctx));
        ctx.request_repaint();
    }

    /// Su ventana, entre las de este hilo.
    fn find(&self) -> Option<HWND> {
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
        let mut wanted = Look { title: self.title(), found: std::ptr::null_mut() };
        // SAFETY: `wanted` vive hasta que acaba la llamada, que es inmediata.
        unsafe { EnumThreadWindows(GetCurrentThreadId(), Some(look), &raw mut wanted as LPARAM) };
        (!wanted.found.is_null()).then_some(wanted.found)
    }
}

/// winit calla un movimiento que acabe donde el último, y sin él la principal no sabe dónde está el ratón cuando la
/// ventanita se quita de encima, y pierde el clic siguiente. Se le cuenta uno a un píxel de ahí.
fn wake() {
    let owner = OWNER.load(Ordering::Relaxed) as HWND;
    let mut p = POINT { x: 0, y: 0 };
    // SAFETY: ventana de este hilo; `p` es nuestro.
    unsafe {
        if !owner.is_null() && GetCursorPos(&mut p) != 0 && WindowFromPoint(p) == owner && ScreenToClient(owner, &mut p) != 0 {
            PostMessageW(owner, WM_MOUSEMOVE, 0, ((p.y << 16) | ((p.x + 1) & 0xffff)) as LPARAM);
        }
    }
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
    let no_animation: i32 = 1;
    DwmSetWindowAttribute(hwnd, DWMWA_TRANSITIONS_FORCEDISABLED as u32, std::ptr::from_ref(&no_animation).cast::<c_void>(), 4);
    // En un Windows que no lo conozca se queda con esquinas rectas.
    DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE as u32, std::ptr::from_ref(&corner).cast::<c_void>(), 4);
    DwmSetWindowAttribute(hwnd, DWMWA_BORDER_COLOR as u32, std::ptr::from_ref(&color).cast::<c_void>(), 4);
}

/// Le quita el borde, la sombra y las esquinas de Windows: seguirían alrededor de la ventana entera al recogerse.
unsafe fn undress(hwnd: HWND) {
    let set = |what: i32, value: u32| DwmSetWindowAttribute(hwnd, what as u32, std::ptr::from_ref(&value).cast::<c_void>(), 4);
    set(DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE);
    set(DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND as u32);
    set(DWMWA_NCRENDERING_POLICY, DWMNCRP_DISABLED as u32);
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
