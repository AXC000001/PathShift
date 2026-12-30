//! Las filas de una lista: llegan, se van y cambian de sitio.

use std::hash::Hash;
use std::sync::Arc;

use eframe::egui::{self, Color32, Context, Id, Rect, Shape, Vec2};
use eframe::egui::emath::TSTransform;
use eframe::egui::epaint::ClippedShape;

use crate::core::effects::Fx;
use super::{of, time};
use super::clock::{now, part, still_there};
use super::drawn::{bend, mark, repaint};
use super::follow::{away, curve};

/// Una fila tal como se vio la última vez.
#[derive(Clone)]
struct Line {
    key: Id,
    /// Su sitio, y lo que le faltaba (hacia abajo) para llegar a él.
    rect: Rect,
    off: f32,
    shapes: Arc<Vec<ClippedShape>>,
}

/// Una que ya no está: su hueco se encoge donde estaba.
#[derive(Clone)]
struct Left {
    line: Line,
    /// La que tenía encima.
    after: Option<Id>,
    at: f64,
}

/// Otro orden u otro filtro: cada fila va de donde estaba a donde está ahora.
#[derive(Clone)]
struct Shuffle {
    at: f64,
    /// Dónde empezaba lo que la contiene y qué había.
    top: f32,
    was: Arc<Vec<Line>>,
    /// Lo que ya no sale.
    gone: Arc<Vec<Line>>,
}

#[derive(Clone)]
struct Lines {
    epoch: Id,
    pass: u64,
    /// Dónde empieza lo que la contiene: lo demás se mide desde ahí, por si la página se desplaza. No es la primera
    /// fila, que baja si encima sale un aviso.
    top: Option<f32>,
    lines: Vec<Line>,
    left: Vec<Left>,
    /// Las recién llegadas y desde cuándo.
    fresh: Vec<(Id, f64)>,
    shuffle: Option<Shuffle>,
}

/// Una lista cuyas filas se encogen al quitarlas, se abren al añadirlas y se deslizan al cambiar de orden.
pub struct Leaving {
    id: Id,
    /// `None`: sin animaciones.
    now: Option<Lines>,
    /// Cuánto medía cada una en el fotograma anterior.
    tall: Vec<(Id, f32)>,
    last: Option<Id>,
    /// El color de detrás: una fila que se desliza tapa las que cruza.
    ground: Color32,
}

/// Lo que tarda una fila en abrirse o en cerrarse, y en ir a otro sitio.
const LINE_OPENS: f32 = 0.22;
const LINE_MOVES: f32 = 0.26;

/// Empieza a dibujar la lista `id`, que ahora tiene `keys`. `epoch`: si cambia (otro filtro, otro orden), lo que falta
/// no se quitó: se desvanece, y las demás van a su nuevo sitio.
pub fn leaving(ctx: &Context, id: impl Hash, epoch: impl Hash, keys: &[Id], ground: Color32) -> Leaving {
    let (id, epoch) = (Id::new(("leaving", id)), Id::new(epoch));
    if of(ctx, Fx::Base).is_none() {
        ctx.data_mut(|d| d.remove::<Lines>(id));
        return Leaving { id, now: None, tall: Vec::new(), last: None, ground };
    }
    let mut new = Lines { epoch, pass: ctx.cumulative_pass_nr(), top: None, lines: Vec::new(), left: Vec::new(), fresh: Vec::new(), shuffle: None };
    let mut tall = Vec::new();
    if let Some(before) = ctx.data(|d| d.get_temp::<Lines>(id)).filter(|k| still_there(ctx, k.pass)) {
        let at = now(ctx);
        tall = before.lines.iter().map(|l| (l.key, l.rect.height())).collect();
        let known = |k: &Id| before.lines.iter().any(|l| l.key == *k);
        let stay: Vec<Id> = before.lines.iter().map(|l| l.key).filter(|k| keys.contains(k)).collect();
        let mut order: Vec<Id> = Vec::with_capacity(stay.len());
        for k in keys.iter().filter(|k| known(k)) {
            if !order.contains(k) {
                order.push(*k);
            }
        }
        if before.epoch != epoch || order != stay {
            new.shuffle = before.top.map(|top| {
                let (was, gone) = before.lines.into_iter().partition(|l: &Line| keys.contains(&l.key));
                Shuffle { at, top, was: Arc::new(was), gone: Arc::new(gone) }
            });
        } else {
            new.shuffle = before.shuffle.filter(|s| now(ctx) - s.at < f64::from(time(ctx, Fx::Base, LINE_MOVES)));
            new.fresh = before.fresh;
            // Las que trae otro filtro no se abren: aparecen en su sitio.
            let came = |k: &Id| !tall.iter().any(|t| t.0 == *k) && !new.fresh.iter().any(|f| f.0 == *k);
            let came: Vec<Id> = keys.iter().filter(|k| came(k)).copied().collect();
            new.fresh.extend(came.into_iter().map(|k| (k, at)));
            new.fresh.retain(|f| at - f.1 < f64::from(time(ctx, Fx::Base, LINE_OPENS)));
            new.left = before.left;
            // Si volvió, ya no se está yendo.
            new.left.retain(|l| !keys.contains(&l.line.key));
            let mut after = None;
            for line in before.lines {
                if keys.contains(&line.key) {
                    after = Some(line.key);
                } else {
                    new.left.push(Left { line, after, at });
                }
            }
            // Si se va también la de encima, sube al principio.
            for l in &mut new.left {
                l.after = l.after.filter(|a| keys.contains(a));
            }
        }
    }
    Leaving { id, now: Some(new), tall, last: None, ground }
}

