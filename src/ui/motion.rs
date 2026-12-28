//! El movimiento de la interfaz. Todo pasa por `of`: si Windows tiene las animaciones apagadas,
//! o el efecto lo está en Configuración, no se mueve nada.
//!
//! Lo que se mueve es solo el dibujo: dónde se pulsa y qué hace cada cosa cuenta al instante. Solo
//! se vuelve a dibujar mientras algo se mueve.

use std::hash::Hash;
use std::sync::Arc;

use eframe::egui::{self, emath::TSTransform, epaint::ClippedShape, pos2, Color32, Context, Id, LayerId, Mesh, Pos2, Rect, Response, Shape, Stroke, Vec2};

use super::theme;
use crate::core::effects::{Effects, Fx};

/// Cuánto y a qué paso va un efecto encendido.
#[derive(Clone, Copy)]
pub struct Play {
    /// 1.0 = 100 %.
    pub strength: f32,
    /// Por cuánto se multiplica lo que dura.
    pub pace: f32,
}

#[derive(Clone, Copy)]
struct State {
    effects: Effects,
    windows: bool,
}

fn state(ctx: &Context) -> State {
    ctx.data(|d| d.get_temp(Id::new("motion"))).unwrap_or_else(|| State { effects: Effects::default(), windows: windows_on() })
}

/// Windows tiene puestas las animaciones (Accesibilidad > Efectos visuales).
fn windows_on() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{SystemParametersInfoW, SPI_GETCLIENTAREAANIMATION};
    let mut on: i32 = 1;
    // SAFETY: Windows escribe un BOOL (32 bits) en `on`, que vive toda la llamada.
    let read = unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&raw mut on).cast(), 0) };
    read == 0 || on != 0
}

/// Al empezar cada fotograma: lo elegido y lo que diga Windows ahora (puede cambiar con la app
/// abierta).
pub fn begin(ctx: &Context, effects: &Effects) {
    set(ctx, State { effects: *effects, windows: windows_on() });
    // Lo que egui anima por su cuenta (barras, ventanas) sigue la misma regla.
    let own = time(ctx, Fx::Base, 1.0 / 12.0);
    if (ctx.style().animation_time - own).abs() > 1e-4 {
        ctx.all_styles_mut(|s| s.animation_time = own);
    }
    // Lo que se desplaza solo (enseñar una fila que se abre) también.
    let to = of(ctx, Fx::Scroll).map_or(egui::style::ScrollAnimation::none(), |p| {
        egui::style::ScrollAnimation::new(1000.0 / p.pace, egui::Rangef::new(0.1 * p.pace, 0.3 * p.pace))
    });
    if ctx.style().scroll_animation != to {
        ctx.all_styles_mut(|s| s.scroll_animation = to);
    }
    if ctx.data(|d| d.get_temp::<Wheel>(wheel_id())).is_some_and(|w| w.moving()) {
        ctx.request_repaint();
    }
    watch_zoom(ctx);
}

fn set(ctx: &Context, state: State) {
    ctx.data_mut(|d| d.insert_temp(Id::new("motion"), state));
}

pub fn windows_moves(ctx: &Context) -> bool {
    state(ctx).windows
}

/// `None` si ese efecto no se usa.
pub fn of(ctx: &Context, fx: Fx) -> Option<Play> {
    let s = state(ctx);
    let e = s.effects.get(fx);
    (s.windows && e.on).then(|| Play { strength: f32::from(e.strength) / 100.0, pace: 100.0 / f32::from(e.speed.max(1)) })
}

/// Lo que dura algo de `seconds`: 0.0 si no se mueve.
pub fn time(ctx: &Context, fx: Fx, seconds: f32) -> f32 {
    of(ctx, fx).map_or(0.0, |p| p.pace * seconds)
}

/// Cuánto se pasa de largo lo que rebota.
fn back(ctx: &Context) -> f32 {
    of(ctx, Fx::Bounce).map_or(0.0, |p| 0.9 * p.strength)
}

/// Frena al llegar. `back`: cuánto se pasa antes de volver (0.0, nada).
fn curve(t: f32, back: f32) -> f32 {
    let u = t.clamp(0.0, 1.0) - 1.0;
    1.0 + (back + 1.0) * u.powi(3) + back * u.powi(2)
}

/// Qué parte de `seconds` ha pasado desde `at` (0.0 a 1.0). Pide otro dibujo si falta algo.
fn part(ctx: &Context, at: f64, seconds: f32) -> f32 {
    if seconds <= 0.0 {
        return 1.0;
    }
    let part = ((now(ctx) - at) / f64::from(seconds)).clamp(0.0, 1.0) as f32;
    if part < 1.0 {
        ctx.request_repaint();
    }
    part
}

fn now(ctx: &Context) -> f64 {
    ctx.input(|i| i.time)
}

/// Dibujado también en la pasada anterior: si no, acaba de salir.
fn still_there(ctx: &Context, pass: u64) -> bool {
    ctx.cumulative_pass_nr() <= pass + 1
}

/// Lo que falta para llegar y a qué velocidad (por `seconds` completos) en el momento `t` (0.0 a 1.0). `gap`: lo que
/// faltaba al salir; `push`: lo que ya empujaba entonces.
fn way(t: f32, gap: f32, push: f32, back: f32) -> (f32, f32) {
    if t >= 1.0 {
        return (0.0, 0.0);
    }
    let u = t - 1.0;
    let slope = 3.0 * (back + 1.0) * u * u + 2.0 * back * u;
    (gap * (1.0 - curve(t, back)) + push * t * u * u, push * (1.0 - t) * (1.0 - 3.0 * t) - gap * slope)
}

