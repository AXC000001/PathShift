//! Números y recuadros que van hacia su sitio: curvas, rebote y cambios de idea a medio camino.

use std::hash::Hash;

use eframe::egui::{Context, Id, Rect, Vec2};

use crate::core::effects::Fx;
use super::{of, time};
use super::clock::{now, part, still_there};

/// Cuánto se pasa de largo lo que rebota.
pub(super) fn back(ctx: &Context) -> f32 {
    of(ctx, Fx::Bounce).map_or(0.0, |p| 0.9 * p.strength)
}

/// Frena al llegar. `back`: cuánto se pasa antes de volver (0.0, nada).
pub fn curve(t: f32, back: f32) -> f32 {
    let u = t.clamp(0.0, 1.0) - 1.0;
    1.0 + (back + 1.0) * u.powi(3) + back * u.powi(2)
}

/// Lo que falta para llegar y a qué velocidad (por `seconds` completos) en el momento `t` (0.0 a 1.0). `gap`: lo que
/// faltaba al salir; `push`: lo que ya empujaba entonces.
pub(super) fn way(t: f32, gap: f32, push: f32, back: f32) -> (f32, f32) {
    if t >= 1.0 {
        return (0.0, 0.0);
    }
    let u = t - 1.0;
    let slope = 3.0 * (back + 1.0) * u * u + 2.0 * back * u;
    (gap * (1.0 - curve(t, back)) + push * t * u * u, push * (1.0 - t) * (1.0 - 3.0 * t) - gap * slope)
}

/// Lo que hay que empujar para salir a la velocidad `speed` que ya se llevaba: así, si se cambia de idea a medio
/// camino, se desvía sin tirón. Quieto sale como siempre. Nunca tan rápido que se pase de largo.
pub(super) fn push(gap: f32, speed: f32, back: f32) -> f32 {
    if speed == 0.0 {
        return 0.0;
    }
    let most = (3.0 + back) * gap.abs();
    let speed = if speed * gap < 0.0 { speed.clamp(-most, most) } else { speed };
    speed + (3.0 + back) * gap
}

/// Desde cuándo cuenta un movimiento nuevo: si ya se movía, desde lo último que se vio (`seen`), para no quedarse
/// quieto un fotograma.
pub(super) fn since(ctx: &Context, moving: bool, seen: f64) -> f64 {
    if moving { seen } else { now(ctx) }
}

/// De 0.0 a 1.0 cuando `on`, arrancando y frenando suave. Si se arrepiente a medias, frena y da la vuelta.
pub fn soft(ctx: &Context, id: Id, on: bool, seconds: f32) -> f32 {
    #[derive(Clone, Copy)]
    struct Soft {
        on: bool,
        gap: f32,
        /// Con qué velocidad salió, y la de ahora, por segundo.
        start: f32,
        speed: f32,
        at: f64,
        seconds: f32,
        shown: f32,
        seen: f64,
    }
    let id = id.with("soft");
    let end = if on { 1.0 } else { 0.0 };
    let rest = Soft { on, gap: 0.0, start: 0.0, speed: 0.0, at: f64::MIN, seconds: 0.0, shown: end, seen: now(ctx) };
    let mut s = ctx.data(|d| d.get_temp::<Soft>(id)).unwrap_or(rest);
    if s.on != on {
        let gap = s.shown - end;
        // Lo que queda más cerca tarda menos.
        let seconds = seconds * (0.5 + 0.5 * gap.abs());
        let most = 3.0 * gap.abs();
        let start = s.speed * seconds;
        let start = if start * gap < 0.0 { start.clamp(-most, most) } else { start };
        s = Soft { on, gap, start, at: since(ctx, s.speed != 0.0, s.seen), seconds, ..s };
    }
    let t = if seconds <= 0.0 { 1.0 } else { part(ctx, s.at, s.seconds) };
    if t >= 1.0 {
        s = rest;
    } else {
        let u = 1.0 - t;
        s.shown = (end + s.gap * (1.0 + 2.0 * t) * u * u + s.start * t * u * u).clamp(0.0, 1.0);
        s.speed = (s.start * u * (1.0 - 3.0 * t) - 6.0 * s.gap * t * u) / s.seconds;
    }
    s.seen = now(ctx);
    ctx.data_mut(|d| d.insert_temp(id, s));
    s.shown
}

/// La parte hecha de un trabajo (0.0 a 1.0), que llega a saltos, avanzando sin ellos. Nunca enseña más de lo
/// que va: `target` es el tope. Si baja, es otro trabajo y se pone ahí.
pub fn flow(ctx: &Context, id: Id, target: f32) -> f32 {
    /// Cuánto tira el muelle. Se queda unas dos décimas por detrás.
    const RATE: f32 = 10.0;
    #[derive(Clone, Copy)]
    struct Flow {
        shown: f32,
        speed: f32,
        at: f64,
        pass: u64,
    }
    let (time, pass) = (now(ctx), ctx.cumulative_pass_nr());
    let hidden = ctx.input(|i| i.viewport().minimized == Some(true));
    let known = ctx.data(|d| d.get_temp::<Flow>(id)).filter(|f| still_there(ctx, f.pass) && f.shown <= target);
    let there = Flow { shown: target, speed: 0.0, at: time, pass };
    let f = match (known, of(ctx, Fx::Base)) {
        (Some(f), Some(play)) if !hidden => {
            let (dt, rate) = ((time - f.at) as f32, RATE / play.pace.max(0.1));
            let left = target - f.shown;
            let pull = rate * left - f.speed;
            let fade = (-rate * dt).exp();
            let next = (left + pull * dt) * fade;
            if next < 0.0005 {
                there
            } else {
                ctx.request_repaint();
                Flow { shown: target - next, speed: (f.speed + rate * pull * dt) * fade, at: time, pass }
            }
        }
        _ => there,
    };
    ctx.data_mut(|d| d.insert_temp(id, f));
    f.shown
}

