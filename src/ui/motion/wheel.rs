//! La rueda del ratón: cambia sus saltos por pasos pequeños.

use eframe::egui::{self, Context, Id, Vec2};

use crate::core::effects::Fx;
use super::of;

/// Lo que avanza una línea de la rueda, en puntos. Windows trae 3 por giro.
pub(super) const LINE: f32 = 24.0;

/// Lo que falta por desplazar. Se acerca como un muelle que no se pasa: arranca y frena poco a poco,
/// y varios giros seguidos se suman sin tirones.
#[derive(Clone, Copy, Default)]
pub(super) struct Wheel {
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
    pub(super) fn moving(&self) -> bool {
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

pub(super) fn wheel_id() -> Id {
    Id::new("wheel")
}

/// Líneas por giro elegidas en Windows. `None`: una pantalla entera.
pub(super) fn wheel_lines() -> Option<f32> {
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
