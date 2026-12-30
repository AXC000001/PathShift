//! Lo que responde al ratón: la luz, la onda, el hundimiento y el botón de la app.

use eframe::egui::{self, Color32, Context, Id, Mesh, Pos2, Rect, Response, Shape, Stroke, Vec2};

use crate::core::effects::Fx;
use crate::ui::theme;
use super::of;
use super::clock::{now, part};
use super::drawn::{bend, mark, scale};
use super::follow::{curve, follow};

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
pub(super) fn blot(rect: Rect, round: f32, at: Pos2, radius: f32, color: Color32, strong: impl Fn(f32) -> f32) -> Shape {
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
pub(super) fn pressed(ctx: &Context, resp: &Response) -> f32 {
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
