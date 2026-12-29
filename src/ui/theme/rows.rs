//! Las filas de las listas: con icono, con casilla y las que se abren.

use eframe::egui::{self, Color32, FontId, RichText, Rounding, Stroke, Vec2};

use super::{CONTROL_H, ICON, ICON_BIG, RADIUS};
use super::palette::{colors, mix};
use super::unfold::{ease, OPENING};

/// Fila con icono a la izquierda, textos en medio y `right` al final.
pub fn row(
    ui: &mut egui::Ui,
    id: impl std::hash::Hash,
    icon: (Color32, &str),
    right: impl FnOnce(&mut egui::Ui),
    texts: impl FnOnce(&mut egui::Ui),
) {
    let left = |ui: &mut egui::Ui| {
        ui.label(RichText::new(icon.1).size(ICON_BIG).color(icon.0));
    };
    row_with(ui, id, left, right, texts);
}

/// Aire a los lados de una fila que se abre: su fondo llega más allá de lo que lleva dentro.
const FOLD_PAD: f32 = 10.0;

/// La casilla de una fila que se puede elegir. `on`: `None` si solo lo está una parte.
pub struct Tick {
    pub on: Option<bool>,
    pub name: String,
}

/// Lo que se pulsó en una fila.
#[derive(Default)]
pub struct Pressed {
    pub row: bool,
    pub tick: bool,
}

/// Fila que se abre al pulsar en cualquier parte de ella (menos en sus botones): cambia de tono
/// bajo el ratón y destella al pulsarla. `open`: `None` si ahora no se puede abrir. Devuelve si
/// se pulsó; lo que sale debajo, con `unfold`.
pub fn fold_row(
    ui: &mut egui::Ui,
    id: impl std::hash::Hash,
    open: Option<bool>,
    name: &str,
    icon: (Color32, &str),
    right: impl FnOnce(&mut egui::Ui),
    texts: impl FnOnce(&mut egui::Ui),
) -> bool {
    ticked_row(ui, id, open, name, None, icon, right, texts).row
}

/// Como `fold_row`, con una casilla delante. `tick`: `None` si en la lista no hay casillas, y
/// `Some(None)` si esta fila no la lleva pero las demás sí (se deja su hueco).
#[allow(clippy::too_many_arguments)]
pub fn ticked_row(
    ui: &mut egui::Ui,
    id: impl std::hash::Hash,
    open: Option<bool>,
    name: &str,
    tick: Option<Option<Tick>>,
    icon: (Color32, &str),
    right: impl FnOnce(&mut egui::Ui),
    texts: impl FnOnce(&mut egui::Ui),
) -> Pressed {
    // Se registra antes que los botones de la fila: así ellos quedan encima.
    let key = ui.id().with(("fold", id));
    let height = ui.data(|d| d.get_temp::<f32>(key)).unwrap_or(CONTROL_H);
    let area = egui::Rect::from_min_size(ui.cursor().min, Vec2::new(ui.available_width(), height)).expand2(Vec2::new(0.0, 7.0));
    let mut pressed = Pressed::default();
    if let Some(open) = open {
        let resp = ui.interact(area, key, egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::CollapsingHeader, ui.is_enabled(), open, name));
        fold_back(ui, area, &resp, open);
        pressed.row = resp.clicked();
    }
    let ticked = &mut pressed.tick;
    let left = |ui: &mut egui::Ui| {
        if let Some(tick) = tick {
            let size = Vec2::splat(ICON_BIG);
            match tick {
                Some(tick) => {
                    let mut on = tick.on == Some(true);
                    let resp = ui
                        .scope(|ui| {
                            ui.spacing_mut().interact_size = size;
                            let marked = tick.on != Some(false);
                            let w = &mut ui.visuals_mut().widgets;
                            for look in [&mut w.inactive, &mut w.hovered, &mut w.active] {
                                look.rounding = Rounding::same(4.0);
                                look.bg_fill = colors().field;
                                look.bg_stroke = Stroke::new(1.5_f32, if marked { colors().accent } else { colors().text_weak });
                                if marked {
                                    look.bg_fill = colors().accent;
                                    look.fg_stroke = Stroke::new(2.0_f32, Color32::WHITE);
                                }
                            }
                            ui.add_sized(size, egui::Checkbox::without_text(&mut on).indeterminate(tick.on.is_none()))
                        })
                        .inner;
                    resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Checkbox, true, on, &tick.name));
                    *ticked = resp.clicked();
                }
                None => _ = ui.allocate_space(size),
            }
            ui.add_space(4.0);
        }
        ui.label(RichText::new(icon.1).size(ICON_BIG).color(icon.0));
    };
    let drawn = egui::Frame::none().inner_margin(egui::Margin::symmetric(FOLD_PAD, 0.0)).show(ui, |ui| {
        // Un texto que se puede seleccionar se quedaría con el clic.
        ui.style_mut().interaction.selectable_labels = false;
        row_with(ui, key, left, |ui| {
            if let Some(open) = open {
                let color = if open || ui.rect_contains_pointer(area) { colors().text } else { colors().text_weak };
                caret(ui, key.with("caret"), open, color);
                ui.add_space(4.0);
            }
            right(ui);
        }, texts);
    });
    ui.data_mut(|d| d.insert_temp(key, drawn.response.rect.height()));
    pressed
}

