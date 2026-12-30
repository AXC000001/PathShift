//! La hora de las animaciones y qué parte de cada una ha pasado.

use std::time::Instant;

use eframe::egui::{Context, Id};

/// Qué parte de `seconds` ha pasado desde `at` (0.0 a 1.0). Pide otro dibujo si falta algo.
pub(super) fn part(ctx: &Context, at: f64, seconds: f32) -> f32 {
    if seconds <= 0.0 {
        return 1.0;
    }
    let part = ((now(ctx) - at) / f64::from(seconds)).clamp(0.0, 1.0) as f32;
    if part < 1.0 {
        ctx.request_repaint();
    }
    part
}

/// La hora de las animaciones. No es la de verdad: tras un atasco (un disco que despierta, Windows ocupado) avanza
/// solo un poco, y lo que se movía sigue desde donde iba en vez de aparecer ya terminado.
#[derive(Clone, Copy)]
struct Clock {
    last: Instant,
    time: f64,
}

/// Lo más que avanza de un fotograma a otro, en segundos.
pub(super) const STEP: f64 = 0.04;

/// Al empezar cada fotograma de cualquier ventana.
pub fn tick(ctx: &Context) {
    tick_at(ctx, Instant::now());
}

pub(super) fn tick_at(ctx: &Context, real: Instant) {
    let id = Id::new("motion clock");
    let old = ctx.data(|d| d.get_temp::<Clock>(id)).unwrap_or(Clock { last: real, time: 0.0 });
    let time = old.time + real.saturating_duration_since(old.last).as_secs_f64().min(STEP);
    ctx.data_mut(|d| d.insert_temp(id, Clock { last: real, time }));
}

pub fn now(ctx: &Context) -> f64 {
    ctx.data(|d| d.get_temp::<Clock>(Id::new("motion clock"))).map_or_else(|| ctx.input(|i| i.time), |c| c.time)
}

/// Dibujado también en la pasada anterior: si no, acaba de salir.
pub(super) fn still_there(ctx: &Context, pass: u64) -> bool {
    ctx.cumulative_pass_nr() <= pass + 1
}
