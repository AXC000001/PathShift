//! Una cosa que se cambia por otra en el mismo sitio.

use std::hash::Hash;
use std::sync::Arc;

use eframe::egui::{self, Id, Rect, Vec2};
use eframe::egui::emath::TSTransform;
use eframe::egui::epaint::ClippedShape;

use crate::core::effects::Fx;
use super::time;
use super::clock::{now, part, still_there};
use super::drawn::mark;
use super::follow::away;

/// Lo que se vio la última vez en un sitio, y lo que había antes si aún se está yendo.
#[derive(Clone)]
struct Kept {
    what: Id,
    pass: u64,
    seen: (Rect, Arc<Vec<ClippedShape>>),
    old: (Rect, Arc<Vec<ClippedShape>>),
    at: f64,
}

/// Dibuja algo que a veces se cambia por otra cosa: cuando `what` es otro, lo de antes se va, lo nuevo aparece y el
/// alto pasa del uno al otro poco a poco. También vale para nada (sin alto). Lo nuevo se puede pulsar ya.
pub fn swap<R>(ui: &mut egui::Ui, id: impl Hash, what: impl Hash, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let (id, what) = (Id::new(("swap", id)), Id::new(what));
    let all = ui.available_rect_before_wrap();
    let pass = ui.ctx().cumulative_pass_nr();
    let none = || (all.with_max_y(all.top()), Arc::default());
    let known = ui.data(|d| d.get_temp::<Kept>(id)).filter(|k| still_there(ui.ctx(), k.pass));
    let (old, at) = match known {
        Some(k) if k.what != what => (k.seen, now(ui.ctx())),
        Some(k) => (k.old, k.at),
        None => (none(), f64::MIN),
    };
    let t = part(ui.ctx(), at, time(ui.ctx(), Fx::Base, 0.22));
    let gap = ui.spacing().item_spacing.y;
    // El hueco de después solo está si hay algo.
    let full = |h: f32| if h > 0.0 { h + gap } else { 0.0 };
    let clip = ui.clip_rect();
    if t < 1.0 {
        let how = TSTransform::from_translation(all.min - old.0.min);
        let mut painter = ui.painter().clone();
        painter.set_opacity(painter.opacity() * (1.0 - 2.5 * t).max(0.0));
        for s in old.1.iter() {
            let mut shape = s.shape.clone();
            shape.transform(how);
            painter.set_clip_rect((how * s.clip_rect).intersect(clip));
            painter.add(shape);
        }
    }
    let mut inner = ui.new_child(egui::UiBuilder::new().id_salt(id).max_rect(all));
    if t < 1.0 {
        inner.multiply_opacity(((t - 0.2) / 0.8).max(0.0));
        // Se sabe cuánto mide al terminar de dibujarlo: hasta entonces, lo del fotograma anterior.
        let last = ui.data(|d| d.get_temp::<Kept>(id)).filter(|k| k.what == what).map_or(0.0, |k| k.seen.0.height());
        let tall = egui::lerp(old.0.height()..=last.max(old.0.height()), away(t));
        inner.set_clip_rect(clip.intersect(all.with_max_y(all.top() + tall).expand2(Vec2::new(2.0, 0.0))));
    }
    let from = mark(&inner);
    let out = add(&mut inner);
    let shapes = ui.ctx().graphics(|g| g.get(ui.layer_id()).map(|l| l.all_entries().skip(from).cloned().collect::<Vec<_>>()));
    let height = inner.min_rect().height();
    let taken = egui::lerp(full(old.0.height())..=full(height), if t < 1.0 { away(t) } else { 1.0 });
    if taken > 0.0 {
        ui.allocate_space(Vec2::new(all.width(), (taken - gap).max(0.0)));
    }
    let seen = (all.with_max_y(all.top() + height), Arc::new(shapes.unwrap_or_default()));
    let old = if t < 1.0 { old } else { none() };
    ui.data_mut(|d| d.insert_temp(id, Kept { what, pass, seen, old, at }));
    out
}