/// La lista `id` no se dibuja en este fotograma, pero sigue siendo la misma (p. ej. se está trabajando).
pub fn keep_lines(ctx: &Context, id: impl Hash) {
    let (id, pass) = (Id::new(("leaving", id)), ctx.cumulative_pass_nr());
    ctx.data_mut(|d| {
        if let Some(mut lines) = d.get_temp::<Lines>(id) {
            lines.pass = pass;
            d.insert_temp(id, lines);
        }
    });
}

impl Leaving {
    /// Dibuja una fila y, antes, lo que quede de las que había encima.
    pub fn row<R>(&mut self, ui: &mut egui::Ui, key: Id, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
        self.shrink(ui);
        self.last = Some(key);
        let Some(now) = &mut self.now else { return add(ui) };
        let ctx = ui.ctx().clone();
        let (list_top, top) = (now.top.unwrap_or_default(), ui.cursor().top());
        let (gap, view) = (ui.spacing().item_spacing.y, ui.clip_rect());
        let opens = now.fresh.iter().find(|f| f.0 == key).map_or(1.0, |f| part(&ctx, f.1, time(&ctx, Fx::Base, LINE_OPENS)));
        let moves = now.shuffle.as_ref().map(|s| (s, part(&ctx, s.at, time(&ctx, Fx::Base, LINE_MOVES)))).filter(|m| m.1 < 1.0);
        let was = moves.map(|(s, _)| s.was.iter().find(|l| l.key == key));
        let under = ui.painter().add(Shape::Noop);
        let from = mark(ui);
        let (out, height);
        if opens < 1.0 {
            let shown = curve(opens, 0.0);
            let all = ui.available_rect_before_wrap();
            // Se sabe cuánto mide al terminar de dibujarla: hasta entonces, lo del fotograma anterior.
            let tall = self.tall.iter().find(|t| t.0 == key).map_or(0.0, |t| t.1);
            let mut inner = ui.new_child(egui::UiBuilder::new().id_salt(key).max_rect(all));
            inner.multiply_opacity(shown);
            inner.set_clip_rect(view.intersect(all.with_max_y(top + tall * shown).expand2(Vec2::new(2.0, 0.0))));
            out = add(&mut inner);
            height = inner.min_rect().height();
            let taken = (height + gap) * shown - gap;
            if taken > 0.0 {
                ui.allocate_space(Vec2::new(all.width(), taken));
            }
        } else {
            let opacity = ui.painter().opacity();
            if let (Some((_, t)), Some(None)) = (moves, was) {
                ui.set_opacity(opacity * t);
            }
            out = add(ui);
            ui.set_opacity(opacity);
            height = (ui.cursor().top() - gap - top).max(0.0);
        }
        let rect = Rect::from_x_y_ranges(ui.max_rect().x_range(), top..=top + height);
        // De lo que no se ve basta con el alto.
        let seen = rect.intersects(view);
        let shapes = ctx.graphics(|g| g.get(ui.layer_id()).filter(|_| seen).map(|l| l.all_entries().skip(from).cloned().collect::<Vec<_>>()));
        let mut off = 0.0;
        if let (Some((s, t)), Some(Some(was))) = (moves, was) {
            // Más lejos que lo que se ve no hace falta: solo iría más deprisa.
            let far = (was.rect.top() + was.off - s.top) - (top - list_top);
            off = far.clamp(-view.height(), view.height()) * (1.0 - curve(t, 0.0));
            let moved = rect.translate(Vec2::new(0.0, off));
            if moved.intersects(view) && off.abs() > 0.1 {
                ui.painter().set(under, Shape::rect_filled(moved, 0.0, self.ground));
                // Si acaba fuera de la vista, o a medias, egui no la dibuja entera: se enseña como era.
                let as_it_was = !view.contains_rect(rect) && !was.shapes.is_empty();
                bend(ui, from, TSTransform::from_translation(Vec2::new(0.0, off)), Some(if as_it_was { Rect::NOTHING } else { view }));
                if as_it_was {
                    repaint(ui, &was.shapes, moved.top() - was.rect.top(), 1.0, view);
                }
            }
        }
        now.lines.push(Line { key, rect, off, shapes: Arc::new(shapes.unwrap_or_default()) });
        out
    }

