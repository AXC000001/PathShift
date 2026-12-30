//! Ventanas y listas que se abren desde lo pulsado y se cierran por donde vinieron.

use std::sync::Arc;

use eframe::egui::{self, Context, Id, LayerId, Pos2, Rect, Shape, Vec2};
use eframe::egui::emath::TSTransform;
use eframe::egui::epaint::ClippedShape;

use crate::core::effects::Fx;
use super::{of, time};
use super::clock::{now, part, still_there};
use super::drawn::scale;
use super::follow::{away, back, curve};

/// Hacia dónde queda, desde `center`, lo que se acaba de pulsar: de ahí sale lo que se abre. Si no se pulsó nada
/// (con el teclado, o sale solo), un poco de abajo.
pub(super) fn origin(ctx: &Context, center: Pos2) -> Vec2 {
    let pressed = ctx.data(|d| d.get_temp::<(Pos2, f64)>(Id::new("pressed_at"))).filter(|p| ctx.input(|i| i.time) - p.1 < 1.0);
    pressed.map_or(Vec2::new(0.0, 14.0), |p| toward(center, p.0))
}

/// Lo que se aparta de `center` algo que sale de `from`: una parte del camino, que la vista ya entiende el resto.
pub fn toward(center: Pos2, from: Pos2) -> Vec2 {
    const FAR: f32 = 70.0;
    let way = (from - center) * 0.25;
    way * (FAR / way.length().max(FAR))
}

/// Una ventana que se cerró, mientras se va.
#[derive(Clone)]
struct Ghost {
    shapes: Arc<Vec<ClippedShape>>,
    way: Way,
    at: f64,
    pass: u64,
}

/// Por dónde se va lo que se cierra: por donde vino.
#[derive(Clone, Copy)]
enum Way {
    /// Una ventana, hacia donde se pulsó (`toward`).
    Window { center: Pos2, toward: Vec2 },
    /// Una lista, que se recoge de `rect` a `row` mientras lo de dentro baja `slide`.
    List { rect: Rect, row: Rect, slide: f32 },
}

/// Cómo está una ventana que lleva abierta la parte `open` (1.0, del todo) y sale de `toward`.
pub fn window_pose(center: Pos2, open: f32, strength: f32, toward: Vec2) -> TSTransform {
    let left = 1.0 - open;
    scale(center, 1.0 - 0.2 * strength * left, toward * (strength * left))
}

/// Tras dibujar una ventana: crece desde lo que se pulsó para abrirla. `closing`: es la última vez que se dibuja.
pub fn window(ctx: &Context, id: Id, layer: LayerId, rect: Rect, closing: bool) {
    let Some(play) = of(ctx, Fx::Window) else { return };
    let id = id.with("window");
    let pass = ctx.cumulative_pass_nr();
    let known = ctx.data(|d| d.get_temp::<(f64, u64, Vec2)>(id)).filter(|k| still_there(ctx, k.1));
    let (since, _, toward) = known.unwrap_or_else(|| (now(ctx), pass, origin(ctx, rect.center())));
    let open = curve(part(ctx, since, 0.24 * play.pace), back(ctx));
    ctx.transform_layer_shapes(layer, window_pose(rect.center(), open, play.strength, toward));
    if closing {
        ctx.data_mut(|d| d.remove::<(f64, u64, Vec2)>(id));
        leave(ctx, layer, Way::Window { center: rect.center(), toward });
    } else {
        ctx.data_mut(|d| d.insert_temp(id, (since, pass, toward)));
    }
}

/// Lo que hay en `layer` se queda mientras se va.
fn leave(ctx: &Context, layer: LayerId, way: Way) {
    let shapes = ctx.graphics(|g| g.get(layer).map(|l| l.all_entries().cloned().collect::<Vec<_>>())).unwrap_or_default();
    let ghost = Ghost { shapes: Arc::new(shapes), way, at: now(ctx), pass: ctx.cumulative_pass_nr() };
    ctx.data_mut(|d| d.get_temp_mut_or_default::<Vec<Ghost>>(Id::new("ghosts")).push(ghost));
    ctx.request_repaint();
}

/// Lo que tarda una lista en abrirse y en recogerse. 0.0: no se mueve.
pub fn list_times(ctx: &Context) -> (f32, f32) {
    (time(ctx, Fx::Window, 0.19), time(ctx, Fx::Window, 0.2))
}

