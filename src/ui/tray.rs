//! PathShift junto al reloj: al cerrar la ventana (si se eligió en Configuración) se esconde ahí y sigue trabajando.
//!
//! Escondida queda minimizada y sin botón en la barra de tareas, no oculta del todo: a una ventana oculta Windows no
//! le pide que se dibuje, y sin eso no se recogería lo que va terminando.

use std::cell::Cell;
use std::ffi::c_void;
use std::time::Instant;

use eframe::egui;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Dwm::{
    DwmFlush, DwmGetWindowAttribute, DwmRegisterThumbnail, DwmSetWindowAttribute, DwmUnregisterThumbnail, DwmUpdateThumbnailProperties, DWMWA_CLOAK, DWMWA_EXTENDED_FRAME_BOUNDS, DWM_THUMBNAIL_PROPERTIES,
    DWM_TNP_OPACITY, DWM_TNP_RECTDESTINATION, DWM_TNP_VISIBLE,
};
use windows_sys::Win32::UI::Shell::{
    DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass, Shell_NotifyIconGetRect, Shell_NotifyIconW, NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIIF_INFO,
    NIIF_RESPECT_QUIET_TIME, NIM_ADD, NIM_DELETE, NIM_MODIFY, NIM_SETVERSION, NOTIFYICONDATAW, NOTIFYICONIDENTIFIER,
    NOTIFYICON_VERSION_4,
};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use super::motion;
use crate::core::effects::Fx;
use crate::core::i18n::t;

/// Lo que manda Windows cuando se toca el icono.
const TOUCHED: u32 = WM_APP + 71;
/// Pulsarlo con el ratón, con el teclado y pulsar su aviso (no están en windows-sys con estos nombres).
const SELECT: u32 = WM_USER;
const KEY_SELECT: u32 = WM_USER + 1;
const NOTE_CLICK: u32 = WM_USER + 5;
const SUBCLASS_ID: usize = 3;
/// Si al volver no llega a dibujarse, la ventana se enseña igual pasado este tiempo, en milisegundos.
const TIMER: usize = 71;
const PATIENCE: u32 = 600;
const ICON_ID: u32 = 1;
const OPEN: usize = 1;
const QUIT: usize = 2;

struct Shared {
    ctx: egui::Context,
    /// Escondida, con el estilo que tenía.
    hidden: Cell<Option<isize>>,
    quit: Cell<bool>,
    /// Está volviendo, aún sin verse: fotogramas que faltan para tener algo que enseñar y de dónde sale.
    arriving: Cell<Option<(u8, RECT)>>,
    /// El Explorador se reinició: hay que volver a poner el icono.
    restarted: u32,
}

pub struct Tray {
    hwnd: isize,
    shared: &'static Shared,
}

/// Cierra PathShift del todo, aunque al cerrar la ventana vaya a la bandeja.
pub fn quit(ctx: &egui::Context) {
    ctx.data_mut(|d| d.insert_temp(quit_id(), true));
    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
}

/// Se pidió cerrarlo del todo. Solo cuenta para este intento.
pub fn quitting(ctx: &egui::Context) -> bool {
    ctx.data_mut(|d| d.remove_temp::<bool>(quit_id())).is_some()
}

fn quit_id() -> egui::Id {
    egui::Id::new("quit")
}

impl Tray {
    /// `None` si Windows no lo permite: al cerrar la ventana, se cierra.
    pub fn new(ctx: &egui::Context, id: isize) -> Option<Self> {
        let hwnd = id as HWND;
        let name: Vec<u16> = "TaskbarCreated\0".encode_utf16().collect();
        // SAFETY: texto terminado en cero que vive toda la llamada.
        let restarted = unsafe { RegisterWindowMessageW(name.as_ptr()) };
        // Vive tanto como la ventana, que dura lo que la app.
        let shared: &'static Shared = Box::leak(Box::new(Shared { ctx: ctx.clone(), hidden: Cell::new(None), quit: Cell::new(false), arriving: Cell::new(None), restarted }));
        // SAFETY: ventana de este hilo; `shared` no se libera nunca.
        unsafe {
            if SetWindowSubclass(hwnd, Some(window_proc), SUBCLASS_ID, std::ptr::from_ref(shared) as usize) == 0 {
                return None;
            }
            // Abierta como administrador, Windows no deja pasar lo que manda el Explorador si no se le dice.
            for msg in [TOUCHED, restarted] {
                ChangeWindowMessageFilterEx(hwnd, msg, MSGFLT_ALLOW, std::ptr::null_mut());
            }
        }
        Some(Self { hwnd: id, shared })
    }

    pub fn is_hidden(&self) -> bool {
        self.shared.hidden.get().is_some()
    }

    /// Se eligió «Salir» en el menú del icono.
    pub fn take_quit(&self) -> bool {
        self.shared.quit.take()
    }

