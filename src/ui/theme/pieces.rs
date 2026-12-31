//! Piezas sueltas: botones, campos, tarjetas, interruptores y barras.

use eframe::egui::{self, Color32, FontId, Margin, RichText, Rounding, Stroke, Vec2};

use crate::core::preflight::{clean_path, spelled_out};
use crate::ui::motion;
use super::{CARD_RADIUS, CONTROL_H, FORM_GAP, GAP, ICON_BIG, PAD, RADIUS, SIZE_BODY, SIZE_SMALL, strong_font, title};
use super::palette::{colors, mix};
use super::slide::{full_text, slide_by};
use super::unfold::{ease, OPENING};

/// Borde de lo que flota: se tiene que distinguir de cualquier fondo.
pub fn list_edge() -> Color32 {
    mix(colors().border, colors().text_weak, 0.4)
}

/// Un botón normal. Todos salen de aquí: llevan los efectos.
pub fn button(text: impl Into<egui::WidgetText>) -> motion::Button {
    motion::Button::new(text)
}

/// El botón importante de la pantalla (solo uno a la vista).
pub fn primary(text: &str) -> motion::Button {
    button(RichText::new(text).color(Color32::WHITE))
        .fill(colors().accent)
        .stroke(Stroke::new(1.0_f32, colors().accent))
        .min_size(Vec2::new(0.0, CONTROL_H))
}

/// Un texto que se puede pulsar, sin forma de botón («Ver detalles», «Cambiar»).
pub fn quiet(text: impl Into<String>) -> motion::Button {
    button(RichText::new(text).size(SIZE_SMALL).color(colors().text_weak)).flat()
}

/// Un botón que propone el siguiente paso de una fila (p. ej. «Reparar»).
pub fn suggested(text: impl Into<String>) -> motion::Button {
    button(text.into()).fill(colors().selected).stroke(Stroke::new(1.0_f32, colors().accent))
}

/// Un campo de texto, con su borde. Todos salen de aquí.
pub fn field(ui: &mut egui::Ui, size: Vec2, edit: egui::TextEdit) -> egui::Response {
    let usual = std::mem::replace(&mut ui.visuals_mut().widgets.inactive.bg_stroke.color, colors().field_edge);
    let resp = ui.add_sized(size, edit);
    ui.visuals_mut().widgets.inactive.bg_stroke.color = usual;
    resp
}

/// El cursor, al final: el texto se acaba de cambiar por otro.
fn end_of_text(ui: &egui::Ui, id: egui::Id, text: &str) {
    if let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), id) {
        let end = egui::text::CCursor::new(text.chars().count());
        state.cursor.set_char_range(Some(egui::text::CCursorRange::one(end)));
        state.store(ui.ctx(), id);
    }
}

/// Campo para una ruta. Si no cabe, se desliza y se enseña entera al pasar el ratón
/// (salvo al escribir). Un `~/` se convierte en la carpeta que es según se escribe.
pub fn path_field(ui: &mut egui::Ui, value: &mut String, hint: &str, width: f32) {
    const SIDE: f32 = 12.0;
    let edit = egui::TextEdit::singleline(value)
        .hint_text(hint)
        .vertical_align(egui::Align::Center)
        .margin(Vec2::new(SIDE, 4.0));
    let resp = field(ui, Vec2::new(width, CONTROL_H), edit);
    if let Some(clear) = resp.changed().then(|| spelled_out(clean_path(value))).flatten() {
        *value = clear;
        end_of_text(ui, resp.id, value);
    }
    let font = FontId::new(SIZE_BODY, egui::FontFamily::Proportional);
    let inside = resp.rect.shrink2(Vec2::new(SIDE, 2.0));
    let hovered = (resp.hovered() || resp.is_tooltip_open()) && !resp.has_focus();
    let text = ui.painter().layout_no_wrap(if hovered { value.clone() } else { String::new() }, font, colors().text);
    let over = text.size().x - inside.width();
    if let Some(dx) = slide_by(ui, resp.id, hovered && over > 0.0, over) {
        let painter = ui.painter().with_clip_rect(inside.intersect(ui.clip_rect()));
        painter.rect_filled(inside, 0.0, colors().field);
        painter.galley(egui::pos2(inside.left() - dx, inside.center().y - text.size().y / 2.0), text, colors().text);
        full_text(resp, value);
    }
}

