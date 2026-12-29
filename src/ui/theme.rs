//! Estilo visual de PathShift. De fábrica sigue a Windows (oscuro neutro o claro);
//! también hay «Abismo» (azul casi negro, detalles en turquesa) y otros azules.
//!
//! Todos los colores y medidas viven aquí: ninguna pantalla inventa los suyos.
//! Para cambiar el aspecto de toda la app basta con tocar las constantes.

mod page;
mod palette;
mod pieces;
mod rows;
mod slide;
mod unfold;
#[cfg(test)]
mod tests;

use eframe::egui::{self, Color32, FontId, Margin, RichText, Rounding, Stroke, TextStyle, Vec2};

#[cfg(test)]
pub use page::hidden;
pub use page::{centered, fade_edges, middle, page_frame, page_scroll, page_to_top, page_turn, room, scroll_in, set_hidden, strip, thin_bar};
pub use palette::{colors, colors_change, level, mix, sample, set_colors};
use palette::paint;
pub use pieces::{big_choice, button, card, card_frame, centered_row, choices, danger, divider, field, form, header, help, inside, list_edge, lit_frame, meter, meter_in, path_field, primary, progress, quiet, status, suggested, switch};
pub use rows::{fold_row, row, row_with, Tick, ticked_row};
pub use slide::{slide, slide_quiet, slide_with};
pub use unfold::{appear, ease, ease_in, OPENING, pinned, unfold, unfold_still};

/// Esquinas de botones, campos y filas.
pub const RADIUS: f32 = 8.0;

/// Esquinas de tarjetas, listas y ventanas: lo que lleva cosas dentro.
pub const CARD_RADIUS: f32 = 12.0;

/// Alto de los botones y cuadros de texto.
pub const CONTROL_H: f32 = 40.0;

/// Alto de las filas de una lista.
pub const ROW_H: f32 = 32.0;

/// Los espacios salen de 4, 8, 16 y 24. Separación entre bloques de una pantalla.
pub const GAP: f32 = 16.0;

/// Separación entre las filas de un formulario (campos con su botón al lado).
pub const FORM_GAP: f32 = 16.0;

/// Margen interior de las tarjetas.
pub const PAD: f32 = 16.0;

/// Tamaños de letra: solo estos.
pub const SIZE_TITLE: f32 = 22.0;

pub const SIZE_BODY: f32 = 16.0;

pub const SIZE_SMALL: f32 = 14.0;

/// Iconos: junto a un texto, a la cabeza de una fila y los que mandan.
pub const ICON: f32 = 18.0;

pub const ICON_BIG: f32 = 24.0;

pub const ICON_HUGE: f32 = 32.0;

/// Escala real de lo que se enseña como «100 %».
const SCALE_BASE: f32 = 0.9;

/// Tamaño de inicio: «Normal · 100 %».
pub const SCALE_DEFAULT: f32 = SCALE_BASE;

/// Límites del ajuste fino y de Ctrl + / Ctrl −: 50 % y 200 %. Más pequeño no se podría
/// leer ni el botón para volver.
pub const SCALE_MIN: f32 = 0.5 * SCALE_BASE;

pub const SCALE_MAX: f32 = 2.0 * SCALE_BASE;

/// Lo que cambian Ctrl + y Ctrl −: 10 %.
pub const SCALE_STEP: f32 = 0.1 * SCALE_BASE;

/// Escala real -> el número que ve el usuario.
pub fn percent(z: f32) -> f32 {
    (z / SCALE_BASE * 100.0).round()
}

/// Lo contrario de `percent`.
pub fn from_percent(p: f32) -> f32 {
    clamp_scale(p / 100.0 * SCALE_BASE)
}

/// Lo mínimo que necesita la ventana para que nada se corte (al 100 %).
pub const MIN_WINDOW: Vec2 = Vec2::new(844.0, 500.0);

/// El mayor tamaño de interfaz con el que la ventana aún cabe en este monitor.
pub fn max_scale(ctx: &egui::Context) -> f32 {
    let points = ctx.input(|i| i.viewport().monitor_size).map(|m| m * ctx.zoom_factor());
    points.map_or(SCALE_MAX, scale_that_fits)
}

/// `monitor`: su tamaño, ya descontada la escala de Windows.
fn scale_that_fits(monitor: Vec2) -> f32 {
    const TASKBAR: f32 = 48.0;
    let fits = (monitor.x / MIN_WINDOW.x).min((monitor.y - TASKBAR) / MIN_WINDOW.y);
    ((fits / SCALE_BASE * 20.0).floor() / 20.0 * SCALE_BASE).clamp(SCALE_DEFAULT, SCALE_MAX)
}

/// Redondea a pasos de 5 % (de los que ve el usuario) y lo deja dentro de los límites.
pub fn clamp_scale(z: f32) -> f32 {
    ((z / SCALE_BASE * 20.0).round() / 20.0 * SCALE_BASE).clamp(SCALE_MIN, SCALE_MAX)
}

/// Aplica el estilo a toda la app (al abrir).
pub fn apply(ctx: &egui::Context) {
    ctx.set_fonts(fonts());
    paint(ctx);
    // Ctrl + / Ctrl − / Ctrl 0 los maneja la app (Ctrl 0 vuelve a Normal).
    ctx.options_mut(|o| o.zoom_with_keyboard = false);
}