/// Un número que va hacia `target`, pasándose un poco si `back`.
pub fn follow(ctx: &Context, id: Id, target: f32, seconds: f32, back: f32) -> f32 {
    #[derive(Clone, Copy)]
    struct Follow {
        to: f32,
        gap: f32,
        push: f32,
        at: f64,
        back: f32,
        shown: f32,
        /// Por segundo.
        speed: f32,
        seen: f64,
    }
    let time = now(ctx);
    let rest = Follow { to: target, gap: 0.0, push: 0.0, at: f64::MIN, back, shown: target, speed: 0.0, seen: time };
    let mut f = ctx.data(|d| d.get_temp::<Follow>(id)).unwrap_or(rest);
    if f.to != target {
        let gap = f.shown - target;
        f = Follow { to: target, gap, push: push(gap, f.speed * seconds, back), at: since(ctx, f.speed != 0.0, f.seen), back, ..f };
    }
    if seconds <= 0.0 {
        // Ya está ahí: que no lo repita si luego vuelve a tardar.
        f = rest;
    }
    let (left, speed) = way(part(ctx, f.at, seconds), f.gap, f.push, f.back);
    (f.shown, f.speed, f.seen) = (f.to + left, speed / seconds.max(1e-3), time);
    ctx.data_mut(|d| d.insert_temp(id, f));
    f.shown
}

/// Como `follow` con el rebote elegido (si lo hay).
pub fn spring(ctx: &Context, id: Id, target: f32, seconds: f32) -> f32 {
    follow(ctx, id, target, time(ctx, Fx::Base, seconds), back(ctx))
}

/// Dónde dibujar la marca de lo elegido: al elegir otra cosa (`which`), se desliza hasta ella. Si
/// solo se mueve la página, va pegada.
pub fn glide(ctx: &Context, id: Id, which: impl Hash, target: Rect) -> Rect {
    glide_with(ctx, id, which, target, back(ctx))
}

/// Como `glide`, sin pasarse nunca: para lo que cruza la ventana, que con el rebote se saldría de ella.
pub fn cross(ctx: &Context, id: Id, which: impl Hash, target: Rect) -> Rect {
    glide_with(ctx, id, which, target, 0.0)
}

fn glide_with(ctx: &Context, id: Id, which: impl Hash, target: Rect, back: f32) -> Rect {
    #[derive(Clone, Copy)]
    struct Glide {
        which: Id,
        shown: Rect,
        /// De dónde sale, medido desde `target`.
        off: [Vec2; 2],
        push: [Vec2; 2],
        /// Por segundo.
        speed: [Vec2; 2],
        seen: f64,
        at: f64,
        back: f32,
        pass: u64,
    }
    let (which, seconds) = (Id::new(which), time(ctx, Fx::Base, 0.24));
    let rest = Glide { which, shown: target, off: [Vec2::ZERO; 2], push: [Vec2::ZERO; 2], speed: [Vec2::ZERO; 2], seen: 0.0, at: f64::MIN, back: 0.0, pass: 0 };
    let known = ctx.data(|d| d.get_temp::<Glide>(id)).filter(|g| still_there(ctx, g.pass));
    let mut g = known.unwrap_or(rest);
    if g.which != which {
        let off = [g.shown.min - target.min, g.shown.max - target.max];
        let of = |n: usize, d: usize| push(off[n][d], g.speed[n][d] * seconds, back);
        let push = [0, 1].map(|n| Vec2::new(of(n, 0), of(n, 1)));
        g = Glide { which, off, push, at: since(ctx, g.speed != [Vec2::ZERO; 2], g.seen), back, ..g };
    }
    let t = part(ctx, g.at, seconds);
    let mut left = [Vec2::ZERO; 2];
    for (n, d) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
        let (far, speed) = way(t, g.off[n][d], g.push[n][d], g.back);
        (left[n][d], g.speed[n][d]) = (far, speed / seconds.max(1e-3));
    }
    g.shown = Rect::from_min_max(target.min + left[0], target.max + left[1]);
    (g.pass, g.seen) = (ctx.cumulative_pass_nr(), now(ctx));
    ctx.data_mut(|d| d.insert_temp(id, g));
    g.shown
}

/// El ritmo de todo lo que se va: arranca poco a poco. Si no, casi todo pasa en los primeros instantes y parece que
/// desaparece de golpe.
pub fn away(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
