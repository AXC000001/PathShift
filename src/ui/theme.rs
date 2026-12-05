//! Estilo visual de PathShift: «Azul del icono» (azul pizarra muy oscuro, azul de
//! acento y detalles en turquesa, los colores del icono).
//!
//! Todos los colores y medidas viven aquí: ninguna pantalla inventa los suyos.
//! Para cambiar el aspecto de toda la app basta con tocar las constantes.

use eframe::egui::{self, Color32, FontId, Margin, RichText, Rounding, Stroke, TextStyle, Vec2};

// ---------------------------------------------------------------- colores

/// Fondo de la ventana (lo más oscuro).
pub const BG: Color32 = Color32::from_rgb(15, 20, 28);
/// Tarjetas, barras y ventanas: un escalón más claro que el fondo.
pub const SURFACE: Color32 = Color32::from_rgb(22, 29, 40);
/// Botones en reposo.
pub const CONTROL: Color32 = Color32::from_rgb(31, 40, 54);
/// Botones con el ratón encima.
pub const CONTROL_HOVER: Color32 = Color32::from_rgb(41, 53, 71);
/// Bordes finos.
pub const BORDER: Color32 = Color32::from_rgb(42, 52, 69);
/// Cuadros de texto (más oscuros que el fondo, para que se vea dónde se escribe).
pub const FIELD: Color32 = Color32::from_rgb(11, 15, 21);
/// Fondo de lo seleccionado (opción elegida en un selector).
pub const SELECTED: Color32 = Color32::from_rgb(30, 58, 107);

/// Texto normal.
pub const TEXT: Color32 = Color32::from_rgb(227, 232, 239);
/// Texto secundario (ayudas, datos de menos importancia).
pub const TEXT_WEAK: Color32 = Color32::from_rgb(139, 151, 168);

/// Azul del icono: el botón principal de cada pantalla.
pub const ACCENT: Color32 = Color32::from_rgb(37, 99, 235);
pub const ACCENT_HOVER: Color32 = Color32::from_rgb(59, 118, 246);
/// Turquesa del icono: pestaña activa, barras de progreso, enlaces.
pub const TEAL: Color32 = Color32::from_rgb(20, 184, 166);

/// Estados: bien, cuidado y error.
pub const OK: Color32 = Color32::from_rgb(95, 208, 138);
pub const WARN: Color32 = Color32::from_rgb(232, 180, 74);
pub const ERROR: Color32 = Color32::from_rgb(240, 104, 96);

// ---------------------------------------------------------------- medidas

/// Esquinas de botones, campos y tarjetas.
pub const RADIUS: f32 = 6.0;
/// Alto de los botones y cuadros de texto.
pub const CONTROL_H: f32 = 32.0;
/// Separación entre bloques de una pantalla.
pub const GAP: f32 = 12.0;

/// Tamaños de letra: solo estos.
pub const SIZE_TITLE: f32 = 24.0;
pub const SIZE_BIG: f32 = 18.0;
pub const SIZE_BODY: f32 = 16.0;
pub const SIZE_SMALL: f32 = 14.0;

// ---------------------------------------------------------------- tamaño de la interfaz

/// Tamaños rápidos (como en Configuración): Chico, Normal (el de inicio) y Grande.
pub const SCALE_SMALL: f32 = 0.8;
pub const SCALE_DEFAULT: f32 = 0.9;
pub const SCALE_LARGE: f32 = 1.0;
/// Límites del ajuste fino y de Ctrl + / Ctrl −.
pub const SCALE_MIN: f32 = 0.7;
pub const SCALE_MAX: f32 = 1.6;

/// Redondea a pasos de 5 % y lo deja dentro de los límites.
pub fn clamp_scale(z: f32) -> f32 {
    ((z * 20.0).round() / 20.0).clamp(SCALE_MIN, SCALE_MAX)
}

/// Aplica el estilo a toda la app (siempre oscuro, aunque Windows esté en claro).
pub fn apply(ctx: &egui::Context) {
    ctx.set_theme(egui::Theme::Dark);
    ctx.style_mut_of(egui::Theme::Dark, style);
    // Ctrl + / Ctrl − / Ctrl 0 los maneja la app (Ctrl 0 vuelve a 90 %, no a 100 %).
    ctx.options_mut(|o| o.zoom_with_keyboard = false);
}

