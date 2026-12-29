//! Lo que se abre y se cierra, y la página que lo acompaña para que se vea.

use eframe::egui::{self, Vec2};

use crate::core::effects::Fx;
use crate::ui::motion;
use super::{CONTROL_H, GAP};
use super::palette::colors;

/// Cuánto tarda en abrirse o cerrarse algo.
pub const OPENING: f32 = 0.24;

/// Pasa de 0.0 a 1.0 en `seconds` cuando `on`, arrancando y frenando suave. Al instante si
/// «Deslizar y desplegar» está apagado aquí o en Windows.
pub fn ease(ui: &egui::Ui, id: egui::Id, on: bool, seconds: f32) -> f32 {
    ease_in(ui.ctx(), id, on, seconds)
}

/// Como `ease`, para lo que flota y no tiene `Ui`.
pub fn ease_in(ctx: &egui::Context, id: egui::Id, on: bool, seconds: f32) -> f32 {
    motion::soft(ctx, id, on, motion::time(ctx, Fx::Base, seconds))
}

/// Lo que se va a dibujar en `ui` aparece poco a poco cuando cambia `what` (otra página, otro
/// momento). La primera vez, no.
pub fn appear(ui: &mut egui::Ui, id: impl std::hash::Hash, what: impl std::hash::Hash) {
    const SECONDS: f64 = 0.14;
    let id = egui::Id::new(("appear", id));
    let (now, what) = (motion::now(ui.ctx()), egui::Id::new(what));
    let (seen, since) = ui.data(|d| d.get_temp::<(egui::Id, f64)>(id)).unwrap_or((what, f64::MIN));
    let since = if seen == what { since } else { now };
    ui.data_mut(|d| d.insert_temp(id, (what, since)));
    let Some(play) = motion::of(ui.ctx(), Fx::Base) else { return };
    let part = ((now - since) / SECONDS) as f32 / play.pace;
    if part < 1.0 {
        ui.multiply_opacity(egui::lerp((1.0 - 0.8 * play.strength).max(0.0)..=1.0, part.max(0.0)));
        ui.ctx().request_repaint();
    }
}

/// Lo que sale debajo de una fila, abriéndose o cerrándose poco a poco. `None`: cerrada del todo.
pub fn unfold<R>(ui: &mut egui::Ui, id: impl std::hash::Hash, open: bool, add: impl FnOnce(&mut egui::Ui) -> R) -> Option<R> {
    unfold_by(ui, id, open, true, add)
}

/// Como `unfold`, para lo que sale solo (un aviso, un mensaje): la página no se mueve para enseñarlo.
pub fn unfold_still<R>(ui: &mut egui::Ui, id: impl std::hash::Hash, open: bool, add: impl FnOnce(&mut egui::Ui) -> R) -> Option<R> {
    unfold_by(ui, id, open, false, add)
}

fn unfold_by<R>(ui: &mut egui::Ui, id: impl std::hash::Hash, open: bool, follow: bool, add: impl FnOnce(&mut egui::Ui) -> R) -> Option<R> {
    let id = ui.id().with(("unfold", id));
    let part = ease(ui, id, open, OPENING);
    if part <= 0.0 {
        return None;
    }
    let known = ui.data(|d| d.get_temp::<f32>(id)).unwrap_or(0.0);
    let all = ui.available_rect_before_wrap();
    let seen = all.with_max_y(all.top() + known * part);
    let mut inner = ui.new_child(egui::UiBuilder::new().id_salt(id).max_rect(all));
    inner.set_clip_rect(ui.clip_rect().intersect(seen.expand2(Vec2::new(1.0, 0.0))));
    let faint = motion::of(ui.ctx(), Fx::Base).map_or(0.0, |p| (0.6 * p.strength).min(1.0));
    inner.multiply_opacity(egui::lerp(1.0 - faint..=1.0, part));
    let out = add(&mut inner);
    let height = inner.min_rect().height();
    ui.data_mut(|d| d.insert_temp(id, height));
    if part >= 1.0 && (height - known).abs() > 0.5 {
        // Sin animación no habría otro fotograma que lo enseñara entero.
        ui.ctx().request_discard("alto de lo desplegado");
    }
    // El hueco que se deja tras cada cosa también crece poco a poco.
    let gap = ui.spacing().item_spacing.y;
    let taken = height * part - gap * (1.0 - part);
    if taken < 0.0 {
        ui.add_space((height + gap) * part);
    } else {
        ui.allocate_space(Vec2::new(all.width(), taken));
    }
    let moving = id.with("moving");
    if part < 1.0 {
        ui.ctx().request_repaint();
        ui.data_mut(|d| d.insert_temp(moving, true));
    }
    // Un fotograma más al llegar: la página va siempre uno por detrás.
    let moves = part < 1.0 || ui.data_mut(|d| d.remove_temp::<bool>(moving)).is_some();
    let in_page = part < 1.0 && Moves::note(ui, id, open, follow, (all.top(), height, taken));
    if moves && open && follow && !in_page {
        keep_in_view(ui, all.top(), all.top() + height * part, part);
    }
    Some(out)
}

