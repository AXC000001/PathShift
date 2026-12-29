//! Cómo se reparten «Mover carpeta» y «Solo enlazar»: a la izquierda, lo que se elige; a
//! la derecha, un recuadro que dice qué sigue y lleva los botones. En una ventana estrecha
//! ese recuadro es una franja abajo, con lo mismo resumido y los botones siempre a la vista.

use std::borrow::Cow;

use eframe::egui::{self, pos2, vec2, Color32, Rect, RichText, Sense, Stroke};
use egui_phosphor::regular as icon;

use super::{motion, theme};
use crate::core::i18n::t;

/// Ancho del recuadro de la derecha.
const SIDE_W: f32 = 296.0;
/// Con menos ancho que esto, el recuadro pasa abajo.
const WIDE: f32 = 752.0;
const BUTTON_GAP: f32 = 8.0;
const STRIP_PAD: f32 = 12.0;

/// Un botón del recuadro. `tip`: ayuda al pasar el ratón, esté o no activado.
pub struct Button<A> {
    pub text: Cow<'static, str>,
    pub action: A,
    /// El importante (solo uno).
    pub primary: bool,
    pub enabled: bool,
    pub tip: &'static str,
}

/// El momento en el que está la página.
pub struct Now<A> {
    pub title: &'static str,
    /// Resumen para la franja: frase y detalle.
    pub short: (String, String),
    /// Hay algo que leer antes de seguir: la franja se abre sola.
    pub important: bool,
    /// El último es el que manda: abajo del todo, o a la derecha en la franja.
    pub buttons: Vec<Button<A>>,
}

/// Lo que se recuerda de un fotograma a otro.
#[derive(Clone, Copy, Default, PartialEq)]
struct Known {
    /// Alto de lo que dice el recuadro, sin los botones.
    content: f32,
    /// La franja se abrió o se cerró a mano (vale para `title`).
    open: Option<bool>,
    title: Option<egui::Id>,
    strip: f32,
}

/// Dibuja la página. `left` hace lo de la izquierda; con lo que devuelve, `now` dice en qué
/// momento está y `body` lo cuenta. Devuelve también el botón pulsado.
pub fn show<S, R, A: Copy>(
    ui: &mut egui::Ui,
    st: &mut S,
    left: impl FnOnce(&mut egui::Ui, &mut S) -> R,
    now: impl FnOnce(&S, &R) -> Now<A>,
    body: impl FnOnce(&mut egui::Ui, &mut S, &R),
) -> (R, Option<A>) {
    let id = egui::Id::new("guide");
    let all = ui.available_rect_before_wrap();
    let wide = all.width() >= WIDE;
    let known = ui.data(|d| d.get_temp::<Known>(id)).unwrap_or_default();
    let mut new = known;

    let place = if wide {
        all.with_max_x(all.right() - SIDE_W - theme::GAP)
    } else {
        all.with_max_y((all.bottom() - known.strip - theme::GAP).max(all.top()))
    };
    let out = theme::inside(ui, place, egui::Layout::top_down(egui::Align::Min), |ui| {
        let out = egui::ScrollArea::vertical().id_salt("choices").auto_shrink([false, true]).max_height(place.height()).show(ui, |ui| left(ui, st));
        theme::fade_edges(ui, &out, place.width(), theme::colors().bg);
        out
    });
    let result = out.inner;
    let hidden = (out.content_size.y - place.height()).max(0.0);
    let now = now(st, &result);
    let title = Some(egui::Id::new(now.title));
    if known.title != title {
        (new.title, new.open) = (title, None);
    }

    let mut clicked = None;
    let used = if wide {
        let (height, natural) = side_box(ui, id, all, out.content_size.y, &now, &mut new, &mut clicked, |ui| body(ui, st, &result));
        theme::set_hidden(ui, hidden.max(natural - all.height()));
        Rect::from_min_size(all.min, vec2(all.width(), height.max(out.content_size.y).min(all.height())))
    } else {
        strip(ui, id, all, &now, &mut new, &mut clicked, |ui| body(ui, st, &result));
        all
    };
    ui.allocate_rect(used, Sense::hover());
    if (new.content - known.content).abs() > 0.5 || (new.strip - known.strip).abs() > 0.5 || new.open != known.open || new.title != known.title {
        ui.data_mut(|d| d.insert_temp(id, new));
        ui.ctx().request_discard("alto del recuadro");
    }
    (result, clicked)
}

