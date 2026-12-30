//! Páginas que llegan de su lado, y cosas que entran una tras otra.

use std::hash::Hash;
use std::sync::Arc;

use eframe::egui::{self, Context, Id, Rect, Vec2};
use eframe::egui::emath::TSTransform;
use eframe::egui::epaint::ClippedShape;

use crate::core::effects::Fx;
use super::{of, Play, time};
use super::clock::{now, part, still_there};
use super::drawn::{bend, mark, scale};
use super::follow::curve;

/// Una página tal como se vio la última vez, y la de antes si aún se está yendo.
#[derive(Clone)]
struct Page {
    index: usize,
    pass: u64,
    seen: Arc<Vec<ClippedShape>>,
    old: Arc<Vec<ClippedShape>>,
    /// De qué lado llega.
    way: Vec2,
    at: f64,
}

/// La página, apartada `off` hacia `next`. El zoom empuja hacia el centro: se le suma al recorrido, o en una ventana
/// ancha el borde de ese lado se quedaría quieto o iría al revés.
pub(super) fn shove(view: Rect, next: Vec2, off: f32) -> TSTransform {
    const ZOOM: f32 = 0.03;
    let long = (view.size() * next).length();
    let far = (long * 0.12).min(120.0) + ZOOM * long / 2.0;
    scale(view.center(), 1.0 - ZOOM * off, next * (far * off))
}

/// Dibuja una página. Al cambiar de `index`, la nueva llega desde el lado en que está en su menú y la de antes se va
/// por el otro, más deprisa. `next`: hacia dónde queda ahí la siguiente (`RIGHT` si va acostado, `DOWN` si va de pie);
/// si se eligió en un selector, manda cómo: con sus flechas, hacia los lados; en su lista, hacia arriba o abajo.
/// Sin ese efecto, una se cambia por la otra sin moverse. La nueva se puede pulsar ya.
pub fn turn<R>(ui: &mut egui::Ui, id: impl Hash, index: usize, next: Vec2, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let ctx = ui.ctx().clone();
    let id = Id::new(("turn", id));
    let (seconds, strength) = match of(&ctx, Fx::Page) {
        Some(play) => (0.3 * play.pace, play.strength),
        None => (time(&ctx, Fx::Base, 0.2), 0.0),
    };
    if seconds <= 0.0 {
        ctx.data_mut(|d| d.remove::<Page>(id));
        return add(ui);
    }
    let pass = ctx.cumulative_pass_nr();
    let known = ctx.data(|d| d.get_temp::<Page>(id)).filter(|p| still_there(&ctx, p.pass));
    let mut page = match known {
        Some(p) if p.index != index => {
            let pick = ctx.data(|d| d.get_temp::<(Vec2, u64)>(last_pick())).filter(|a| still_there(&ctx, a.1));
            let way = pick.map_or(if index > p.index { next } else { -next }, |a| a.0);
            Page { index, old: p.seen.clone(), way, at: now(&ctx), ..p }
        }
        Some(p) => p,
        None => Page { index, pass, seen: Arc::default(), old: Arc::default(), way: next, at: f64::MIN },
    };
    let t = part(&ctx, page.at, seconds);
    // Frena menos que lo demás y se ve entera pronto: si no, para cuando se ve ya ha llegado y no parece que se mueva.
    let gone = 1.0 - (1.0 - t).powi(2);
    const SEEN: f32 = 0.35;
    let view = ui.clip_rect();
    // Lo que se aparta de su sitio (`far`, de 0.0 a 1.0) la que llega (1.0) o la que se va (-1.0).
    let pose = |way: f32, far: f32| shove(view, page.way, way * strength * far);
    if t < 1.0 {
        let how = pose(-1.0, gone);
        let mut painter = ui.painter().clone();
        painter.set_opacity(painter.opacity() * (1.0 - t / SEEN).max(0.0));
        for s in page.old.iter().filter(|_| t < SEEN) {
            let mut shape = s.shape.clone();
            shape.transform(how);
            painter.set_clip_rect((how * s.clip_rect).intersect(view));
            painter.add(shape);
        }
        ui.multiply_opacity((t / SEEN).min(1.0));
    } else {
        page.old = Arc::default();
    }
    let start = mark(ui);
    let out = add(ui);
    if t < 1.0 {
        bend(ui, start, pose(1.0, 1.0 - gone), Some(view));
    }
    // Ya movida: si se vuelve a cambiar a medias, se va desde donde estaba.
    let shapes = ctx.graphics(|g| g.get(ui.layer_id()).map(|l| l.all_entries().skip(start).cloned().collect::<Vec<_>>()));
    (page.seen, page.pass) = (Arc::new(shapes.unwrap_or_default()), pass);
    ctx.data_mut(|d| d.insert_temp(id, page));
    out
}