/// Opción de `choices`: valor, icono, nombre y explicación.
pub type Choice<'a, T> = (T, &'a str, &'a str, &'a str);

/// Tarjetas para elegir una opción, con su explicación. Si no caben en fila, en columna.
pub fn choices<T: PartialEq + Copy>(
    ui: &mut egui::Ui,
    value: &mut T,
    options: &[Choice<T>],
    enabled: impl Fn(T) -> bool,
) -> Vec<egui::Response> {
    const GAP_X: f32 = 8.0;
    const TEXT_X: f32 = 44.0;
    let n = options.len().max(1) as f32;
    let row_w = (ui.available_width() - GAP_X * (n - 1.0)) / n;
    let in_row = row_w >= 150.0;
    let width = if in_row { row_w } else { ui.available_width() };
    let body = |size| FontId::new(size, egui::FontFamily::Proportional);
    // Todas del mismo alto: el de la explicación más larga.
    let details: Vec<_> = options
        .iter()
        .map(|o| ui.painter().layout(o.3.to_owned(), body(SIZE_SMALL), Color32::PLACEHOLDER, width - TEXT_X - 10.0))
        .collect();
    let height = details.iter().map(|g| g.size().y).fold(0.0, f32::max) + 45.0;
    let mut out = Vec::new();
    let draw = |ui: &mut egui::Ui| {
        ui.spacing_mut().item_spacing = Vec2::splat(GAP_X);
        let group = ui.id().with(("choices", options.first().map(|o| o.2)));
        let fade = |c: Color32, usable: bool| if usable { c } else { c.gamma_multiply(0.5) };
        let mut chosen = None;
        for (n, (v, _, name, _)) in options.iter().enumerate() {
            let (on, usable) = (*value == *v, enabled(*v));
            let sense = if usable { egui::Sense::click() } else { egui::Sense::hover() };
            let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, height), sense);
            resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::RadioButton, usable, on, *name));
            let lit = motion::lit(ui.ctx(), resp.id, usable && !on && resp.hovered());
            let edge = mix(colors().border, colors().text_weak, lit);
            let edge = if resp.has_focus() { colors().teal } else { edge };
            let from = motion::mark(ui);
            ui.painter().rect(rect, Rounding::same(RADIUS), fade(mix(colors().control, colors().control_hover, lit), usable), Stroke::new(1.0_f32, fade(edge, usable)));
            motion::sink(ui, &resp, from, rect);
            if on {
                chosen = Some((n, rect, usable, if resp.has_focus() { colors().teal } else { colors().accent }));
            }
            out.push(resp);
        }
        // La marca de la elegida se desliza de una a otra, por detrás de los textos.
        if let Some((n, rect, usable, edge)) = chosen {
            let mark = motion::glide(ui.ctx(), group, n, rect);
            ui.painter().rect(mark, Rounding::same(RADIUS), fade(colors().selected, usable), Stroke::new(1.0_f32, fade(edge, usable)));
        }
        for (((v, icon, name, _), detail), resp) in options.iter().zip(details).zip(&out) {
            let (on, usable, rect) = (*value == *v, enabled(*v), resp.rect);
            let fade = |c: Color32| fade(c, usable);
            let from = motion::mark(ui);
            let p = ui.painter();
            let at = rect.min + Vec2::new(TEXT_X, 11.0);
            p.text(rect.min + Vec2::new(12.0, 10.0), egui::Align2::LEFT_TOP, icon, body(ICON_BIG), fade(colors().teal));
            p.text(at, egui::Align2::LEFT_TOP, name, body(SIZE_BODY), fade(colors().text));
            let weak = if on { colors().text } else { colors().text_weak };
            p.galley(at + Vec2::new(0.0, 23.0), detail, fade(weak));
            motion::touch(ui, resp, from, rect, RADIUS);
        }
        if let Some((o, _)) = options.iter().zip(&out).find(|(_, r)| r.clicked()) {
            *value = o.0;
        }
    };
    if in_row {
        ui.horizontal(draw);
    } else {
        ui.vertical(draw);
    }
    out
}

