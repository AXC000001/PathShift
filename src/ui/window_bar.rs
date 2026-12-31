//! Barra de arriba propia: logo y nombre, el menú si está arriba, y los botones de la ventana.
//!
//! La ventana sigue siendo normal para el sistema: `sys::window_bar` solo le quita la suya y le dice qué hay en cada punto.

use eframe::egui::{self, Color32, Rect, Vec2};
use egui_phosphor::regular as icon;

use super::sys::window_bar::Frame;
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
pub struct WindowBar {
    frame: Frame,
    logo: Option<egui::TextureHandle>,
}

impl WindowBar {
    /// Cambia la barra de Windows por la nuestra. `None` si no se pudo: queda la suya.
    pub fn new(ctx: &egui::Context, id: isize) -> Option<Self> {
        let frame = Frame::new(ctx, id)?;
        let logo = eframe::icon_data::from_png_bytes(include_bytes!("../../assets/icon.png")).ok().map(|i| {
            let image = egui::ColorImage::from_rgba_unmultiplied([i.width as usize, i.height as usize], &i.rgba);
            let smooth = egui::TextureOptions { mipmap_mode: Some(egui::TextureFilter::Linear), ..egui::TextureOptions::LINEAR };
            ctx.load_texture("logo", image, smooth)
        });
        Some(Self { frame, logo })
    }

    /// Se pulsó Ctrl + V desde la última vez.
    pub fn take_paste(&self) -> bool {
        self.frame.take_paste()
    }

    /// Que la ventana no se haga más pequeña que lo que cabe; si ya lo es, crece.
    pub fn keep_min_size(&self, ctx: &egui::Context) {
        // Al abrir, la escala de la app aún no está aplicada.
        if ctx.cumulative_pass_nr() < 5 {
            return;
        }
        let min = theme::MIN_WINDOW * ctx.pixels_per_point();
        self.frame.keep_min_size((min.x.round() as i32, min.y.round() as i32));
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
        if button(ui, slot(bar, 1.0), glyph, name, None, text, self.frame.on_maximize()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
        }
        if button(ui, slot(bar, 2.0), icon::MINUS, t("Minimizar", "Minimize"), None, text, false) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
        }
        self.frame.set_zones(bar.with_max_x(slot(bar, 2.0).left()), slot(bar, 1.0), ctx.pixels_per_point());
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
            bar.frame.set_holes(holes.map(|r| r.intersect(all)), ctx.pixels_per_point());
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