/// El recuadro de la derecha. `left`: cuánto mide lo de la izquierda. Devuelve cuánto mide y cuánto haría falta.
#[allow(clippy::too_many_arguments)]
fn side_box<A: Copy>(ui: &mut egui::Ui, id: egui::Id, all: Rect, left: f32, now: &Now<A>, new: &mut Known, clicked: &mut Option<A>, body: impl FnOnce(&mut egui::Ui)) -> (f32, f32) {
    let c = theme::colors();
    let n = now.buttons.len() as f32;
    let buttons = if n > 0.0 { n * theme::CONTROL_H + (n - 1.0) * BUTTON_GAP + theme::GAP } else { 0.0 };
    let natural = new.content + buttons + 2.0 * theme::PAD;
    let height = natural.max(left).min(all.height());
    let rect = Rect::from_min_size(pos2(all.right() - SIDE_W, all.top()), vec2(SIDE_W, height));
    ui.painter().rect(rect, theme::CARD_RADIUS, c.surface, Stroke::new(1.0_f32, c.border));
    ui.painter().add(motion::light(ui, id, rect, theme::CARD_RADIUS));
    let inner = rect.shrink(theme::PAD);
    new.content = theme::scroll_in(ui, inner.with_max_y(inner.bottom() - buttons), ("guide", now.title), true, |ui| {
        told(ui);
        motion::swap(ui, "guide", (now.title, &now.short.1), |ui| {
            ui.label(RichText::new(now.title).font(theme::strong_font(theme::SIZE_BODY)).color(c.text));
            body(ui);
        });
    });
    for (i, b) in now.buttons.iter().rev().enumerate() {
        let bottom = inner.bottom() - i as f32 * (theme::CONTROL_H + BUTTON_GAP);
        let at = Rect::from_min_max(pos2(inner.left(), bottom - theme::CONTROL_H), pos2(inner.right(), bottom));
        theme::inside(ui, at, egui::Layout::top_down_justified(egui::Align::Center), |ui| {
            theme::appear(ui, ("guide button", i), &b.text);
            if button(ui, b) {
                *clicked = Some(b.action);
            }
        });
    }
    (height, natural)
}

/// La franja de abajo, en una ventana estrecha.
fn strip<A: Copy>(ui: &mut egui::Ui, id: egui::Id, all: Rect, now: &Now<A>, new: &mut Known, clicked: &mut Option<A>, body: impl FnOnce(&mut egui::Ui)) {
    let c = theme::colors();
    let open = new.open.unwrap_or(now.important);
    let row = theme::CONTROL_H + 2.0 * STRIP_PAD;
    // Crece hacia arriba: los botones no se mueven de abajo.
    let part = theme::ease(ui, id.with("strip"), open, theme::OPENING);
    let content = (new.content + theme::GAP).min(all.height() * 0.55) * part;
    new.strip = row + content;
    let rect = all.with_min_y(all.bottom() - new.strip);
    ui.painter().rect(rect, theme::CARD_RADIUS, c.surface, Stroke::new(1.0_f32, c.accent));
    ui.painter().add(motion::light(ui, id, rect, theme::CARD_RADIUS));
    let inner = rect.shrink2(vec2(theme::PAD, STRIP_PAD));
    if content > theme::GAP + 1.0 {
        let at = inner.with_max_y(inner.top() + content - theme::GAP);
        new.content = theme::scroll_in(ui, at, ("strip", now.title), true, |ui| {
            told(ui);
            motion::swap(ui, "guide", (now.title, &now.short.1), |ui| body(ui));
        });
    }
    let line = inner.with_min_y(inner.bottom() - theme::CONTROL_H);
    theme::inside(ui, line, egui::Layout::right_to_left(egui::Align::Center), |ui| {
        for b in now.buttons.iter().rev() {
            if button(ui, b) {
                *clicked = Some(b.action);
            }
        }
        let (glyph, tip) = if open { (icon::CARET_DOWN, t("Ver menos", "Show less")) } else { (icon::CARET_UP, t("Ver más", "Show more")) };
        let caret = theme::button(RichText::new(glyph).size(theme::ICON)).min_size(egui::Vec2::splat(theme::CONTROL_H));
        if ui.add(caret).on_hover_text(tip).clicked() {
            new.open = Some(!open);
        }
        let text = ui.available_rect_before_wrap();
        theme::inside(ui, text, egui::Layout::top_down(egui::Align::Min), |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            theme::appear(ui, "guide strip", (open, now.title, &now.short.1));
            if open {
                // El resumen ya está contado arriba.
                ui.add_space(9.0);
                theme::slide(ui, RichText::new(now.title).font(theme::strong_font(theme::SIZE_BODY)).color(c.text));
                return;
            }
            theme::slide(ui, RichText::new(&now.short.0).color(c.text));
            theme::slide(ui, RichText::new(&now.short.1).size(theme::SIZE_SMALL).color(c.text_weak));
        });
    });
}

/// Aire de lo que se cuenta: más junto que los controles de una página.
fn told(ui: &mut egui::Ui) {
    ui.spacing_mut().item_spacing = vec2(8.0, 12.0);
    ui.spacing_mut().interact_size.y = 0.0;
}