/// Tarjeta centrada para elegir entre dos cosas: icono, nombre y explicación.
/// `color`: el de la elegida (borde e icono).
pub fn big_choice(ui: &mut egui::Ui, on: bool, color: Color32, texts: (&str, &str, &str), width: f32) -> egui::Response {
    let (icon, name, detail) = texts;
    let c = colors();
    let font = |size| FontId::new(size, egui::FontFamily::Proportional);
    let weak = if on { c.text } else { c.text_weak };
    let detail = ui.painter().layout(detail.to_owned(), font(SIZE_SMALL), weak, width - 2.0 * PAD);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 84.0 + detail.size().y), egui::Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::RadioButton, true, on, name));
    let lit = motion::lit(ui.ctx(), resp.id, resp.hovered());
    let picked = ease(ui, resp.id.with("on"), on, OPENING);
    let fill = mix(mix(c.control, c.control_hover, lit), mix(c.surface, color, 0.2), picked);
    let edge = mix(mix(c.border, c.text_weak, lit), color, picked);
    let edge = if resp.has_focus() { c.teal } else { edge };
    let from = motion::mark(ui);
    let p = ui.painter();
    p.rect(rect, Rounding::same(RADIUS), fill, Stroke::new(1.0_f32, edge));
    let at = |dy: f32| rect.center_top() + Vec2::new(0.0, dy);
    p.text(at(27.0), egui::Align2::CENTER_CENTER, icon, font(ICON_BIG), if on { c.text } else { c.text_weak });
    p.text(at(56.0), egui::Align2::CENTER_CENTER, name, strong_font(SIZE_BODY), c.text);
    p.galley(at(70.0) - Vec2::new(detail.size().x / 2.0, 0.0), detail, weak);
    motion::touch(ui, &resp, from, rect, RADIUS);
    resp
}

/// Interruptor. Solo dibuja `on`: quien lo usa decide qué pasa al pulsarlo. `color`: encendido (ámbar,
/// solo para lo peligroso).
pub fn switch(ui: &mut egui::Ui, on: bool, color: Color32, name: &str) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(42.0, 24.0), egui::Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Checkbox, true, on, name));
    let c = colors();
    let t = ease(ui, resp.id, on, 0.1);
    let slid = motion::spring(ui.ctx(), resp.id.with("knob"), f32::from(u8::from(on)), 0.2);
    let edge = if resp.has_focus() { c.teal } else if resp.hovered() { c.text_weak } else { c.border };
    let p = ui.painter();
    p.rect(rect, Rounding::same(12.0), mix(c.field, color, t), Stroke::new(1.0_f32, edge));
    let x = rect.left() + 12.0 + (rect.width() - 24.0) * slid;
    p.circle_filled(egui::pos2(x, rect.center().y), 7.5, mix(c.text_weak, c.surface, t));
    resp
}

/// Dibuja dentro de un hueco ya reservado, sin mover lo que viene después.
pub fn inside<R>(ui: &mut egui::Ui, rect: egui::Rect, layout: egui::Layout, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    add(&mut ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(layout)))
}

/// Una fila centrada a lo ancho (p. ej. dos botones).
pub fn centered_row(ui: &mut egui::Ui, id: impl std::hash::Hash, add: impl FnOnce(&mut egui::Ui)) {
    // El ancho no se sabe hasta dibujarla: se guarda y se repite el fotograma.
    let id = ui.id().with(id);
    let known = ui.data(|d| d.get_temp::<f32>(id)).unwrap_or(0.0);
    let space = ((ui.available_width() - known) / 2.0).max(0.0);
    let measured = ui
        .horizontal(|ui| {
            ui.add_space(space);
            ui.scope(|ui| ui.horizontal(add).response.rect.width()).inner
        })
        .inner;
    if (measured - known).abs() > 0.5 {
        ui.data_mut(|d| d.insert_temp(id, measured));
        ui.ctx().request_discard("ancho de la fila");
    }
}

/// Un botón que borra algo o es peligroso.
pub fn danger(text: impl Into<String>) -> motion::Button {
    button(RichText::new(text.into()).color(colors().error))
}