/// Dónde empieza la página centrada, dónde acaba su sitio y hasta qué pasada algo se está abriendo en ella.
#[derive(Clone, Copy, Default)]
pub(super) struct Opening {
    pub(super) top: f32,
    pub(super) bottom: f32,
    pub(super) pass: u64,
}

/// Lo que se abre o se cierra dentro de `page_scroll`, según se dibuja: con ello `middle` prevé cómo acaba la página.
#[derive(Clone, Copy, Default)]
pub(super) struct Moves {
    /// En qué pasada, y si se está dibujando lo de dentro.
    pub(super) pass: u64,
    pub(super) inside: bool,
    /// Con qué va al paso la página: lo que se abre o, si no hay, lo que se cierra.
    pub(super) lead: Option<(egui::Id, bool)>,
    /// Lo que se abre: dónde empieza y cuánto medirá.
    pub(super) opens: Option<(f32, f32)>,
    /// Lo que falta por crecer (o encoger, negativo) encima de ello, y en total.
    pub(super) above: f32,
    pub(super) all: f32,
    /// Lo de `page_scroll`: dónde empieza, cuánto se ha desplazado y cuánto mide lo de dentro.
    pub(super) top: f32,
    pub(super) offset: f32,
    pub(super) content: f32,
}

impl Moves {
    pub(super) fn id() -> egui::Id {
        egui::Id::new("page_moves")
    }

    /// Apunta algo a medio abrir o cerrar. `false`: no está en una página que se desplace.
    fn note(ui: &egui::Ui, id: egui::Id, open: bool, follow: bool, (top, height, taken): (f32, f32, f32)) -> bool {
        let left = if open { height - taken } else { -taken - ui.spacing().item_spacing.y };
        ui.data_mut(|d| {
            let m = d.get_temp_mut_or_default::<Moves>(Self::id());
            if !m.inside {
                return false;
            }
            // Recién salido no llega ni al hueco entre filas: aún no se puede medir bien.
            if taken < 0.0 {
                return true;
            }
            m.all += left;
            if m.opens.is_none() {
                if open && follow {
                    (m.opens, m.lead) = (Some((top, height)), Some((id, open)));
                } else {
                    m.above += left;
                    m.lead = m.lead.or(Some((id, open)));
                }
            }
            true
        })
    }
}

/// El viaje de una página mientras algo se abre o se cierra en ella: se sabe desde el principio dónde acaba, y va
/// hacia allí al mismo paso. Si no, se queda quieta hasta que lo abierto toca el borde y entonces arranca de golpe.
#[derive(Clone, Copy)]
pub(super) struct Trip {
    lead: (egui::Id, bool),
    /// Por dónde iba lo que se abre cuando se empezó.
    start: f32,
    pub(super) top: (f32, f32),
    pub(super) offset: (f32, f32),
    pub(super) pass: u64,
    /// El usuario se está desplazando: manda él.
    free: bool,
}

impl Trip {
    pub(super) fn id() -> egui::Id {
        egui::Id::new("page_trip")
    }

    /// Al empezar a dibujar la página, que mide `room` y ahora empieza en `top`; todo lo suyo mide `total`.
    pub(super) fn plan(ui: &egui::Ui, top: f32, total: f32, room: egui::Rect) {
        let ctx = ui.ctx();
        let pass = ctx.cumulative_pass_nr();
        let Some(m) = ui.data(|d| d.get_temp::<Moves>(Moves::id())).filter(|m| m.pass + 1 == pass) else { return };
        let known = Self::now(ui);
        let Some(lead) = m.lead.filter(|l| known.is_none_or(|k| k.lead != *l)) else { return };
        let start = ease_in(ctx, lead.0, lead.1, OPENING);
        let end_top = top.min((room.height() - total - m.all).max(0.0));
        let rise = top - end_top;
        let most = (m.content + m.all - (room.bottom() - m.top + rise)).max(0.0);
        let need = m.opens.map_or(0.0, |(at, height)| {
            let at = at + m.above - rise;
            // Lo de arriba (con su cabecera) no se esconde por enseñar lo de abajo.
            (at + height + GAP - room.bottom()).max(0.0).min(at - CONTROL_H - GAP - (m.top - rise))
        });
        let trip = Self { lead, start, top: (top, end_top), offset: (m.offset, (m.offset + need).clamp(0.0, most)), pass, free: false };
        ui.data_mut(|d| d.insert_temp(Self::id(), trip));
    }