/// Lo que hay que empujar para salir a la velocidad `speed` que ya se llevaba: así, si se cambia de idea a medio
/// camino, se desvía sin tirón. Quieto sale como siempre. Nunca tan rápido que se pase de largo.
fn push(gap: f32, speed: f32, back: f32) -> f32 {
    if speed == 0.0 {
        return 0.0;
    }
    let most = (3.0 + back) * gap.abs();
    let speed = if speed * gap < 0.0 { speed.clamp(-most, most) } else { speed };
    speed + (3.0 + back) * gap
}

/// Desde cuándo cuenta un movimiento nuevo: si ya se movía, desde lo último que se vio (`seen`), para no quedarse
/// quieto un fotograma.
fn since(ctx: &Context, moving: bool, seen: f64) -> f64 {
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
        let (off, back) = ([g.shown.min - target.min, g.shown.max - target.max], back(ctx));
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

// ---------------------------------------------------------------- rueda del ratón

/// Lo que avanza una línea de la rueda, en puntos. Windows trae 3 por giro.
const LINE: f32 = 24.0;

/// Lo que falta por desplazar. Se acerca como un muelle que no se pasa: arranca y frena poco a poco,
/// y varios giros seguidos se suman sin tirones.
#[derive(Clone, Copy, Default)]
struct Wheel {
    left: Vec2,
    speed: Vec2,
    /// Lo avanzado que aún no llega a un píxel.
    spare: Vec2,
    at: f64,
    /// Lo que dura un fotograma en esta pantalla.
    beat: f32,
    /// Rueda o panel táctil que ya manda pasos pequeños: basta con suavizarlos un poco.
    fine: bool,
    modifiers: egui::Modifiers,
}

impl Wheel {
    fn moving(&self) -> bool {
        self.left != Vec2::ZERO
    }

    fn stop(&mut self) {
        (self.left, self.speed, self.spare) = (Vec2::ZERO, Vec2::ZERO, Vec2::ZERO);
    }

    fn add(&mut self, delta: Vec2) {
        for d in 0..2 {
            // Al cambiar de sentido se obedece ya, sin acabar lo de antes.
            if self.left[d] * delta[d] < 0.0 {
                (self.left[d], self.speed[d], self.spare[d]) = (0.0, 0.0, 0.0);
            }
            self.left[d] += delta[d];
        }
    }

    /// Lo que toca avanzar en `dt` segundos. `rate`: cuánto tira el muelle. Exacto con cualquier `dt`.
    fn step(&mut self, dt: f32, rate: f32) -> Vec2 {
        let mut out = Vec2::ZERO;
        for d in 0..2 {
            let (left, speed) = (self.left[d], self.speed[d]);
            let pull = rate * left - speed;
            let fade = (-rate * dt).exp();
            let next = (left + pull * dt) * fade;
            self.speed[d] = (speed + rate * pull * dt) * fade;
            // Lo último, de una vez: si no, tardaría una eternidad en llegar.
            if next.abs() < 0.4 && self.speed[d].abs() < 30.0 {
                (self.left[d], self.speed[d]) = (0.0, 0.0);
                out[d] = left;
            } else {
                self.left[d] = next;
                out[d] = left - next;
            }
        }
        out
    }

    /// Solo píxeles enteros: egui redondea las letras pero no las líneas, y temblarían entre sí.
    fn whole(&mut self, by: Vec2, pixel: f32) -> Vec2 {
        let all = self.spare + by;
        let out = (all / pixel).round() * pixel;
        self.spare = if self.moving() { all - out } else { Vec2::ZERO };
        out
    }
}

fn wheel_id() -> Id {
    Id::new("wheel")
}

/// Líneas por giro elegidas en Windows. `None`: una pantalla entera.
fn wheel_lines() -> Option<f32> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{SystemParametersInfoW, SPI_GETWHEELSCROLLLINES};
    let mut lines: u32 = 3;
    // SAFETY: Windows escribe un UINT (32 bits) en `lines`, que vive toda la llamada.
    let read = unsafe { SystemParametersInfoW(SPI_GETWHEELSCROLLLINES, 0, (&raw mut lines).cast(), 0) };
    match lines {
        _ if read == 0 => Some(3.0),
        u32::MAX => None,
        n => Some(n.min(100) as f32),
    }
}

/// Antes de cada fotograma: cambia los saltos de la rueda por pasos pequeños. Vale para todo lo que se
/// desplaza, porque actúa sobre lo que recibe egui. Ctrl + rueda se deja como está.
pub fn wheel(ctx: &Context, raw: &mut egui::RawInput) {
    use egui::{Event, MouseWheelUnit};
    let play = of(ctx, Fx::Scroll);
    let mut w = ctx.data(|d| d.get_temp::<Wheel>(wheel_id())).unwrap_or_default();
    let was = w.moving();
    let page = raw.screen_rect.map_or(600.0, |r| r.height()) * 0.8;
    let far = play.map_or(1.0, |p| p.strength);
    raw.events.retain(|event| match event {
        Event::MouseWheel { unit, delta, modifiers } if !(modifiers.ctrl || modifiers.command) => {
            let by = match unit {
                MouseWheelUnit::Line => wheel_lines().map_or(page, |n| n * LINE) * far,
                MouseWheelUnit::Point => far,
                MouseWheelUnit::Page => page,
            };
            w.fine = *unit == MouseWheelUnit::Point || (*unit == MouseWheelUnit::Line && (delta.x.fract() != 0.0 || delta.y.fract() != 0.0));
            w.modifiers = *modifiers;
            w.add(*delta * by);
            false
        }
        // Al pulsar algo, la página se queda quieta: si no, se movería bajo el ratón.
        Event::PointerButton { pressed: true, .. } | Event::Key { pressed: true, .. } => {
            w.stop();
            true
        }
        _ => true,
    });
    if !was && !w.moving() {
        return;
    }
    let time = raw.time.unwrap_or(w.at + 1.0 / 60.0);
    let gone = (time - w.at) as f32;
    if w.beat <= 0.0 {
        w.beat = 1.0 / 60.0;
    }
    // La hora de cada fotograma baila un poco aunque la pantalla vaya a paso fijo.
    let dt = if !was {
        w.beat
    } else if (gone - w.beat).abs() < 0.4 * w.beat {
        w.beat += (gone - w.beat) * 0.1;
        w.beat
    } else {
        if gone > 0.001 && gone < 0.05 {
            w.beat += (gone - w.beat) * 0.3;
        }
        gone.clamp(0.0, 0.05)
    };
    w.at = time;
    let by = match play {
        Some(p) => w.step(dt, if w.fine { 45.0 } else { 20.0 } / p.pace),
        None => {
            let all = w.left;
            w.stop();
            all
        }
    };
    let by = w.whole(by, 1.0 / ctx.pixels_per_point());
    let modifiers = w.modifiers;
    ctx.data_mut(|d| d.insert_temp(wheel_id(), w));
    if by != Vec2::ZERO {
        // egui aplica al momento los pasos de menos de 8 puntos; los demás los suavizaría otra vez.
        let parts = (by.length() / 7.0).ceil();
        for _ in 0..parts as usize {
            raw.events.push(Event::MouseWheel { unit: MouseWheelUnit::Point, delta: by / parts, modifiers });
        }
    }
}