    /// Esconde la ventana junto al reloj. `false` si no se pudo poner el icono: escondida no habría cómo volver.
    pub fn hide(&self) -> bool {
        if self.is_hidden() {
            return true;
        }
        let hwnd = self.hwnd as HWND;
        if !add_icon(hwnd) {
            return false;
        }
        // SAFETY: ventana válida de este hilo. El estilo solo se cambia con ella oculta, como pide Windows.
        unsafe {
            if IsIconic(hwnd) == 0 {
                fly(hwnd, icon_place(hwnd), true, seconds(&self.shared.ctx));
            }
            let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            self.shared.hidden.set(Some(style));
            ShowWindow(hwnd, SW_HIDE);
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, style & !(WS_EX_APPWINDOW as isize) | WS_EX_TOOLWINDOW as isize);
            ShowWindow(hwnd, SW_SHOWMINNOACTIVE);
            cloak(hwnd, false);
        }
        true
    }

    /// En cada fotograma: si está volviendo y ya hay algo dibujado, crece desde el icono.
    pub fn arrive(&self) {
        let Some((left, from)) = self.shared.arriving.get() else { return };
        self.shared.ctx.request_repaint();
        if left > 0 {
            self.shared.arriving.set(Some((left - 1, from)));
            return;
        }
        // SAFETY: ventana válida de este hilo.
        unsafe { fly(self.hwnd as HWND, from, false, seconds(&self.shared.ctx)) };
        reveal(self.hwnd as HWND, self.shared);
    }

    /// La devuelve a su sitio, delante.
    pub fn show(&self) {
        show(self.hwnd as HWND, self.shared);
    }

    /// Un aviso de Windows desde el icono. Solo si está escondida.
    pub fn tell(&self, text: &str) {
        if !self.is_hidden() {
            return;
        }
        let mut data = icon_data(self.hwnd as HWND, NIF_INFO);
        fill(&mut data.szInfoTitle, "PathShift");
        fill(&mut data.szInfo, text);
        data.dwInfoFlags = NIIF_INFO | NIIF_RESPECT_QUIET_TIME;
        // SAFETY: estructura completa que vive toda la llamada.
        unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) };
    }

    /// Al terminar: si no, el icono se quedaría hasta pasar el ratón por encima.
    pub fn remove(&self) {
        remove_icon(self.hwnd as HWND);
    }
}

fn icon_data(hwnd: HWND, flags: u32) -> NOTIFYICONDATAW {
    // SAFETY: solo números, punteros y textos: en ceros es válida.
    let mut data: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
    data.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
    data.hWnd = hwnd;
    data.uID = ICON_ID;
    data.uFlags = flags;
    data
}

/// Copia `text` recortado, terminado en cero y sin partir una letra.
fn fill(to: &mut [u16], text: &str) {
    let mut at = 0;
    for c in text.chars() {
        if at + c.len_utf16() >= to.len() {
            break;
        }
        at += c.encode_utf16(&mut to[at..]).len();
    }
    to[at] = 0;
}

fn add_icon(hwnd: HWND) -> bool {
    let mut data = icon_data(hwnd, NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP);
    data.uCallbackMessage = TOUCHED;
    fill(&mut data.szTip, "PathShift");
    // SAFETY: el icono 1 es el del .exe (`build.rs`); es compartido, así que no hay que soltarlo. Lo demás, como arriba.
    unsafe {
        let exe = GetWindowLongPtrW(hwnd, GWLP_HINSTANCE);
        let (w, h) = (GetSystemMetrics(SM_CXSMICON), GetSystemMetrics(SM_CYSMICON));
        data.hIcon = LoadImageW(exe as _, 1 as _, IMAGE_ICON, w, h, LR_SHARED);
        if data.hIcon.is_null() || Shell_NotifyIconW(NIM_ADD, &data) == 0 {
            return false;
        }
        data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
        Shell_NotifyIconW(NIM_SETVERSION, &data);
    }
    true
}

fn remove_icon(hwnd: HWND) {
    // SAFETY: estructura completa que vive toda la llamada; si no hay icono, no hace nada.
    unsafe { Shell_NotifyIconW(NIM_DELETE, &icon_data(hwnd, 0)) };
}

fn seconds(ctx: &egui::Context) -> f32 {
    motion::time(ctx, Fx::Window, 0.24)
}

/// Una ventana tapada sigue viva y dibujándose, pero no se ve.
unsafe fn cloak(hwnd: HWND, on: bool) {
    let on = i32::from(on);
    DwmSetWindowAttribute(hwnd, DWMWA_CLOAK as u32, std::ptr::from_ref(&on).cast::<c_void>(), 4);
}