    /// El viaje en marcha.
    fn now(ui: &egui::Ui) -> Option<Self> {
        ui.data(|d| d.get_temp::<Self>(Self::id())).filter(|t| t.pass + 1 >= ui.ctx().cumulative_pass_nr())
    }

    /// Dónde empieza ahora la página y cuánto se ha desplazado.
    pub(super) fn step(ui: &egui::Ui) -> Option<(f32, Option<f32>)> {
        let mut t = Self::now(ui)?;
        let (id, open) = t.lead;
        let end = if open { 1.0 } else { 0.0 };
        let part = ease_in(ui.ctx(), id, open, OPENING);
        let done = if part == end { 1.0 } else { ((part - t.start) / (end - t.start)).clamp(0.0, 1.0) };
        t.free |= ui.input(|i| i.smooth_scroll_delta.y != 0.0 || i.pointer.is_decidedly_dragging());
        // Al llegar ya no se renueva: caduca solo.
        if done < 1.0 {
            t.pass = ui.ctx().cumulative_pass_nr();
        }
        ui.data_mut(|d| d.insert_temp(Self::id(), t));
        Some((egui::lerp(t.top.0..=t.top.1, done), (!t.free).then(|| egui::lerp(t.offset.0..=t.offset.1, done))))
    }
}

pub(super) fn opening_id() -> egui::Id {
    egui::Id::new("page_opening")
}

/// Que lo que se abre no se quede por debajo de lo que se ve. La página lo sigue paso a paso, sin animación propia:
/// si no, primero se abría a escondidas y después la página pegaba un tirón para alcanzarlo.
fn keep_in_view(ui: &egui::Ui, top: f32, bottom: f32, part: f32) {
    let (view, pass) = (ui.clip_rect(), ui.ctx().cumulative_pass_nr());
    let page = ui.data_mut(|d| {
        let page = d.get_temp_mut_or_default::<Opening>(opening_id());
        page.pass = pass;
        *page
    });
    // Una página centrada sube antes de desplazarse.
    let rises = if (page.bottom - view.bottom()).abs() < 8.0 { page.top } else { 0.0 };
    let under = bottom + GAP * part - view.bottom() - rises;
    // Lo de arriba (con su cabecera) no se esconde por enseñar lo de abajo.
    let by = under.min(top - CONTROL_H - GAP - view.top() - rises);
    // Lo pedido en el fotograma anterior aún no se ve en este: no se pide dos veces.
    let asked = ui.id().with("asked");
    let before = ui.data(|d| d.get_temp::<(u64, f32)>(asked)).filter(|a| a.0 + 1 == pass).map_or(0.0, |a| a.1);
    let by = (by - before).max(0.0);
    ui.data_mut(|d| d.insert_temp(asked, (pass, by)));
    if by > 0.0 {
        ui.scroll_with_delta_animation(Vec2::new(0.0, -by), egui::style::ScrollAnimation::none());
    }
}

/// Una cabecera con lo que se abre debajo. Al bajar, la cabecera se queda arriba del todo mientras
/// se vea algo de lo suyo, para poder cerrarlo sin volver a subir. `pad`: aire sobre ella cuando
/// está fija. `head` devuelve si se pulsó.
pub fn pinned(ui: &mut egui::Ui, id: impl std::hash::Hash, open: bool, pad: f32, head: impl FnOnce(&mut egui::Ui) -> bool, body: impl FnOnce(&mut egui::Ui)) -> bool {
    let id = ui.id().with(("pinned", id));
    let height = ui.data(|d| d.get_temp::<f32>(id)).unwrap_or(CONTROL_H);
    let (_, home) = ui.allocate_space(Vec2::new(ui.available_width(), height));
    unfold(ui, id, open, body);
    let (view, pass) = (ui.clip_rect(), ui.ctx().cumulative_pass_nr());
    let top = (view.top() + pad).min(ui.min_rect().bottom() - height).max(home.top());
    let at = egui::Rect::from_min_size(egui::pos2(home.left(), top), home.size());
    if top > home.top() {
        // Tapa lo que pasa por detrás.
        ui.data_mut(|d| d.insert_temp(egui::Id::new("pinned_top"), (pass, view.top())));
        ui.painter().rect_filled(egui::Rect::from_x_y_ranges(at.x_range().expand(1.0), view.top()..=at.bottom() + pad), 0.0, colors().surface);
    }
    // Se dibuja lo último: queda encima, también para el ratón.
    let mut child = ui.new_child(egui::UiBuilder::new().id_salt(id).max_rect(at).layout(egui::Layout::top_down(egui::Align::Min)));
    let pressed = head(&mut child);
    let now = child.min_rect().height();
    if (now - height).abs() > 0.5 {
        ui.data_mut(|d| d.insert_temp(id, now));
        ui.ctx().request_discard("alto de la cabecera");
    }
    pressed
}