/// Noto Sans va dentro del programa (OFL, en `assets/fonts`): se ve igual en todas las PC. Lo que no tenga
/// (japonés, chino…) lo ponen la letra de egui y Segoe UI, leída de Windows, que no se puede repartir.
///
/// Iconos (Phosphor): en los textos van como `\u{E…}`; la lista con sus nombres
/// está en `egui_phosphor::regular`.
fn fonts() -> egui::FontDefinitions {
    use egui::{FontData, FontFamily, FontTweak};
    // Es algo más ancha que Segoe UI, para la que se midió la interfaz.
    const NOTO_SCALE: f32 = 0.96;
    let noto = |bytes| FontData::from_static(bytes).tweak(FontTweak { scale: NOTO_SCALE, ..Default::default() });
    let mut fonts = egui::FontDefinitions::default();
    egui_phosphor::add_to_fonts(&mut fonts, egui_phosphor::Variant::Regular);
    fonts.font_data.insert("noto".into(), noto(include_bytes!("../../assets/fonts/NotoSans-Regular.ttf")));
    fonts.font_data.insert("noto-strong".into(), noto(include_bytes!("../../assets/fonts/NotoSans-Bold.ttf")));
    let segoe = std::env::var_os("SystemRoot").and_then(|r| std::fs::read(std::path::Path::new(&r).join(r"Fonts\segoeui.ttf")).ok());
    let mut strong = fonts.families[&FontFamily::Proportional].clone();
    let normal = fonts.families.entry(FontFamily::Proportional).or_default();
    normal.insert(0, "noto".into());
    strong.insert(0, "noto-strong".into());
    if let Some(data) = segoe {
        fonts.font_data.insert("segoe".into(), FontData::from_owned(data));
        normal.push("segoe".into());
        strong.push("segoe".into());
    }
    fonts.families.insert(FontFamily::Name(STRONG.into()), strong);
    fonts
}

/// Nombre de la letra negrita, para los títulos.
const STRONG: &str = "strong";

/// Texto de título (negrita).
pub fn title(text: impl Into<String>) -> RichText {
    RichText::new(text).font(strong_font(SIZE_TITLE)).color(colors().text)
}

/// La letra negrita, para lo que se pinta a mano.
pub fn strong_font(size: f32) -> FontId {
    FontId::new(size, egui::FontFamily::Name(STRONG.into()))
}

fn style(s: &mut egui::Style) {

    use egui::FontFamily::{Monospace, Proportional};
    s.text_styles = [
        (TextStyle::Heading, FontId::new(SIZE_TITLE, Proportional)),
        (TextStyle::Body, FontId::new(SIZE_BODY, Proportional)),
        (TextStyle::Button, FontId::new(SIZE_BODY, Proportional)),
        (TextStyle::Small, FontId::new(SIZE_SMALL, Proportional)),
        (TextStyle::Monospace, FontId::new(SIZE_SMALL, Monospace)),
    ]
    .into();

    let sp = &mut s.spacing;
    sp.item_spacing = Vec2::splat(8.0);
    sp.button_padding = Vec2::new(16.0, 8.0);
    sp.interact_size = Vec2::new(CONTROL_H, CONTROL_H);
    sp.window_margin = Margin::same(PAD);
    sp.menu_margin = Margin::same(8.0);
    sp.icon_width = 19.0;
    sp.icon_width_inner = 11.0;

    let v = &mut s.visuals;
    let r = Rounding::same(RADIUS);
    v.dark_mode = colors().dark;
    v.override_text_color = None;
    v.panel_fill = colors().bg;
    v.window_fill = colors().surface;
    v.window_stroke = Stroke::new(1.0_f32, colors().border);
    v.window_rounding = Rounding::same(CARD_RADIUS);
    v.menu_rounding = r;
    v.faint_bg_color = colors().surface;
    v.extreme_bg_color = colors().field;
    v.code_bg_color = colors().field;
    v.hyperlink_color = colors().teal;
    v.warn_fg_color = colors().warn;
    v.error_fg_color = colors().error;
    // Texto marcado y parte llena de los deslizadores; en claro, un azul que deje leer.
    v.selection.bg_fill = if colors().dark { colors().accent } else { Color32::from_rgb(150, 190, 255) };
    v.selection.stroke = Stroke::new(1.0_f32, colors().accent_hover);
    v.slider_trailing_fill = true;
    v.collapsing_header_frame = true;

    let w = &mut v.widgets;
    w.noninteractive.bg_fill = colors().surface;
    w.noninteractive.weak_bg_fill = colors().surface;
    w.noninteractive.bg_stroke = Stroke::new(1.0_f32, colors().border);
    w.noninteractive.fg_stroke = Stroke::new(1.0_f32, colors().text);
    w.noninteractive.rounding = r;

    for (wv, fill, stroke) in [
        (&mut w.inactive, colors().control, colors().border),
        (&mut w.hovered, colors().control_hover, colors().text_weak),
        (&mut w.active, colors().control_hover, colors().teal),
        (&mut w.open, colors().control_hover, colors().border),
    ] {
        wv.bg_fill = fill;
        wv.weak_bg_fill = fill;
        wv.bg_stroke = Stroke::new(1.0_f32, stroke);
        wv.fg_stroke = Stroke::new(1.5_f32, colors().text);
        wv.rounding = r;
        wv.expansion = 0.0;
    }
    // Las casillas y los deslizadores usan `bg_fill` para su interior.
    w.inactive.bg_fill = if colors().dark { colors().field } else { colors().border };
}