/// Ya volvió: se ve la de verdad.
fn reveal(hwnd: HWND, shared: &Shared) {
    if shared.arriving.take().is_some() {
        // SAFETY: ventana válida de este hilo.
        unsafe {
            KillTimer(hwnd, TIMER);
            cloak(hwnd, false);
        }
    }
}

/// Dónde está el icono. Si Windows no lo dice, el final de la barra de tareas.
fn icon_place(hwnd: HWND) -> RECT {
    let mut at = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    // SAFETY: solo números, punteros y un identificador: en ceros es válida. Lo demás vive toda la llamada.
    unsafe {
        let mut icon: NOTIFYICONIDENTIFIER = std::mem::zeroed();
        icon.cbSize = size_of::<NOTIFYICONIDENTIFIER>() as u32;
        icon.hWnd = hwnd;
        icon.uID = ICON_ID;
        if Shell_NotifyIconGetRect(&icon, &mut at) != 0 || at.right <= at.left {
            let name: Vec<u16> = "Shell_TrayWnd\0".encode_utf16().collect();
            GetWindowRect(FindWindowW(name.as_ptr(), std::ptr::null()), &mut at);
            at.left = at.left.max(at.right - 200);
        }
    }
    at
}

/// `a` hacia `b`, la parte `t` del camino.
fn between(a: &RECT, b: &RECT, t: f32) -> RECT {
    let mix = |a: i32, b: i32| (a as f32 + (b - a) as f32 * t).round() as i32;
    RECT { left: mix(a.left, b.left), top: mix(a.top, b.top), right: mix(a.right, b.right), bottom: mix(a.bottom, b.bottom) }
}

/// Lo que mide la ventana al llegar al icono: pequeña, con su forma y en el centro de él.
fn tiny(window: &RECT, icon: &RECT) -> RECT {
    const SMALL: f32 = 0.05;
    let (w, h) = ((window.right - window.left) as f32 * SMALL, (window.bottom - window.top) as f32 * SMALL);
    let (x, y) = ((icon.left + icon.right) as f32 / 2.0, (icon.top + icon.bottom) as f32 / 2.0);
    let px = |v: f32| v.round() as i32;
    RECT { left: px(x - w / 2.0), top: px(y - h / 2.0), right: px(x + w / 2.0), bottom: px(y + h / 2.0) }
}

/// La ventana se encoge hacia el icono (`leaving`) o crece desde él. No se mueve ella, que tendría que volver a
/// repartir lo suyo en cada paso: es una copia en vivo que hace Windows, dentro de otra ventana transparente. Mientras,
/// la de verdad está tapada; al irse se queda así. Dura muy poco: se espera aquí a que acabe.
unsafe fn fly(hwnd: HWND, icon: RECT, leaving: bool, seconds: f32) {
    let mut whole = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    if seconds <= 0.0 || DwmGetWindowAttribute(hwnd, DWMWA_EXTENDED_FRAME_BOUNDS as u32, (&raw mut whole).cast::<c_void>(), size_of::<RECT>() as u32) != 0 {
        return;
    }
    let small = tiny(&whole, &icon);
    let sky = RECT { left: whole.left.min(small.left), top: whole.top.min(small.top), right: whole.right.max(small.right), bottom: whole.bottom.max(small.bottom) };
    let class: Vec<u16> = "Static\0".encode_utf16().collect();
    let style = WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT | WS_EX_LAYERED | WS_EX_NOREDIRECTIONBITMAP;
    let exe = GetWindowLongPtrW(hwnd, GWLP_HINSTANCE) as _;
    let stage = CreateWindowExW(style, class.as_ptr(), std::ptr::null(), WS_POPUP, sky.left, sky.top, sky.right - sky.left, sky.bottom - sky.top, std::ptr::null_mut(), std::ptr::null_mut(), exe, std::ptr::null());
    if stage.is_null() {
        return;
    }
    let mut copy = 0;
    if DwmRegisterThumbnail(stage, hwnd, &mut copy) == 0 {
        // Lo cerca que está de verse entera: 1.0, en su sitio.
        let put = |near: f32| {
            let at = between(&small, &whole, near);
            let mut how: DWM_THUMBNAIL_PROPERTIES = std::mem::zeroed();
            how.dwFlags = DWM_TNP_RECTDESTINATION | DWM_TNP_VISIBLE | DWM_TNP_OPACITY;
            how.rcDestination = RECT { left: at.left - sky.left, top: at.top - sky.top, right: at.right - sky.left, bottom: at.bottom - sky.top };
            how.fVisible = 1;
            // Al llegar al icono se desvanece.
            how.opacity = (255.0 * (near / 0.35).min(1.0)) as u8;
            DwmUpdateThumbnailProperties(copy, &how);
            DwmFlush();
        };
        put(if leaving { 1.0 } else { 0.0 });
        ShowWindow(stage, SW_SHOWNOACTIVATE);
        DwmFlush();
        if leaving {
            cloak(hwnd, true);
        }
        let start = Instant::now();
        loop {
            let t = start.elapsed().as_secs_f32() / seconds;
            if t >= 1.0 {
                break;
            }
            put(if leaving { 1.0 - motion::away(t) } else { motion::curve(t, 0.0) });
        }
        if !leaving {
            put(1.0);
            // Primero la de verdad, y luego se quita la copia: así no parpadea.
            cloak(hwnd, false);
            DwmFlush();
        }
        DwmUnregisterThumbnail(copy);
    }
    DestroyWindow(stage);
}