/// Lo último que se eligió en un selector: hacia dónde y en qué pasada.
fn last_pick() -> Id {
    Id::new("last pick")
}

/// Apunta que algo se eligió en una lista: `down`, más abajo de lo que estaba.
pub fn by_list(ctx: &Context, down: bool) {
    let last = (if down { Vec2::DOWN } else { Vec2::UP }, ctx.cumulative_pass_nr());
    ctx.data_mut(|d| d.insert_temp(last_pick(), last));
}

/// Apunta que algo cambió con una flecha: `forward`, la de la derecha.
pub fn by_arrow(ctx: &Context, id: Id, forward: bool) {
    let side = if forward { 1.0_f32 } else { -1.0 };
    let (push, last) = ((side, now(ctx)), (Vec2::new(side, 0.0), ctx.cumulative_pass_nr()));
    ctx.data_mut(|d| {
        d.insert_temp(id.with("push"), push);
        d.insert_temp(last_pick(), last);
    });
}

/// Lo que le falta para llegar a lo que trajo la flecha: hacia qué lado (-1.0 a 1.0) está todavía.
pub fn arrow_left(ctx: &Context, id: Id) -> f32 {
    let Some((side, at)) = ctx.data(|d| d.get_temp::<(f32, f64)>(id.with("push"))) else { return 0.0 };
    let strength = of(ctx, Fx::Base).map_or(0.0, |p| p.strength.min(1.0));
    side * strength * (1.0 - curve(part(ctx, at, time(ctx, Fx::Base, 0.18)), 0.0))
}

/// Cosas que entran una tras otra al salir por primera vez.
pub struct Cascade {
    since: f64,
    play: Option<Play>,
}

pub fn cascade(ctx: &Context, id: impl Hash) -> Cascade {
    let id = Id::new(("cascade", id));
    let known = ctx.data(|d| d.get_temp::<(f64, u64)>(id)).filter(|k| still_there(ctx, k.1));
    let since = known.map_or_else(|| now(ctx), |k| k.0);
    // Fuera del cierre: dentro, `ctx` ya está ocupado y se quedaría esperando para siempre.
    let seen = (since, ctx.cumulative_pass_nr());
    ctx.data_mut(|d| d.insert_temp(id, seen));
    Cascade { since, play: of(ctx, Fx::Base) }
}

impl Cascade {
    /// La número `n`, contando desde 0.
    pub fn item(&self, ui: &mut egui::Ui, n: usize, add: impl FnOnce(&mut egui::Ui)) {
        let part = self.play.map_or(1.0, |p| {
            let wait = f64::from((0.04 + 0.045 * n as f32) * p.pace);
            curve(part(ui.ctx(), self.since + wait, 0.2 * p.pace), 0.0)
        });
        ui.scope(|ui| {
            ui.multiply_opacity(part);
            let from = mark(ui);
            add(ui);
            let far = -8.0 * self.play.map_or(0.0, |p| p.strength) * (1.0 - part);
            bend(ui, from, TSTransform::from_translation(Vec2::new(far, 0.0)), None);
        });
    }
}