// ---------------------------------------------------------------- mover lo ya dibujado

/// Por dónde va el dibujo de esta capa, para mover después lo que venga.
pub fn mark(ui: &egui::Ui) -> usize {
    ui.ctx().graphics_mut(|g| g.entry(ui.layer_id()).next_idx().0)
}

/// Mueve lo dibujado desde `from`. `limit`: lo que se recorta también se mueve, sin salir de ahí.
pub fn bend(ui: &egui::Ui, from: usize, how: TSTransform, limit: Option<Rect>) {
    if how == TSTransform::IDENTITY {
        return;
    }
    ui.ctx().graphics_mut(|g| {
        let list = g.entry(ui.layer_id());
        for n in from..list.next_idx().0 {
            list.mutate_shape(egui::layers::ShapeIdx(n), |s| {
                s.shape.transform(how);
                if let Some(limit) = limit {
                    s.clip_rect = (how * s.clip_rect).intersect(limit);
                }
            });
        }
    });
}

/// Agranda o encoge sin mover `center`, y luego desplaza.
pub fn scale(center: Pos2, by: f32, shift: Vec2) -> TSTransform {
    TSTransform::new(center.to_vec2() * (1.0 - by) + shift, by)
}

// ---------------------------------------------------------------- luz y onda

/// Distancia desde `at` hasta el borde de un recuadro de esquinas redondas, hacia `dir`.
fn to_edge(rect: Rect, round: f32, at: Pos2, dir: Vec2) -> f32 {
    let side = |d: f32, from: f32, low: f32, high: f32| {
        if d > 1e-6 {
            (high - from) / d
        } else if d < -1e-6 {
            (low - from) / d
        } else {
            f32::INFINITY
        }
    };
    let far = side(dir.x, at.x, rect.left(), rect.right()).min(side(dir.y, at.y, rect.top(), rect.bottom())).max(0.0);
    let end = at + dir * far;
    let hub = rect.shrink(round).clamp(end);
    if (end.x - hub.x).abs() < 1e-3 || (end.y - hub.y).abs() < 1e-3 {
        return far;
    }
    // Sale por una esquina: se corta con su círculo.
    let from = at - hub;
    let b = from.dot(dir);
    let inside = b * b - from.length_sq() + round * round;
    if inside < 0.0 { far } else { (inside.sqrt() - b).clamp(0.0, far) }
}

/// Mancha redonda alrededor de `at`, recortada a un recuadro. `strong`: su fuerza (0.0 a 1.0) según lo lejos
/// que se esté, de 0.0 en el centro a 1.0 en `radius`.
fn blot(rect: Rect, round: f32, at: Pos2, radius: f32, color: Color32, strong: impl Fn(f32) -> f32) -> Shape {
    const RAYS: u32 = 72;
    const RINGS: u32 = 8;
    let at = rect.shrink(1.0).clamp(at);
    let tint = |far: f32| color.gamma_multiply(strong(far).clamp(0.0, 1.0));
    let mut mesh = Mesh::default();
    mesh.colored_vertex(at, tint(0.0));
    for ray in 0..RAYS {
        let dir = Vec2::angled(std::f32::consts::TAU * ray as f32 / RAYS as f32);
        let edge = to_edge(rect, round, at, dir);
        for ring in 1..=RINGS {
            let far = (radius * ring as f32 / RINGS as f32).min(edge);
            mesh.colored_vertex(at + dir * far, tint(far / radius));
        }
    }
    let of = |ray: u32, ring: u32| 1 + (ray % RAYS) * RINGS + ring;
    for ray in 0..RAYS {
        mesh.add_triangle(0, of(ray, 0), of(ray + 1, 0));
        for ring in 1..RINGS {
            let [a, b, c, d] = [of(ray, ring - 1), of(ray + 1, ring - 1), of(ray, ring), of(ray + 1, ring)];
            mesh.add_triangle(a, c, b);
            mesh.add_triangle(b, c, d);
        }
    }
    Shape::mesh(mesh)
}

/// La luz que sigue al ratón dentro de un recuadro. Va entre su fondo y lo que lleva dentro.
pub fn light(ui: &egui::Ui, id: Id, rect: Rect, round: f32) -> Shape {
    const RADIUS: f32 = 175.0;
    let ctx = ui.ctx();
    let Some(play) = of(ctx, Fx::Light) else { return Shape::Noop };
    let id = id.with("light");
    let over = ui.is_enabled() && ui.rect_contains_pointer(rect);
    let shown = ctx.animate_bool_with_time(id, over, 0.25 * play.pace);
    if over {
        if let Some(at) = ctx.pointer_hover_pos() {
            ctx.data_mut(|d| d.insert_temp(id, at));
        }
    }
    let Some(at) = ctx.data(|d| d.get_temp::<Pos2>(id)).filter(|_| shown > 0.0) else { return Shape::Noop };
    let dark = theme::colors().dark;
    let color = if dark { Color32::from_rgb(80, 130, 255) } else { theme::colors().accent };
    let most = if dark { 0.13 } else { 0.1 } * play.strength * shown;
    blot(rect, round, at, RADIUS, color, |far| most * (1.0 - far).powi(2))
}