fn show(hwnd: HWND, shared: &Shared) {
    let Some(style) = shared.hidden.take() else { return };
    let from = icon_place(hwnd);
    let moves = seconds(&shared.ctx) > 0.0;
    // SAFETY: ventana válida de este hilo. Si estaba maximizada, `SW_RESTORE` la devuelve maximizada.
    unsafe {
        ShowWindow(hwnd, SW_HIDE);
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, style);
        if moves {
            // Aún no hay nada dibujado: sale tapada, y `arrive` la enseña.
            shared.arriving.set(Some((3, from)));
            cloak(hwnd, true);
            SetTimer(hwnd, TIMER, PATIENCE, None);
        }
        ShowWindow(hwnd, SW_RESTORE);
        SetForegroundWindow(hwnd);
    }
    remove_icon(hwnd);
    shared.ctx.request_repaint();
}

/// El menú del icono, en ese punto de la pantalla. Devuelve lo elegido (0, nada).
unsafe fn menu(hwnd: HWND, x: i32, y: i32) -> usize {
    let menu = CreatePopupMenu();
    if menu.is_null() {
        return 0;
    }
    for (id, text) in [(OPEN, t("Abrir PathShift", "Open PathShift")), (QUIT, t("Salir", "Quit"))] {
        let text: Vec<u16> = text.encode_utf16().chain([0]).collect();
        AppendMenuW(menu, MF_STRING, id, text.as_ptr());
    }
    SetMenuDefaultItem(menu, OPEN as u32, 0);
    // Sin esto el menú no se cierra al pulsar fuera; y sin el mensaje de después, a la segunda vez falla.
    SetForegroundWindow(hwnd);
    let chosen = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON, x, y, 0, hwnd, std::ptr::null());
    PostMessageW(hwnd, WM_NULL, 0, 0);
    DestroyMenu(menu);
    chosen as usize
}

unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM, _id: usize, data: usize) -> LRESULT {
    let shared = &*(data as *const Shared);
    match msg {
        TOUCHED => {
            match lparam as u32 & 0xFFFF {
                SELECT | KEY_SELECT | NOTE_CLICK => show(hwnd, shared),
                WM_CONTEXTMENU => match menu(hwnd, wparam as i16 as i32, (wparam >> 16) as i16 as i32) {
                    OPEN => show(hwnd, shared),
                    QUIT => {
                        shared.quit.set(true);
                        shared.ctx.request_repaint();
                    }
                    _ => {}
                },
                _ => {}
            }
            return 0;
        }
        _ if msg == shared.restarted && shared.hidden.get().is_some() => {
            if !add_icon(hwnd) {
                show(hwnd, shared);
            }
        }
        WM_TIMER if wparam == TIMER => {
            reveal(hwnd, shared);
            return 0;
        }
        WM_NCDESTROY => {
            RemoveWindowSubclass(hwnd, Some(window_proc), SUBCLASS_ID);
        }
        _ => {}
    }
    DefSubclassProc(hwnd, msg, wparam, lparam)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_ends_on_the_icon_and_keeps_its_shape() {
        let window = RECT { left: 100, top: 50, right: 1100, bottom: 750 };
        let icon = RECT { left: 1700, top: 1040, right: 1724, bottom: 1080 };
        let small = tiny(&window, &icon);
        let all = |r: &RECT| (r.left, r.top, r.right, r.bottom);
        assert_eq!(all(&small), (1687, 1043, 1737, 1078));
        assert_eq!(all(&between(&small, &window, 0.0)), all(&small));
        assert_eq!(all(&between(&small, &window, 1.0)), all(&window));
    }

    #[test]
    fn a_long_text_is_cut_between_letters() {
        let mut to = [9_u16; 6];
        fill(&mut to, "abc😀def");
        assert_eq!(String::from_utf16(&to[..5]).unwrap(), "abc😀");
        assert_eq!(to[5], 0);
        let mut to = [9_u16; 5];
        fill(&mut to, "abc😀");
        assert_eq!(to[..4], [97, 98, 99, 0], "la carita no cabe entera");
    }

    #[test]
    fn quitting_counts_once() {
        let ctx = egui::Context::default();
        assert!(!quitting(&ctx));
        quit(&ctx);
        assert!(quitting(&ctx) && !quitting(&ctx));
    }
}