fn style(s: &mut egui::Style) {
    use egui::FontFamily::{Monospace, Proportional};
    s.text_styles = [
        (TextStyle::Heading, FontId::new(SIZE_TITLE, Proportional)),
        (TextStyle::Body, FontId::new(SIZE_BODY, Proportional)),
        (TextStyle::Button, FontId::new(SIZE_BODY, Proportional)),
        (TextStyle::Small, FontId::new(SIZE_SMALL, Proportional)),
        (TextStyle::Monospace, FontId::new(SIZE_SMALL + 1.0, Monospace)),
    ]
    .into();

    let sp = &mut s.spacing;
    sp.item_spacing = Vec2::new(10.0, 8.0);
    sp.button_padding = Vec2::new(12.0, 5.0);
    sp.interact_size = Vec2::new(CONTROL_H, CONTROL_H);
    sp.window_margin = Margin::same(18.0);
    sp.menu_margin = Margin::same(10.0);
    sp.icon_width = 19.0;
    sp.icon_width_inner = 11.0;

    let v = &mut s.visuals;
    let r = Rounding::same(RADIUS);
    v.dark_mode = true;
    v.override_text_color = None;
    v.panel_fill = BG;
    v.window_fill = SURFACE;
    v.window_stroke = Stroke::new(1.0_f32, BORDER);
    v.window_rounding = Rounding::same(10.0);
    v.menu_rounding = r;
    v.faint_bg_color = SURFACE;
    v.extreme_bg_color = FIELD;
    v.code_bg_color = FIELD;
    v.hyperlink_color = TEAL;
    v.warn_fg_color = WARN;
    v.error_fg_color = ERROR;
    v.selection.bg_fill = ACCENT;
    v.selection.stroke = Stroke::new(1.0_f32, TEXT);
    v.slider_trailing_fill = true;
    v.collapsing_header_frame = true;

    let w = &mut v.widgets;
    w.noninteractive.bg_fill = SURFACE;
    w.noninteractive.weak_bg_fill = SURFACE;
    w.noninteractive.bg_stroke = Stroke::new(1.0_f32, BORDER);
    w.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT);
    w.noninteractive.rounding = r;

    for (wv, fill, stroke) in [
        (&mut w.inactive, CONTROL, BORDER),
        (&mut w.hovered, CONTROL_HOVER, TEXT_WEAK),
        (&mut w.active, CONTROL_HOVER, TEAL),
        (&mut w.open, CONTROL_HOVER, BORDER),
    ] {
        wv.bg_fill = fill;
        wv.weak_bg_fill = fill;
        wv.bg_stroke = Stroke::new(1.0_f32, stroke);
        wv.fg_stroke = Stroke::new(1.5_f32, TEXT);
        wv.rounding = r;
        wv.expansion = 0.0;
    }
    // Las casillas y los deslizadores usan `bg_fill` para su interior.
    w.inactive.bg_fill = FIELD;
}

// ---------------------------------------------------------------- piezas

/// El botón importante de la pantalla (solo uno a la vista).
pub fn primary(text: &str) -> egui::Button<'static> {
    egui::Button::new(RichText::new(text).size(SIZE_BIG).color(Color32::WHITE).strong())
        .fill(ACCENT)
        .stroke(Stroke::new(1.0_f32, ACCENT_HOVER))
        .min_size(Vec2::new(0.0, CONTROL_H + 4.0))
}

/// Un botón secundario a la altura del principal (para ponerlos juntos).
pub fn secondary(text: &str) -> egui::Button<'static> {
    egui::Button::new(RichText::new(text).size(SIZE_BIG)).min_size(Vec2::new(0.0, CONTROL_H + 4.0))
}

/// Un botón que borra algo o es peligroso.
pub fn danger(text: impl Into<String>) -> egui::Button<'static> {
    egui::Button::new(RichText::new(text.into()).color(ERROR))
}