/// La onda que sale de donde se pulsa.
pub fn wave(ui: &egui::Ui, resp: &Response, rect: Rect, round: f32) {
    let ctx = ui.ctx();
    let Some(play) = of(ctx, Fx::Wave) else { return };
    let id = resp.id.with("wave");
    let (pressed, click, at) = ctx.input(|i| (i.pointer.any_pressed(), i.pointer.any_click(), i.pointer.interact_pos()));
    let start = if resp.is_pointer_button_down_on() && pressed {
        at
    } else {
        // Con el teclado, desde el centro.
        (resp.clicked() && !click).then(|| rect.center())
    };
    if let Some(at) = start {
        // Medida desde la esquina, por si la página se mueve.
        let start = (at - rect.min, now(ctx));
        ctx.data_mut(|d| d.insert_temp(id, start));
    }
    let Some((off, since)) = ctx.data(|d| d.get_temp::<(Vec2, f64)>(id)) else { return };
    let gone = part(ctx, since, 0.42 * play.pace);
    if gone >= 1.0 {
        ctx.data_mut(|d| d.remove::<(Vec2, f64)>(id));
        return;
    }
    let at = rect.min + off;
    let whole = [rect.left_top(), rect.right_top(), rect.left_bottom(), rect.right_bottom()].map(|p| p.distance(at)).into_iter().fold(0.0, f32::max);
    let radius = (whole * 1.15 * curve(gone, 0.0)).max(1.0);
    let (color, most) = if theme::colors().dark { (Color32::WHITE, 0.2) } else { (theme::colors().accent, 0.18) };
    let most = (most * play.strength).min(0.6) * (1.0 - gone);
    ui.painter().add(blot(rect, round, at, radius, color, |far| most * ((1.0 - far) * 6.0).min(1.0)));
}

/// Lo que mide algo mientras se pulsa: se hunde y, al soltarlo, vuelve.
fn pressed(ctx: &Context, resp: &Response) -> f32 {
    let Some(play) = of(ctx, Fx::Bounce) else { return 1.0 };
    let down = resp.is_pointer_button_down_on();
    let (seconds, back) = if down { (0.07, 0.0) } else { (0.24, 1.4 * play.strength) };
    1.0 - 0.03 * play.strength * follow(ctx, resp.id.with("press"), f32::from(u8::from(down)), seconds * play.pace, back)
}

/// Onda y hundimiento de algo que se pulsa, ya dibujado desde `from`.
pub fn touch(ui: &egui::Ui, resp: &Response, from: usize, rect: Rect, round: f32) {
    if !resp.enabled() {
        return;
    }
    wave(ui, resp, rect, round);
    sink(ui, resp, from, rect);
}

/// Solo el hundimiento.
pub fn sink(ui: &egui::Ui, resp: &Response, from: usize, rect: Rect) {
    if resp.enabled() {
        bend(ui, from, scale(rect.center(), pressed(ui.ctx(), resp), Vec2::ZERO), None);
    }
}

/// Cuánto se ilumina algo bajo el ratón o con el teclado encima.
pub fn lit(ctx: &Context, id: Id, on: bool) -> f32 {
    theme::ease_in(ctx, id.with("lit"), on, 0.12)
}

// ---------------------------------------------------------------- botón

/// El botón de la app: el de egui, con los efectos.
#[must_use]
pub struct Button {
    inner: egui::Button<'static>,
    fill: Option<Color32>,
    flat: bool,
}

impl Button {
    pub fn new(text: impl Into<egui::WidgetText>) -> Self {
        Self { inner: egui::Button::new(text), fill: None, flat: false }
    }

    /// Sin forma de botón: solo su texto.
    pub fn flat(self) -> Self {
        Self { inner: self.inner.frame(false), flat: true, ..self }
    }

    pub fn fill(self, color: Color32) -> Self {
        Self { fill: Some(color), ..self }
    }

    pub fn stroke(self, stroke: Stroke) -> Self {
        Self { inner: self.inner.stroke(stroke), ..self }
    }

    pub fn min_size(self, size: Vec2) -> Self {
        Self { inner: self.inner.min_size(size), ..self }
    }

    pub fn wrap(self) -> Self {
        Self { inner: self.inner.wrap(), ..self }
    }
}

impl egui::Widget for Button {
    fn ui(self, ui: &mut egui::Ui) -> Response {
        let c = theme::colors();
        let id = ui.next_auto_id();
        let on = ui.is_enabled() && ui.ctx().read_response(id).is_some_and(|r| r.hovered() || r.has_focus());
        let lit = lit(ui.ctx(), id, on);
        let button = if self.flat {
            self.inner
        } else {
            let fill = self.fill.map_or_else(|| theme::mix(c.control, c.control_hover, lit), |f| c.pointed(f, lit));
            self.inner.fill(fill)
        };
        let from = mark(ui);
        let resp = ui.add(button);
        if self.flat {
            sink(ui, &resp, from, resp.rect);
        } else {
            touch(ui, &resp, from, resp.rect, theme::RADIUS);
        }
        resp
    }
}

// ---------------------------------------------------------------- páginas y pasos