/// Barrita de espacio de un disco: tramos seguidos (parte de 0.0 a 1.0 y color).
pub fn meter(ui: &mut egui::Ui, parts: &[(f32, Color32)]) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 6.0), egui::Sense::hover());
    meter_in(ui, rect, parts);
}

/// `meter` en un hueco ya reservado.
pub fn meter_in(ui: &egui::Ui, rect: egui::Rect, parts: &[(f32, Color32)]) {
    let r = Rounding::same(rect.height() / 2.0);
    ui.painter().rect_filled(rect, r, colors().border);
    let mut x = rect.left();
    for (part, color) in parts {
        let end = (x + rect.width() * part.max(0.0)).min(rect.right());
        let piece = egui::Rect::from_x_y_ranges(x..=end, rect.y_range());
        ui.painter().rect_filled(piece, r, *color);
        x = end;
    }
}

/// Tarjeta: recuadro con título opcional para agrupar.
pub fn card<R>(ui: &mut egui::Ui, title: Option<&str>, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    lit_frame(ui, card_frame(colors().border), |ui| {
        ui.set_width(ui.available_width());
        if let Some(title) = title {
            ui.label(RichText::new(title).font(strong_font(SIZE_BODY)).color(colors().text));
            ui.add_space(4.0);
        }
        add(ui)
    })
    .inner
}

/// Un recuadro grande con la luz que sigue al ratón, por detrás de lo que lleva dentro.
pub fn lit_frame<R>(ui: &mut egui::Ui, frame: egui::Frame, add: impl FnOnce(&mut egui::Ui) -> R) -> egui::InnerResponse<R> {
    let id = ui.next_auto_id();
    let round = frame.rounding.nw;
    let mut open = frame.begin(ui);
    let behind = open.content_ui.painter().add(egui::Shape::Noop);
    let inner = add(&mut open.content_ui);
    let painter = open.content_ui.painter().clone();
    let response = open.end(ui);
    painter.set(behind, motion::light(ui, id, response.rect, round));
    egui::InnerResponse::new(inner, response)
}

/// Marco de tarjeta con un borde de color (p. ej. rojo para lo peligroso).
pub fn card_frame(border: Color32) -> egui::Frame {
    egui::Frame::none()
        .fill(colors().surface)
        .stroke(Stroke::new(1.0_f32, border))
        .rounding(Rounding::same(CARD_RADIUS))
        .inner_margin(Margin::same(PAD))
}

/// Encabezado de página: título, lo que vaya a su derecha y una línea de ayuda (o "").
/// Todas las páginas lo usan, para que el contenido empiece con el mismo aire.
pub fn header(ui: &mut egui::Ui, title: &str, help_text: &str, right: impl FnOnce(&mut egui::Ui)) {
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        ui.horizontal(|ui| {
            ui.label(self::title(title));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), right);
        });
        if !help_text.is_empty() {
            help(ui, help_text);
        }
    });
    // Sin ayuda, la fila del título ya trae aire por debajo.
    ui.add_space(if help_text.is_empty() { GAP - 8.0 } else { GAP - 4.0 });
}

/// Filas de un formulario, con aire entre ellas.
pub fn form(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = FORM_GAP;
        add(ui);
    });
}

/// Línea fina entre filas, con el mismo aire arriba y abajo.
pub fn divider(ui: &mut egui::Ui) {
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        ui.add(egui::Separator::default().spacing(16.0));
    });
}

/// Texto de ayuda (pequeño y gris).
pub fn help(ui: &mut egui::Ui, text: &str) {
    ui.add(egui::Label::new(RichText::new(text).size(SIZE_SMALL).color(colors().text_weak)).wrap());
}

/// Mensaje de estado (verde, ámbar o rojo) que se parte en varias líneas.
pub fn status(ui: &mut egui::Ui, color: Color32, text: &str) {
    ui.add(egui::Label::new(RichText::new(text).color(color)).wrap());
}

/// Barra de progreso con los colores de la app.
pub fn progress(fraction: f32, text: String) -> egui::ProgressBar {
    egui::ProgressBar::new(fraction)
        .fill(colors().teal.gamma_multiply(0.75))
        .rounding(Rounding::same(RADIUS))
        .text(RichText::new(text).color(colors().text))
}