/// Flecha de lo que se abre: gira al abrirse.
fn caret(ui: &mut egui::Ui, id: egui::Id, open: bool, color: Color32) {
    let turn = std::f32::consts::PI * ease(ui, id, open, OPENING);
    let galley = ui.painter().layout_no_wrap(egui_phosphor::regular::CARET_DOWN.to_owned(), FontId::proportional(ICON), color);
    let (rect, _) = ui.allocate_exact_size(galley.size(), egui::Sense::hover());
    // Se gira desde su esquina: se coloca para que el centro no se mueva.
    let at = rect.center() - egui::emath::Rot2::from_angle(turn) * (galley.size() / 2.0);
    ui.painter().add(egui::epaint::TextShape::new(at, galley, color).with_angle(turn));
}

/// Fondo de `fold_row`.
fn fold_back(ui: &egui::Ui, area: egui::Rect, resp: &egui::Response, open: bool) {
    const FLASH: f32 = 0.3;
    let c = colors();
    let lit = ease(ui, resp.id.with("lit"), open || resp.has_focus() || (ui.is_enabled() && ui.rect_contains_pointer(area)), 0.12);
    let mut flash = ease(ui, resp.id.with("flash"), false, FLASH);
    if resp.clicked() {
        flash = ui.ctx().animate_bool_with_time(resp.id.with("flash"), true, 0.0);
    }
    if lit > 0.0 || flash > 0.0 {
        ui.painter().rect_filled(area, Rounding::same(RADIUS), mix(c.control_hover, c.accent, 0.55 * flash).gamma_multiply(lit.max(flash)));
    }
    if resp.has_focus() {
        ui.painter().rect_stroke(area.shrink(1.0), Rounding::same(RADIUS), Stroke::new(1.0_f32, c.accent));
    }
}

/// Como `row`, con cualquier cosa a la izquierda. `right` se dibuja de derecha a
/// izquierda. Todo centrado en alto aunque los textos ocupen varias líneas.
pub fn row_with(
    ui: &mut egui::Ui,
    id: impl std::hash::Hash,
    left: impl FnOnce(&mut egui::Ui),
    right: impl FnOnce(&mut egui::Ui),
    texts: impl FnOnce(&mut egui::Ui),
) {
    // El alto de los textos no se sabe hasta dibujarlos: se guarda y, si cambia,
    // se repite el fotograma antes de enseñarlo.
    let id = ui.id().with(id);
    let known = ui.data(|d| d.get_temp::<f32>(id)).unwrap_or(CONTROL_H);
    let height = known.max(CONTROL_H);
    let size = Vec2::new(ui.available_width(), height);
    let measured = ui
        .allocate_ui_with_layout(size, egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.set_min_height(height);
            right(ui);
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                left(ui);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    ui.add_space((height - known) / 2.0);
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.scope(texts).response.rect.height()
                })
                .inner
            })
            .inner
        })
        .inner;
    if (measured - known).abs() > 0.5 {
        ui.data_mut(|d| d.insert_temp(id, measured));
        ui.ctx().request_discard("alto de la fila");
    }
}