fn button<A>(ui: &mut egui::Ui, b: &Button<A>) -> bool {
    let shape = if b.primary { theme::primary(&b.text) } else { theme::button(&*b.text).min_size(vec2(0.0, theme::CONTROL_H)) };
    let resp = ui.add_enabled(b.enabled, shape);
    if b.tip.is_empty() {
        return resp.clicked();
    }
    resp.on_hover_text(b.tip).on_disabled_hover_text(b.tip).clicked()
}

/// Una línea del recuadro: icono, frase y (o "") su explicación.
pub fn line(ui: &mut egui::Ui, mark: (Color32, &str), title: &str, detail: &str) {
    ui.horizontal_top(|ui| {
        ui.label(RichText::new(mark.1).size(theme::ICON).color(mark.0));
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            theme::status(ui, theme::colors().text, title);
            if !detail.is_empty() {
                theme::help(ui, detail);
            }
        });
    });
}

/// Una tarea que se hace por partes: hecha, en marcha o por hacer.
pub fn tasks(ui: &mut egui::Ui, names: &[&str], at: usize) {
    let c = theme::colors();
    for (i, name) in names.iter().enumerate() {
        ui.horizontal(|ui| {
            match i.cmp(&at) {
                std::cmp::Ordering::Less => _ = ui.label(RichText::new(icon::CHECK_CIRCLE).size(theme::ICON).color(c.ok)),
                std::cmp::Ordering::Equal => _ = ui.add(egui::Spinner::new().size(theme::ICON)),
                std::cmp::Ordering::Greater => _ = ui.label(RichText::new(icon::CIRCLE).size(theme::ICON).color(c.text_weak)),
            }
            ui.label(RichText::new(*name).color(if i > at { c.text_weak } else { c.text }));
        });
    }
}

/// Los tres pasos de la página. `done`: si los dos primeros ya están.
pub fn steps(ui: &mut egui::Ui, names: [&str; 3], done: [bool; 2]) {
    let c = theme::colors();
    let numbers = [icon::NUMBER_CIRCLE_ONE, icon::NUMBER_CIRCLE_TWO, icon::NUMBER_CIRCLE_THREE];
    let next = done.iter().position(|d| !d).unwrap_or(2);
    for (i, name) in names.into_iter().enumerate() {
        let (glyph, mark, text) = if done.get(i) == Some(&true) {
            (icon::CHECK_CIRCLE, c.ok, c.text_weak)
        } else if i == next {
            (numbers[i], c.accent_hover, c.text)
        } else {
            (numbers[i], c.text_weak, c.text_weak)
        };
        ui.horizontal(|ui| {
            ui.label(RichText::new(glyph).size(theme::ICON).color(mark));
            theme::status(ui, text, name);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Dibuja la página en una ventana y dice dónde quedaron los botones.
    fn buttons(width: f32, height: f32, left: f32, told: f32) -> Vec<Rect> {
        let ctx = egui::Context::default();
        theme::apply(&ctx);
        let mut places = Vec::new();
        for _ in 0..6 {
            let screen = Rect::from_min_size(egui::Pos2::ZERO, vec2(width, height));
            let out = ctx.run(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ctx| {
                egui::CentralPanel::default().frame(egui::Frame::none()).show(ctx, |ui| {
                    let b = |text: &'static str, primary| Button { text: text.into(), action: (), primary, enabled: true, tip: "" };
                    show(
                        ui,
                        &mut (),
                        |ui, ()| _ = ui.allocate_space(vec2(100.0, left)),
                        |(), _| Now { title: "Uno", short: ("a".into(), "b".into()), important: true, buttons: vec![b("Otro", false), b("Este", true)] },
                        |ui, (), _| _ = ui.allocate_space(vec2(100.0, told)),
                    );
                });
            });
            places = out
                .shapes
                .iter()
                .filter_map(|s| match &s.shape {
                    egui::Shape::Text(t) if ["Otro", "Este"].contains(&t.galley.text()) => Some(t.visual_bounding_rect()),
                    _ => None,
                })
                .collect();
        }
        places
    }

    #[test]
    fn the_buttons_are_always_in_view() {
        for (width, height) in [(1000.0, 700.0), (848.0, 300.0), (692.0, 700.0), (692.0, 380.0)] {
            for (left, told) in [(100.0, 50.0), (2000.0, 50.0), (100.0, 2000.0), (2000.0, 2000.0)] {
                let all = buttons(width, height, left, told);
                assert_eq!(all.len(), 2, "{width}x{height} {left} {told}");
                assert!(all.iter().all(|r| r.bottom() < height && r.right() < width && r.top() > 0.0), "{width}x{height}: {all:?}");
                assert!(!all[0].intersects(all[1]));
            }
        }
    }
}
