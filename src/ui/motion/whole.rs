//! Lo que cambia la ventana entera: los colores, el idioma y el tamaño de la interfaz.

use std::sync::Arc;

use eframe::egui::{self, Color32, Context, Id, LayerId, pos2, Rect, Shape, Vec2};
use eframe::egui::epaint::ClippedShape;

use crate::core::effects::Fx;
use crate::ui::{popup, theme};
use super::{of, time};
use super::clock::{now, part};
use super::drawn::scale;
use super::floating::{ghost_layer, ghosts};
use super::follow::{away, curve};

/// Cómo se veía todo con los colores de antes: se desvanece sobre lo nuevo.
#[derive(Clone)]
struct Veil {
    shapes: Arc<Vec<ClippedShape>>,
    /// Los colores que había.
    colors: [Color32; 3],
    at: f64,
    pass: u64,
}

/// Por encima de todo: la tarjeta y las listas también cambian.
fn veil_layer() -> LayerId {
    LayerId::new(egui::Order::Debug, Id::new("veil"))
}

fn keep_look(ctx: &Context) {
    if of(ctx, Fx::Base).is_none() {
        return;
    }
    let layers = all_layers(ctx);
    let shapes = ctx.graphics(|g| layers.iter().filter_map(|l| g.get(*l)).flat_map(|l| l.all_entries().cloned()).collect::<Vec<_>>());
    let veil = Veil { shapes: Arc::new(shapes), colors: main_colors(), at: now(ctx), pass: ctx.cumulative_pass_nr() };
    ctx.data_mut(|d| d.insert_temp(Id::new("veil"), veil));
    ctx.request_repaint();
}

fn veil(ctx: &Context) {
    let id = Id::new("veil");
    let Some(v) = ctx.data(|d| d.get_temp::<Veil>(id)) else { return };
    let gone = away(part(ctx, v.at, time(ctx, Fx::Base, 0.3)));
    if gone >= 1.0 || of(ctx, Fx::Base).is_none() {
        ctx.data_mut(|d| d.remove::<Veil>(id));
        return;
    }
    // En la pasada en que se guardó aún se ve lo de verdad.
    if v.pass == ctx.cumulative_pass_nr() {
        return;
    }
    // Con los mismos colores, lo que no ha cambiado se queda quieto: fundido consigo mismo se oscurecería a medias.
    let same = v.colors == main_colors();
    let mut kept = vec![false; v.shapes.len()];
    if same {
        let layers = all_layers(ctx);
        ctx.graphics_mut(|g| {
            for l in layers {
                let list = g.entry(l);
                for n in 0..list.next_idx().0 {
                    list.mutate_shape(egui::layers::ShapeIdx(n), |s| match v.shapes.iter().position(|o| o == s) {
                        Some(old) => kept[old] = true,
                        None => thin(&mut s.shape, gone),
                    });
                }
            }
        });
    }
    let mut painter = ctx.layer_painter(veil_layer());
    painter.set_opacity(1.0 - gone);
    for s in over(&v.shapes, &kept) {
        painter.set_clip_rect(s.clip_rect);
        painter.add(s.shape.clone());
    }
}

/// El tamaño de antes frente al de ahora, y cuándo cambió. El tamaño cambia de una vez (cada uno
/// necesita sus letras); lo que va poco a poco es el dibujo.
#[derive(Clone, Copy)]
pub(super) struct Resize {
    zoom: f32,
    from: f32,
    at: f64,
}

pub(super) fn watch_zoom(ctx: &Context) {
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

pub(super) fn resize_now(ctx: &Context, r: Resize) -> f32 {
    let gone = curve(part(ctx, r.at, time(ctx, Fx::Zoom, 0.2)), 0.0);
    egui::lerp(r.from..=1.0, gone)
}

/// Las capas, de atrás hacia delante, como se dibujan.
fn all_layers(ctx: &Context) -> Vec<LayerId> {
    let own = ctx.memory(|m| m.layer_ids().filter(|l| *l != LayerId::background()).collect::<Vec<_>>());
    std::iter::once(LayerId::background()).chain(own).chain([ghost_layer(), veil_layer()]).collect()
}

/// Lo de antes que hay que dibujar encima: lo que ha cambiado, y también lo quieto (`kept`) que eso taparía.
pub(super) fn over<'a>(old: &'a [ClippedShape], kept: &[bool]) -> Vec<&'a ClippedShape> {
    let mut drawn: Vec<Rect> = Vec::new();
    let mut all = Vec::new();
    for (s, kept) in old.iter().zip(kept) {
        let at = s.shape.visual_bounding_rect().intersect(s.clip_rect);
        if !kept || drawn.iter().any(|d| d.intersects(at)) {
            drawn.push(at);
            all.push(s);
        }
    }
    all
}

/// Bastan para saber si son otros colores.
fn main_colors() -> [Color32; 3] {
    let c = theme::colors();
    [c.surface, c.text, c.accent]
}

/// Deja algo ya dibujado a la vista solo en parte.
fn thin(shape: &mut Shape, by: f32) {
    match shape {
        Shape::Vec(all) => all.iter_mut().for_each(|s| thin(s, by)),
        Shape::Text(t) => t.opacity_factor *= by,
        _ => egui::epaint::shape_transform::adjust_colors(shape, move |c| *c = c.gamma_multiply(by)),
    }
}

/// Al terminar cada fotograma, con todo dibujado. `turns`: en el siguiente la ventana entera cambia de aspecto.
pub fn finish(ctx: &Context, turns: bool) {
    ghosts(ctx);
    popup::going(ctx);
    veil(ctx);
    if turns {
        keep_look(ctx);
    }
    let Some(r) = ctx.data(|d| d.get_temp::<Resize>(Id::new("resize"))) else { return };
    let by = resize_now(ctx, r);
    if (by - 1.0).abs() < 1e-4 {
        return;
    }
    let mut layers: Vec<LayerId> = ctx.memory(|m| m.layer_ids().collect());
    for own in [LayerId::background(), ghost_layer(), veil_layer()] {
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