    /// Solo el hueco de una fila que no se ve. `false`: se está moviendo, hay que dibujarla.
    pub fn skip(&mut self, ui: &mut egui::Ui, key: Id, height: f32) -> bool {
        if self.now.as_ref().is_some_and(|n| n.shuffle.is_some() || n.fresh.iter().any(|f| f.0 == key)) {
            return false;
        }
        self.shrink(ui);
        self.last = Some(key);
        let rect = Rect::from_x_y_ranges(ui.max_rect().x_range(), ui.cursor().top()..=ui.cursor().top() + height);
        ui.allocate_space(rect.size());
        if let Some(now) = &mut self.now {
            now.lines.push(Line { key, rect, off: 0.0, shapes: Arc::default() });
        }
        true
    }

    /// Las que se están yendo justo aquí.
    fn shrink(&mut self, ui: &mut egui::Ui) {
        let Some(now) = &mut self.now else { return };
        if now.top.is_none() {
            let top = ui.max_rect().top();
            now.top = Some(top);
            // Lo que otro filtro ya no enseña, debajo de todo.
            if let Some(s) = &now.shuffle {
                let t = part(ui.ctx(), s.at, time(ui.ctx(), Fx::Base, LINE_MOVES));
                for l in s.gone.iter().filter(|_| t < 0.4) {
                    repaint(ui, &l.shapes, l.off + top - s.top, 1.0 - t / 0.4, ui.clip_rect());
                }
            }
        }
        let pace = time(ui.ctx(), Fx::Base, LINE_OPENS);
        let last = self.last;
        now.left.retain(|l| {
            if l.after != last {
                return true;
            }
            let gone = away(part(ui.ctx(), l.at, pace));
            if gone >= 1.0 {
                return false;
            }
            let top = ui.cursor().top();
            let gap = ui.spacing().item_spacing.y * gone;
            let height = l.line.rect.height() * (1.0 - gone);
            let area = l.line.rect.with_min_y(top).with_max_y(top + height);
            repaint(ui, &l.line.shapes, top - l.line.rect.top(), 1.0 - gone, area.expand2(Vec2::new(2.0, 0.0)).intersect(ui.clip_rect()));
            ui.allocate_space(Vec2::new(area.width(), (height - gap).max(0.0)));
            true
        });
    }

    /// Tras la última fila.
    pub fn end(mut self, ui: &mut egui::Ui) {
        self.shrink(ui);
        if let Some(now) = self.now {
            ui.data_mut(|d| d.insert_temp(self.id, now));
        }
    }
}