/// Dibuja una página que se acerca al cambiar de `index`: de abajo si se baja en el menú, de arriba
/// si se sube. Sin ese efecto, aparece poco a poco.
pub fn turn<R>(ui: &mut egui::Ui, id: impl Hash, index: usize, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let ctx = ui.ctx().clone();
    let Some(play) = of(&ctx, Fx::Page) else {
        theme::appear(ui, id, index);
        return add(ui);
    };
    let id = Id::new(("turn", id));
    let (seen, from, at) = ctx.data(|d| d.get_temp::<(usize, f32, f64)>(id)).unwrap_or((index, 1.0, f64::MIN));
    let (from, at) = if seen == index {
        (from, at)
    } else {
        let far = 0.05 * play.strength;
        (if index > seen { 1.0 - far } else { 1.0 + far }, now(&ctx))
    };
    ctx.data_mut(|d| d.insert_temp(id, (index, from, at)));
    let gone = curve(part(&ctx, at, 0.2 * play.pace), 0.0);
    if gone >= 1.0 {
        return add(ui);
    }
    ui.multiply_opacity(egui::lerp(0.1..=1.0, gone));
    let (start, view) = (mark(ui), ui.clip_rect());
    let out = add(ui);
    bend(ui, start, scale(view.center(), egui::lerp(from..=1.0, gone), Vec2::ZERO), Some(view));
    out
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

// ---------------------------------------------------------------- ventanas

/// Una ventana que se cerró, mientras se va.
#[derive(Clone)]
struct Ghost {
    shapes: Arc<Vec<ClippedShape>>,
    center: Pos2,
    at: f64,
    pass: u64,
}

/// Cómo está una ventana que lleva abierta la parte `open` (1.0, del todo).
pub fn window_pose(center: Pos2, open: f32, strength: f32) -> TSTransform {
    let left = 1.0 - open;
    scale(center, 1.0 - 0.2 * strength * left, Vec2::new(0.0, 14.0 * strength * left))
}

/// Tras dibujar algo que flota: crece al salir. `closing`: es la última vez que se dibuja.
pub fn window(ctx: &Context, id: Id, layer: LayerId, rect: Rect, closing: bool) {
    let Some(play) = of(ctx, Fx::Window) else { return };
    let id = id.with("window");
    let pass = ctx.cumulative_pass_nr();
    let known = ctx.data(|d| d.get_temp::<(f64, u64)>(id)).filter(|k| still_there(ctx, k.1));
    let since = known.map_or_else(|| now(ctx), |k| k.0);
    let open = curve(part(ctx, since, 0.24 * play.pace), back(ctx));
    ctx.transform_layer_shapes(layer, window_pose(rect.center(), open, play.strength));
    if closing {
        ctx.data_mut(|d| d.remove::<(f64, u64)>(id));
        let shapes = ctx.graphics(|g| g.get(layer).map(|l| l.all_entries().cloned().collect::<Vec<_>>())).unwrap_or_default();
        let ghost = Ghost { shapes: Arc::new(shapes), center: rect.center(), at: now(ctx), pass };
        ctx.data_mut(|d| d.get_temp_mut_or_default::<Vec<Ghost>>(Id::new("ghosts")).push(ghost));
        ctx.request_repaint();
    } else {
        ctx.data_mut(|d| d.insert_temp(id, (since, pass)));
    }
}

fn ghost_layer() -> LayerId {
    LayerId::new(egui::Order::Foreground, Id::new("ghosts"))
}

/// Las ventanas que se están yendo.
fn ghosts(ctx: &Context) {
    let id = Id::new("ghosts");
    let mut all = ctx.data(|d| d.get_temp::<Vec<Ghost>>(id)).unwrap_or_default();
    if all.is_empty() {
        return;
    }
    let play = of(ctx, Fx::Window);
    all.retain(|g| {
        let Some(play) = play else { return false };
        let gone = part(ctx, g.at, 0.16 * play.pace);
        // En la pasada en que se cierra aún se dibuja la de verdad.
        if g.pass != ctx.cumulative_pass_nr() && gone < 1.0 {
            let how = window_pose(g.center, 1.0 - gone, play.strength);
            let mut painter = ctx.layer_painter(ghost_layer());
            painter.set_opacity(1.0 - gone);
            for s in g.shapes.iter() {
                let mut shape = s.shape.clone();
                shape.transform(how);
                painter.set_clip_rect(how * s.clip_rect);
                painter.add(shape);
            }
        }
        gone < 1.0
    });
    ctx.data_mut(|d| d.insert_temp(id, all));
}

// ---------------------------------------------------------------- filas que se quitan

/// Una fila tal como se vio la última vez.
#[derive(Clone)]
struct Line {
    key: Id,
    rect: Rect,
    shapes: Arc<Vec<egui::epaint::ClippedShape>>,
}

/// Una que ya no está: su hueco se encoge donde estaba.
#[derive(Clone)]
struct Left {
    line: Line,
    /// La que tenía encima.
    after: Option<Id>,
    at: f64,
}

#[derive(Clone)]
struct Lines {
    epoch: Id,
    pass: u64,
    lines: Vec<Line>,
    left: Vec<Left>,
}

/// Una lista cuyas filas, al quitarlas, se encogen mientras las demás suben.
pub struct Leaving {
    id: Id,
    /// `None`: sin animaciones.
    now: Option<Lines>,
    last: Option<Id>,
}

/// Empieza a dibujar la lista `id`, que ahora tiene `keys`. `epoch`: si cambia (otro filtro, otro orden),
/// lo que falta no se quitó, y no se anima.
pub fn leaving(ctx: &Context, id: impl Hash, epoch: impl Hash, keys: &[Id]) -> Leaving {
    let (id, epoch) = (Id::new(("leaving", id)), Id::new(epoch));
    if of(ctx, Fx::Base).is_none() {
        ctx.data_mut(|d| d.remove::<Lines>(id));
        return Leaving { id, now: None, last: None };
    }
    let before = ctx.data(|d| d.get_temp::<Lines>(id)).filter(|k| k.epoch == epoch && still_there(ctx, k.pass));
    let mut left = Vec::new();
    if let Some(before) = before {
        left = before.left;
        // Si volvió, ya no se está yendo.
        left.retain(|l| !keys.contains(&l.line.key));
        let at = now(ctx);
        let mut after = None;
        for line in before.lines {
            if keys.contains(&line.key) {
                after = Some(line.key);
            } else {
                left.push(Left { line, after, at });
            }
        }
        // Si se va también la de encima, sube al principio.
        for l in &mut left {
            l.after = l.after.filter(|a| keys.contains(a));
        }
    }
    Leaving { id, now: Some(Lines { epoch, pass: ctx.cumulative_pass_nr(), lines: Vec::new(), left }), last: None }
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
        let (from, top) = (mark(ui), ui.cursor().top());
        let out = add(ui);
        self.last = Some(key);
        if let Some(now) = &mut self.now {
            let rect = Rect::from_x_y_ranges(ui.max_rect().x_range(), top..=(ui.cursor().top() - ui.spacing().item_spacing.y).max(top));
            // De lo que no se ve basta con el alto.
            let seen = rect.intersects(ui.clip_rect());
            let shapes = ui.ctx().graphics(|g| g.get(ui.layer_id()).filter(|_| seen).map(|l| l.all_entries().skip(from).cloned().collect::<Vec<_>>()));
            now.lines.push(Line { key, rect, shapes: Arc::new(shapes.unwrap_or_default()) });
        }
        out
    }

    /// Las que se están yendo justo aquí.
    fn shrink(&mut self, ui: &mut egui::Ui) {
        let Some(now) = &mut self.now else { return };
        let pace = time(ui.ctx(), Fx::Base, 0.22);
        let last = self.last;
        now.left.retain(|l| {
            if l.after != last {
                return true;
            }
            let gone = curve(part(ui.ctx(), l.at, pace), 0.0);
            if gone >= 1.0 {
                return false;
            }
            let at = ui.cursor().min;
            let gap = ui.spacing().item_spacing.y * gone;
            let height = l.line.rect.height() * (1.0 - gone);
            let area = Rect::from_min_size(at, Vec2::new(l.line.rect.width(), height));
            let how = TSTransform::from_translation(at - l.line.rect.min);
            let mut painter = ui.painter().clone();
            painter.set_opacity(1.0 - gone);
            for s in l.line.shapes.iter() {
                let mut shape = s.shape.clone();
                shape.transform(how);
                painter.set_clip_rect((how * s.clip_rect).intersect(area.expand2(Vec2::new(2.0, 0.0))).intersect(ui.clip_rect()));
                painter.add(shape);
            }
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

// ---------------------------------------------------------------- tamaño de la interfaz

/// El tamaño de antes frente al de ahora, y cuándo cambió. El tamaño cambia de una vez (cada uno
/// necesita sus letras); lo que va poco a poco es el dibujo.
#[derive(Clone, Copy)]
struct Resize {
    zoom: f32,
    from: f32,
    at: f64,
}

fn watch_zoom(ctx: &Context) {
    let id = Id::new("resize");
    let zoom = ctx.zoom_factor();
    let known = ctx.data(|d| d.get_temp::<Resize>(id)).unwrap_or(Resize { zoom, from: 1.0, at: f64::MIN });
    let new = if (known.zoom - zoom).abs() < 1e-4 {
        known
    } else {
        // Si aún se movía, sigue desde donde iba.
        let from = (resize_now(ctx, known) * known.zoom / zoom).clamp(0.6, 1.6);
        let strength = of(ctx, Fx::Zoom).map_or(0.0, |p| p.strength.min(1.0));
        Resize { zoom, from: egui::lerp(1.0..=from, strength), at: now(ctx) }
    };
    ctx.data_mut(|d| d.insert_temp(id, new));
}

fn resize_now(ctx: &Context, r: Resize) -> f32 {
    let gone = curve(part(ctx, r.at, time(ctx, Fx::Zoom, 0.2)), 0.0);
    egui::lerp(r.from..=1.0, gone)
}

/// Al terminar cada fotograma, con todo dibujado.
pub fn finish(ctx: &Context) {
    ghosts(ctx);
    let Some(r) = ctx.data(|d| d.get_temp::<Resize>(Id::new("resize"))) else { return };
    let by = resize_now(ctx, r);
    if (by - 1.0).abs() < 1e-4 {
        return;
    }
    let mut layers: Vec<LayerId> = ctx.memory(|m| m.layer_ids().collect());
    for own in [LayerId::background(), ghost_layer()] {
        if !layers.contains(&own) {
            layers.push(own);
        }
    }
    let screen = ctx.screen_rect();
    let how = scale(pos2(screen.center().x, screen.center().y), by, Vec2::ZERO);
    for layer in layers {
        ctx.transform_layer_shapes(layer, how);
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::core::effects::Preset;

    /// Pone unos efectos como si Windows tuviera, o no, las animaciones.
    pub fn pretend(ctx: &Context, preset: Preset, windows: bool) {
        set(ctx, State { effects: preset.effects(), windows });
    }

    fn at(ctx: &Context, time: f64, add: impl FnMut(&Context)) {
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(600.0, 400.0));
        let _ = ctx.run(egui::RawInput { screen_rect: Some(screen), time: Some(time), ..Default::default() }, add);
    }

    #[test]
    fn nothing_moves_if_windows_says_so_and_settings_survive() {
        let ctx = Context::default();
        pretend(&ctx, Preset::Lively, false);
        for fx in Fx::ALL {
            assert!(of(&ctx, fx).is_none() && time(&ctx, fx, 1.0) == 0.0);
        }
        assert_eq!(state(&ctx).effects, Preset::Lively.effects());
        pretend(&ctx, Preset::Lively, true);
        assert!(Fx::ALL.iter().all(|fx| of(&ctx, *fx).is_some()));
    }

    /// Dónde sale la fila 3 en cada fotograma, de 0,05 s, tras quitar la 1 y la 2.
    fn after_removing(ctx: &Context) -> Vec<f32> {
        let mut out = Vec::new();
        for n in 0..12 {
            let keys: Vec<u8> = if n < 2 { vec![0, 1, 2, 3] } else { vec![0, 3] };
            at(ctx, 1.0 + n as f64 * 0.05, |ctx| {
                egui::CentralPanel::default().frame(egui::Frame::none()).show(ctx, |ui| {
                    ui.spacing_mut().item_spacing.y = 4.0;
                    let mut rows = leaving(ctx, "prueba", 0, &keys.iter().map(Id::new).collect::<Vec<_>>());
                    for k in &keys {
                        rows.row(ui, Id::new(k), |ui| {
                            let r = ui.allocate_space(Vec2::new(100.0, 36.0)).1;
                            ui.painter().rect_filled(r, 0.0, Color32::WHITE);
                            if *k == 3 {
                                out.push(r.top());
                            }
                        });
                    }
                    rows.end(ui);
                });
            });
        }
        out
    }

    #[test]
    fn a_removed_row_shrinks_and_the_others_go_up() {
        let ctx = Context::default();
        pretend(&ctx, Preset::Balanced, true);
        let tops = after_removing(&ctx);
        assert_eq!((tops[1], tops[2]), (120.0, 120.0), "no salta: {tops:?}");
        assert!(tops[2..].windows(2).all(|w| w[1] <= w[0]) && tops[3] < 119.0 && tops[3] > 41.0, "{tops:?}");
        assert_eq!(*tops.last().unwrap(), 40.0, "sin dejar hueco");
        // Sin animaciones, de una vez.
        let ctx = Context::default();
        pretend(&ctx, Preset::Balanced, false);
        assert_eq!(after_removing(&ctx)[2], 40.0);
    }

    /// Lo que avanza la página en cada fotograma tras un giro de rueda.
    fn wheel_steps(ctx: &Context, frames: usize, more: impl Fn(usize) -> Vec<egui::Event>) -> Vec<f32> {
        (0..frames).map(|n| {
            let mut raw = egui::RawInput { time: Some(10.0 + n as f64 / 60.0), events: more(n), ..Default::default() };
            wheel(ctx, &mut raw);
            raw.events.iter().map(|e| match e {
                egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta, .. } => {
                    assert!(delta.length() < 8.0, "egui lo suavizaría otra vez");
                    delta.y
                }
                _ => 0.0,
            }).sum()
        }).collect()
    }

    fn notch(y: f32) -> egui::Event {
        egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Line, delta: Vec2::new(0.0, y), modifiers: Default::default() }
    }

    #[test]
    fn the_wheel_starts_and_ends_softly_and_goes_all_the_way() {
        let ctx = Context::default();
        let full = wheel_lines().map_or(480.0, |n| n * LINE);
        pretend(&ctx, Preset::Balanced, true);
        let steps = wheel_steps(&ctx, 60, |n| if n == 0 { vec![notch(-1.0)] } else { vec![] });
        assert!((steps.iter().sum::<f32>() + full).abs() < 1.01, "{steps:?}");
        assert!(steps.iter().all(|s| *s <= 0.0), "no vuelve atrás: {steps:?}");
        let most = steps.iter().fold(0.0_f32, |m, s| m.max(-s));
        assert!(-steps[0] < most && most < 0.3 * full, "sin golpe al arrancar: {steps:?}");
        assert!(steps[30..].iter().all(|s| *s == 0.0), "llega en medio segundo: {steps:?}");
        // Con Windows sin animaciones: lo mismo, de una vez.
        let ctx = Context::default();
        pretend(&ctx, Preset::Balanced, false);
        let steps = wheel_steps(&ctx, 3, |n| if n == 0 { vec![notch(-1.0)] } else { vec![] });
        assert!((steps[0] + full).abs() < 1.01 && steps[1] == 0.0, "{steps:?}");
    }

    #[test]
    fn the_wheel_obeys_a_turn_back_and_a_click() {
        let ctx = Context::default();
        pretend(&ctx, Preset::Balanced, true);
        let steps = wheel_steps(&ctx, 12, |n| match n { 0..3 => vec![notch(-1.0)], 5 => vec![notch(1.0)], _ => vec![] });
        assert!(steps[4] < 0.0 && steps[5..].iter().all(|s| *s >= 0.0), "{steps:?}");
        let click = egui::Event::PointerButton { pos: Pos2::ZERO, button: egui::PointerButton::Primary, pressed: true, modifiers: Default::default() };
        let ctx = Context::default();
        pretend(&ctx, Preset::Balanced, true);
        let steps = wheel_steps(&ctx, 12, |n| match n { 0 => vec![notch(-1.0)], 5 => vec![click.clone()], _ => vec![] });
        assert!(steps[4] < 0.0 && steps[5..].iter().all(|s| *s == 0.0), "{steps:?}");
    }

    #[test]
    fn curves_start_and_end_in_place_and_only_bounce_goes_past() {
        for back in [0.0, 0.9, 1.8] {
            assert!(curve(0.0, back).abs() < 1e-5 && (curve(1.0, back) - 1.0).abs() < 1e-5);
            let most = (0..=100).map(|n| curve(n as f32 / 100.0, back)).fold(0.0, f32::max);
            assert_eq!(most > 1.001, back > 0.0, "{back}: {most}");
            assert!(most < 1.12);
        }
    }

    /// Lo que se ve cada centésima de segundo. `target`: a dónde va en cada una.
    fn trail(preset: Preset, windows: bool, count: usize, mut show: impl FnMut(&Context, usize) -> f32) -> Vec<f32> {
        let ctx = Context::default();
        pretend(&ctx, preset, windows);
        let mut out = Vec::new();
        for n in 0..count {
            let mut seen = 0.0;
            at(&ctx, 1.0 + n as f64 * 0.01, |ctx| seen = show(ctx, n));
            out.push(seen);
        }
        out
    }

    /// Lo más que cambia la velocidad entre dos pasos, desde `from`.
    fn jolt(seen: &[f32], from: usize) -> f32 {
        let steps: Vec<f32> = seen.windows(2).map(|w| w[1] - w[0]).collect();
        steps[from..].windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max)
    }

    #[test]
    fn a_change_of_mind_turns_without_a_jolt() {
        let id = Id::new("prueba");
        // Sale hacia 1.0 y a medio camino vuelve a 0.0.
        let turn = trail(Preset::Balanced, true, 60, |ctx, n| follow(ctx, id, if (2..8).contains(&n) { 1.0 } else { 0.0 }, 0.24, 0.0));
        assert!(turn[8] > turn[7], "todavía sigue un poco: {turn:?}");
        assert!(turn.iter().all(|x| (-1e-3..=1.0).contains(x)) && turn[59] == 0.0, "{turn:?}");
        assert!(jolt(&turn, 4) < 0.03, "{turn:?}");
        let open = trail(Preset::Balanced, true, 60, |ctx, n| soft(ctx, id, (2..12).contains(&n), 0.18));
        assert!(open.iter().all(|x| (0.0..=1.0).contains(x)) && open[59] == 0.0, "{open:?}");
        // Darse la vuelta de golpe serían 0.17.
        assert!(jolt(&open, 2) < 0.05, "{open:?}");
        // Sin arrepentirse, como siempre: suave al salir y al llegar, y acaba justo.
        let whole = trail(Preset::Balanced, true, 40, |ctx, n| soft(ctx, id, n >= 2, 0.18));
        assert!((whole[11] - 0.5).abs() < 0.01 && whole[39] == 1.0, "{whole:?}");
        // Sin animaciones, de una vez.
        let still = trail(Preset::Balanced, false, 4, |ctx, n| soft(ctx, id, n >= 2, time(ctx, Fx::Base, 0.18)));
        assert_eq!(still, [0.0, 0.0, 1.0, 1.0]);
    }

    #[test]
    fn the_bar_advances_every_frame_and_never_ahead_of_the_work() {
        let id = Id::new("barra");
        // La cuenta sube una vez cada décima; al final se queda en el 60 %.
        let done = |n: usize| (n / 10).min(6) as f32 / 10.0;
        let seen = trail(Preset::Balanced, true, 200, |ctx, n| flow(ctx, id, done(n)));
        assert!(seen.iter().enumerate().all(|(n, x)| *x <= done(n)), "{seen:?}");
        assert!(seen[12..60].windows(2).all(|w| w[1] > w[0] && w[1] - w[0] < 0.03), "{seen:?}");
        assert_eq!(seen[199], 0.6);
        // Otro trabajo empieza en su sitio, y sin animaciones va a la par.
        let again = trail(Preset::Balanced, true, 3, |ctx, n| flow(ctx, id, [0.9, 0.1, 0.1][n]));
        assert_eq!(again, [0.9, 0.1, 0.1]);
        let still = trail(Preset::Balanced, false, 60, |ctx, n| flow(ctx, id, done(n)));
        assert!(still.iter().enumerate().all(|(n, x)| *x == done(n)));
    }

    #[test]
    fn the_selection_slides_but_never_lags_behind_the_page() {
        let ctx = Context::default();
        pretend(&ctx, Preset::Calm, true);
        let id = Id::new("prueba");
        let spot = |x: f32, y: f32| Rect::from_min_size(pos2(x, y), Vec2::splat(20.0));
        let step = |time, which: u8, target| {
            let mut shown = Rect::NOTHING;
            at(&ctx, time, |ctx| shown = glide(ctx, id, which, target));
            shown
        };
        assert_eq!(step(0.0, 0, spot(0.0, 0.0)), spot(0.0, 0.0));
        assert_eq!(step(0.1, 0, spot(0.0, 50.0)), spot(0.0, 50.0), "la página se desplazó");
        assert_eq!(step(0.2, 1, spot(100.0, 50.0)), spot(0.0, 50.0), "sale de donde estaba");
        let going = step(0.25, 1, spot(100.0, 50.0)).left();
        assert!(going > 0.0 && going < 100.0, "{going}");
        assert_eq!(step(2.0, 1, spot(100.0, 50.0)), spot(100.0, 50.0));
        pretend(&ctx, Preset::Off, true);
        assert_eq!(step(2.1, 0, spot(0.0, 50.0)), spot(0.0, 50.0), "apagado, al instante");
    }

    #[test]
    fn light_and_wave_stay_inside_round_corners() {
        let rect = Rect::from_min_size(pos2(10.0, 10.0), Vec2::new(200.0, 80.0));
        for at in [rect.center(), rect.min, rect.max, pos2(12.0, 60.0)] {
            let Shape::Mesh(m) = blot(rect, 12.0, at, 500.0, Color32::WHITE, |_| 1.0) else { panic!() };
            for v in &m.vertices {
                assert!(rect.expand(0.1).contains(v.pos), "{at:?} -> {:?}", v.pos);
                let hub = rect.shrink(12.0).clamp(v.pos);
                // El centro de la mancha puede caer en la propia esquina.
                assert!(v.pos.distance(hub) < 12.2 || v.pos.distance(rect.shrink(1.0).clamp(at)) < 6.0, "{at:?} -> {:?}", v.pos);
            }
        }
    }

    #[test]
    fn changing_size_ends_exactly_in_place() {
        let ctx = Context::default();
        let run = |time| {
            let mut by = 0.0;
            at(&ctx, time, |ctx| {
                watch_zoom(ctx);
                by = resize_now(ctx, ctx.data(|d| d.get_temp(Id::new("resize"))).unwrap());
                finish(ctx);
            });
            by
        };
        pretend(&ctx, Preset::Balanced, true);
        assert_eq!(run(0.0), 1.0);
        ctx.set_zoom_factor(1.25);
        assert!((run(1.0) - 0.8).abs() < 0.01, "empieza viéndose como antes");
        assert_eq!(run(2.0), 1.0);
    }
}