/// El trozo a la vista de una lista que va de `from` a `to`: `t`, la parte del tiempo que ha pasado. Solo cambia por
/// arriba y por abajo. Al abrirse sale rápido; al recogerse (`closing`), con el ritmo de lo que se va.
pub fn band(from: Rect, to: Rect, t: f32, closing: bool) -> Rect {
    let gone = if closing { away(t) } else { curve(t.clamp(0.0, 1.0), 0.0) };
    Rect::from_x_y_ranges(to.x_range(), egui::lerp(from.top()..=to.top(), gone)..=egui::lerp(from.bottom()..=to.bottom(), gone))
}

/// Deja a la vista solo `band` de una lista dibujada en `rect`: su recuadro se encoge y lo demás baja `slide` y se recorta.
fn cut(s: &mut ClippedShape, rect: Rect, band: Rect, slide: f32) {
    match &mut s.shape {
        Shape::Rect(r) if r.rect == rect => r.rect = band,
        shape => {
            shape.translate(Vec2::new(0.0, slide));
            s.clip_rect = s.clip_rect.intersect(band.shrink(1.0));
        }
    }
}

/// Tras dibujar una lista en `rect`: se expande desde `row` hacia arriba y hacia abajo. `closing`: es la última vez que
/// se dibuja, y se recoge ahí mismo mientras lo de dentro baja eso (así la recién elegida acaba en el sitio de `row`).
pub fn list(ctx: &Context, id: Id, layer: LayerId, rect: Rect, row: Rect, closing: Option<f32>) {
    let (opens, closes) = list_times(ctx);
    if opens <= 0.0 {
        return;
    }
    let id = id.with("unrolled");
    let known = ctx.data(|d| d.get_temp::<(f64, u64)>(id)).filter(|k| still_there(ctx, k.1));
    let since = known.map_or_else(|| now(ctx), |k| k.0);
    if let Some(slide) = closing.filter(|_| closes > 0.0) {
        ctx.data_mut(|d| d.remove::<(f64, u64)>(id));
        leave(ctx, layer, Way::List { rect, row, slide });
        return;
    }
    let t = part(ctx, since, opens);
    if t < 1.0 {
        let band = band(row, rect, t, false);
        ctx.graphics_mut(|g| {
            let all = g.entry(layer);
            for n in 0..all.next_idx().0 {
                all.mutate_shape(egui::layers::ShapeIdx(n), |s| cut(s, rect, band, 0.0));
            }
        });
    }
    let seen = (since, ctx.cumulative_pass_nr());
    ctx.data_mut(|d| d.insert_temp(id, seen));
}

pub(super) fn ghost_layer() -> LayerId {
    LayerId::new(egui::Order::Foreground, Id::new("ghosts"))
}

/// Las ventanas que se están yendo.
pub(super) fn ghosts(ctx: &Context) {
    let id = Id::new("ghosts");
    let mut all = ctx.data(|d| d.get_temp::<Vec<Ghost>>(id)).unwrap_or_default();
    if all.is_empty() {
        return;
    }
    let play = of(ctx, Fx::Window);
    all.retain(|g| {
        let Some(play) = play else { return false };
        let gone = part(ctx, g.at, if matches!(g.way, Way::List { .. }) { list_times(ctx).1 } else { 0.2 * play.pace });
        // En la pasada en que se cierra aún se dibuja la de verdad.
        if g.pass != ctx.cumulative_pass_nr() && gone < 1.0 {
            let mut painter = ctx.layer_painter(ghost_layer());
            // Una lista no se transparenta hasta que casi está recogida.
            painter.set_opacity(if matches!(g.way, Way::List { .. }) { (4.0 * (1.0 - gone)).min(1.0) } else { 1.0 - away(gone) });
            for s in g.shapes.iter() {
                let mut s = s.clone();
                match g.way {
                    Way::Window { center, toward } => {
                        let how = window_pose(center, 1.0 - away(gone), play.strength, toward);
                        s.shape.transform(how);
                        s.clip_rect = how * s.clip_rect;
                    }
                    Way::List { rect, row, slide } => cut(&mut s, rect, band(rect, row, gone, true), slide * away(gone)),
                }
                painter.set_clip_rect(s.clip_rect);
                painter.add(s.shape);
            }
        }
        gone < 1.0
    });
    ctx.data_mut(|d| d.insert_temp(id, all));
}