/// Pestaña de arriba: texto grande; la activa va subrayada en turquesa.
pub fn tab(ui: &mut egui::Ui, selected: bool, text: &str) -> egui::Response {
    let color = if selected { TEXT } else { TEXT_WEAK };
    let resp = ui.add(
        egui::Button::new(RichText::new(text).size(SIZE_BIG).color(color))
            .frame(false)
            .min_size(Vec2::new(0.0, CONTROL_H + 6.0)),
    );
    let r = resp.rect;
    if selected {
        ui.painter().hline(r.x_range(), r.bottom(), Stroke::new(2.5_f32, TEAL));
    } else if resp.hovered() {
        ui.painter().hline(r.x_range(), r.bottom(), Stroke::new(1.5_f32, BORDER));
    }
    resp
}

/// Selector de opciones pegadas (como «Mover y enlazar | Solo enlazar»).
/// `enabled` decide cuáles se pueden elegir; devuelve la respuesta de cada una.
pub fn segmented<T: PartialEq + Copy>(
    ui: &mut egui::Ui,
    value: &mut T,
    options: &[(T, &str)],
    enabled: impl Fn(T) -> bool,
) -> Vec<egui::Response> {
    let mut out = Vec::new();
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        for (v, label) in options {
            let on = *value == *v;
            let text = RichText::new(*label).color(if on { TEXT } else { TEXT_WEAK });
            let button = egui::Button::new(text)
                .fill(if on { SELECTED } else { CONTROL })
                .stroke(Stroke::new(1.0_f32, if on { ACCENT } else { BORDER }))
                .min_size(Vec2::new(0.0, CONTROL_H));
            let resp = ui.add_enabled(enabled(*v), button);
            if resp.clicked() {
                *value = *v;
            }
            out.push(resp);
        }
    });
    out
}

/// Tarjeta: recuadro con título opcional para agrupar.
pub fn card<R>(ui: &mut egui::Ui, title: Option<&str>, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    card_frame(BORDER)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            if let Some(title) = title {
                ui.label(RichText::new(title).size(SIZE_BIG).strong().color(TEXT));
                ui.add_space(2.0);
            }
            add(ui)
        })
        .inner
}

/// Marco de tarjeta con un borde de color (p. ej. rojo para lo peligroso).
pub fn card_frame(border: Color32) -> egui::Frame {
    egui::Frame::none()
        .fill(SURFACE)
        .stroke(Stroke::new(1.0_f32, border))
        .rounding(Rounding::same(RADIUS + 2.0))
        .inner_margin(Margin::same(14.0))
}

/// Título de pantalla con una línea de ayuda debajo.
pub fn header(ui: &mut egui::Ui, title: &str, help_text: &str) {
    ui.label(RichText::new(title).size(SIZE_TITLE).strong().color(TEXT));
    help(ui, help_text);
    ui.add_space(GAP - 4.0);
}

/// Texto de ayuda (pequeño y gris).
pub fn help(ui: &mut egui::Ui, text: &str) {
    ui.add(egui::Label::new(RichText::new(text).size(SIZE_SMALL).color(TEXT_WEAK)).wrap());
}

/// Mensaje de estado (verde, ámbar o rojo) que se parte en varias líneas.
pub fn status(ui: &mut egui::Ui, color: Color32, text: &str) {
    ui.add(egui::Label::new(RichText::new(text).color(color)).wrap());
}

/// Marco de la barra de pestañas y de los avisos de arriba.
pub fn bar_frame() -> egui::Frame {
    egui::Frame::none()
        .fill(SURFACE)
        .stroke(Stroke::new(1.0_f32, BORDER))
        .inner_margin(Margin::symmetric(16.0, 6.0))
}

/// Marco del contenido de cada pestaña.
pub fn page_frame() -> egui::Frame {
    egui::Frame::none().fill(BG).inner_margin(Margin::symmetric(22.0, 16.0))
}

/// Barra de progreso con los colores de la app.
pub fn progress(fraction: f32, text: String) -> egui::ProgressBar {
    egui::ProgressBar::new(fraction)
        .fill(TEAL.gamma_multiply(0.75))
        .rounding(Rounding::same(RADIUS))
        .text(RichText::new(text).color(TEXT))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scale_steps_and_limits() {
        assert_eq!(clamp_scale(0.9), 0.9);
        assert_eq!(clamp_scale(0.93), 0.95);
        assert_eq!(clamp_scale(0.1), SCALE_MIN);
        assert_eq!(clamp_scale(5.0), SCALE_MAX);
    }
}
