//! El movimiento de la interfaz. Todo pasa por `of`: si Windows tiene las animaciones apagadas,
//! o el efecto lo está en Configuración, no se mueve nada.
//!
//! Lo que se mueve es solo el dibujo: dónde se pulsa y qué hace cada cosa cuenta al instante. Solo
//! se vuelve a dibujar mientras algo se mueve.

mod clock;
mod drawn;
mod floating;
mod follow;
mod lines;
mod page;
mod press;
mod swap;
mod wheel;
mod whole;
#[cfg(test)]
pub mod tests;

use eframe::egui::{self, Context, Id};

use crate::core::effects::{Effects, Fx};

pub use clock::{now, tick};
pub use drawn::{bend, mark, scale};
pub use floating::{band, list, list_times, toward, window, window_pose};
pub use follow::{away, cross, curve, flow, follow, glide, soft, spring};
pub use lines::{keep_lines, leaving};
pub use page::{arrow_left, by_arrow, by_list, cascade, turn};
pub use press::{Button, light, lit, sink, touch};
pub use swap::swap;
pub use wheel::wheel;
use wheel::{Wheel, wheel_id};
pub use whole::finish;
use whole::watch_zoom;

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
    // Las pruebas no dependen de la PC: en los servidores de GitHub están apagadas. Lo contrario se prueba con `pretend`.
    if cfg!(test) {
        return true;
    }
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
    if ctx.input(|i| i.pointer.any_pressed()) {
        if let Some(pos) = ctx.input(|i| i.pointer.interact_pos()) {
            let seen = (pos, ctx.input(|i| i.time));
            ctx.data_mut(|d| d.insert_temp(Id::new("pressed_at"), seen));
        }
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
