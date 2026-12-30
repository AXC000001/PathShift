//! Mover y volver a dibujar lo que ya está dibujado.

use eframe::egui::{self, Pos2, Rect, Vec2};
use eframe::egui::emath::TSTransform;
use eframe::egui::epaint::ClippedShape;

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

/// Vuelve a dibujar algo ya visto, movido `by` hacia abajo.
pub(super) fn repaint(ui: &egui::Ui, shapes: &[ClippedShape], by: f32, opacity: f32, limit: Rect) {
    let how = TSTransform::from_translation(Vec2::new(0.0, by));
    let mut painter = ui.painter().clone();
    painter.set_opacity(painter.opacity() * opacity);
    for s in shapes {
        let mut shape = s.shape.clone();
        shape.transform(how);
        painter.set_clip_rect((how * s.clip_rect).intersect(limit));
        painter.add(shape);
    }
}
