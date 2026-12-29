//! Textos que no caben: se deslizan al pasar el ratón, y así se leen enteros.

use eframe::egui::{self, RichText, TextStyle, Vec2};

use super::palette::colors;

/// Una línea que, si no cabe, se corta con «…», se desliza al pasar el ratón y, si se
/// deja quieto, enseña el texto completo en un recuadro.
pub fn slide(ui: &mut egui::Ui, text: impl Into<RichText>) -> egui::Response {
    slide_with(ui, text, egui::Sense::hover())
}

/// Como `slide`, para textos que además se pulsan.
pub fn slide_with(ui: &mut egui::Ui, text: impl Into<RichText>, sense: egui::Sense) -> egui::Response {
    let text = text.into();
    let whole = text.text().to_owned();
    let (resp, cut) = slide_line(ui, text, sense);
    if cut { full_text(resp, &whole) } else { resp }
}

/// Como `slide`, para lo que ya tiene su propio recuadro de ayuda.
pub fn slide_quiet(ui: &mut egui::Ui, text: impl Into<RichText>) {
    slide_line(ui, text.into(), egui::Sense::hover());
}

/// El recuadro con el texto completo.
pub(super) fn full_text(resp: egui::Response, text: &str) -> egui::Response {
    resp.on_hover_ui(|ui| {
        ui.set_max_width(520.0);
        ui.add(egui::Label::new(text).selectable(false).wrap());
    })
}

/// La línea, y si no cabía entera.
fn slide_line(ui: &mut egui::Ui, text: RichText, sense: egui::Sense) -> (egui::Response, bool) {
    let text = egui::WidgetText::from(text);
    let layout = |ui: &egui::Ui, wrap, width| text.clone().into_galley(ui, Some(wrap), width, TextStyle::Body);
    let whole = layout(ui, egui::TextWrapMode::Extend, f32::INFINITY);
    let width = whole.size().x.min(ui.available_width());
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, whole.size().y), sense);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, text.text()));
    let over = whole.size().x - width;
    if over < 0.5 {
        ui.painter().galley(rect.min, whole, colors().text);
    } else if let Some(dx) = slide_by(ui, resp.id, resp.hovered() || resp.is_tooltip_open(), over) {
        ui.painter().with_clip_rect(rect.intersect(ui.clip_rect())).galley(rect.min - Vec2::new(dx, 0.0), whole, colors().text);
    } else {
        let cut = layout(ui, egui::TextWrapMode::Truncate, width);
        ui.painter().galley(rect.min, cut, colors().text);
    }
    (resp, over >= 0.5)
}

/// Cuánto va recorrido un texto que sobresale `over`; `None` si el ratón no está encima.
pub(super) fn slide_by(ui: &egui::Ui, id: egui::Id, hovered: bool, over: f32) -> Option<f32> {
    let id = id.with("slide");
    if !hovered {
        ui.data_mut(|d| d.remove::<f64>(id));
        return None;
    }
    let now = ui.input(|i| i.time);
    let start = ui.data_mut(|d| *d.get_temp_mut_or(id, now));
    let dx = slide_offset((now - start) as f32, over);
    if dx < over {
        ui.ctx().request_repaint();
    }
    Some(dx)
}

/// Espera un momento, avanza a paso de lectura y se queda en el final.
pub(super) fn slide_offset(seconds: f32, over: f32) -> f32 {
    ((seconds - 0.35) * 90.0).clamp(0.0, over)
}
