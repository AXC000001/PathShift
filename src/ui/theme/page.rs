//! La página: su ancho, su desplazamiento y las franjas de arriba y de abajo.

use eframe::egui::{self, Color32, Margin, Stroke, Vec2};

use crate::core::effects::Fx;
use crate::ui::motion;
use super::palette::colors;
use super::pieces::inside;
use super::unfold::{ease_in, Moves, Opening, OPENING, opening_id, Trip};

/// Donde puede salir lo que flota: debajo de la barra de la ventana y sin tocar los bordes.
pub fn room(ctx: &egui::Context) -> egui::Rect {
    ctx.available_rect().shrink(8.0)
}

/// Barrita de desplazamiento delgada, que no ocupa sitio.
pub fn thin_bar() -> egui::style::ScrollStyle {
    egui::style::ScrollStyle {
        bar_width: 5.0,
        floating_width: 4.0,
        floating_allocated_width: 0.0,
        bar_inner_margin: 0.0,
        bar_outer_margin: 1.0,
        dormant_handle_opacity: 0.6,
        ..egui::style::ScrollStyle::floating()
    }
}

/// Contenido con desplazamiento dentro de `rect`, sin aire entre filas. La barrita sale en
/// el margen, a la derecha, solo si no cabe todo. Devuelve el alto de todo el contenido.
pub fn scroll_in(ui: &mut egui::Ui, rect: egui::Rect, id: impl std::hash::Hash, bar: bool, add: impl FnOnce(&mut egui::Ui)) -> f32 {
    inside(ui, rect.with_max_x(rect.right() + 7.0), egui::Layout::top_down(egui::Align::Min), |ui| {
        let sp = ui.spacing_mut();
        sp.item_spacing.y = 0.0;
        sp.scroll = thin_bar();
        let shown = if bar { egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded } else { egui::scroll_area::ScrollBarVisibility::AlwaysHidden };
        let out = egui::ScrollArea::vertical().id_salt(id).scroll_bar_visibility(shown).auto_shrink(false).max_height(rect.height()).show(ui, |ui| {
            ui.set_max_width(rect.width());
            add(ui);
        });
        fade_edges(ui, &out, rect.width(), colors().surface);
        out.content_size.y
    })
}

/// Alto de lo que se desvanece en el borde donde hay más por ver.
const FADE: f32 = 28.0;

/// Desvanece los bordes de lo que se desplaza hacia donde hay más: `back` es el color de detrás.
pub fn fade_edges<R>(ui: &egui::Ui, out: &egui::scroll_area::ScrollAreaOutput<R>, width: f32, back: Color32) {
    let view = out.inner_rect;
    let above = out.state.offset.y;
    let below = out.content_size.y - view.height() - above;
    let covered = ui.data(|d| d.get_temp::<(u64, f32)>(egui::Id::new("pinned_top")));
    // Una cabecera fija ya tapa lo de arriba: no se desvanece ella.
    let covered = covered.is_some_and(|(pass, top)| pass == ui.ctx().cumulative_pass_nr() && (top - view.top()).abs() < 8.0);
    let x = (view.left() - 1.0)..=(view.left() + width + 1.0);
    let clear = Color32::TRANSPARENT;
    let mut mesh = egui::Mesh::default();
    let mut band = |outer: f32, inner: f32, hidden: f32| {
        // Sale poco a poco: a un paso del final ya casi no está.
        let color = back.gamma_multiply((hidden / FADE).clamp(0.0, 1.0));
        // egui deja asomar lo de dentro unos puntos por fuera del borde: ahí, liso.
        let past = outer + ui.visuals().clip_rect_margin * (outer - inner).signum();
        for (from, to, end) in [(past, outer, color), (outer, inner, clear)] {
            let n = mesh.vertices.len() as u32;
            for (x, y, c) in [(x.start(), from, color), (x.end(), from, color), (x.end(), to, end), (x.start(), to, end)] {
                mesh.colored_vertex(egui::pos2(*x, y), c);
            }
            mesh.add_triangle(n, n + 1, n + 2);
            mesh.add_triangle(n, n + 2, n + 3);
        }
    };
    let depth = FADE.min(view.height() / 4.0);
    if above > 0.5 && !covered {
        band(view.top(), view.top() + depth, above);
    }
    if below > 0.5 {
        band(view.bottom(), view.bottom() - depth, below);
    }
    if !mesh.is_empty() {
        ui.painter().add(mesh);
    }
}

/// Una franja de aviso que sale de su borde de la ventana y se va por ahí. `add` se sigue llamando
/// mientras se cierra: tiene que saber dibujar lo último que dijo.
pub fn strip(ctx: &egui::Context, id: &'static str, top: bool, open: bool, add: impl FnOnce(&mut egui::Ui)) {
    let id = egui::Id::new(id);
    let known = ctx.data(|d| d.get_temp::<f32>(id));
    if known.is_none() {
        // Aunque ya haga falta al abrir PathShift, también sale de su borde.
        ctx.data_mut(|d| d.insert_temp(id, 0.0_f32));
        ctx.request_repaint();
    }
    let part = ease_in(ctx, id, open && known.is_some(), OPENING);
    if part <= 0.0 {
        return;
    }
    let tall = known.unwrap_or(0.0);
    let panel = if top { egui::TopBottomPanel::top(id) } else { egui::TopBottomPanel::bottom(id) };
    panel.frame(egui::Frame::none()).show_separator_line(false).exact_height(tall * part).show(ctx, |ui| {
        // Aparte: lo que aún no cabe no agranda la franja. La de arriba baja con su borde de abajo.
        let room = ui.max_rect();
        let from = if top { room.bottom() - tall } else { room.top() };
        let all = egui::Rect::from_x_y_ranges(room.x_range(), from..=from + tall.max(200.0));
        let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(all));
        let now = bar_frame().show(&mut inner, |ui| {
            ui.set_width(ui.available_width());
            ui.add_space(4.0);
            add(ui);
            ui.add_space(4.0);
        }).response.rect.height();
        if (now - tall).abs() > 0.5 {
            ctx.data_mut(|d| d.insert_temp(id, now));
            ctx.request_repaint();
        }
    });
}

/// Marco de los avisos de arriba.
pub fn bar_frame() -> egui::Frame {
    egui::Frame::none()
        .fill(colors().surface)
        .stroke(Stroke::new(1.0_f32, colors().border))
        .inner_margin(Margin::symmetric(16.0, 8.0))
}

/// Marco del contenido de cada pestaña.
pub fn page_frame() -> egui::Frame {
    egui::Frame::none().fill(colors().bg).inner_margin(Margin { top: 16.0, ..Margin::same(24.0) })
}

/// Ancho máximo de las páginas: más anchas cuesta seguirlos con la vista.
const PAGE_MAX: f32 = 1100.0;

/// Contenido centrado y sin pasar de `PAGE_MAX`.
pub fn centered<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let all = ui.available_rect_before_wrap();
    let rect = egui::Rect::from_center_size(all.center(), Vec2::new(all.width().min(PAGE_MAX), all.height()));
    ui.allocate_new_ui(egui::UiBuilder::new().max_rect(rect), add).inner
}

/// Lo que `middle` recuerda entre fotogramas.
#[derive(Clone, Copy)]
struct Middle {
    key: egui::Id,
    pub(super) top: f32,
    /// Lo que mide todo, también lo que no se ve.
    total: f32,
    /// Cuándo se centró: cada vez empieza quieta.
    since: u64,
    /// Fotogramas que faltan para dar por buena la medida.
    settle: u8,
}

/// Adónde tiene que ir el desplazamiento de la página en este fotograma, si va de viaje.
fn scroll_to_id() -> egui::Id {
    egui::Id::new("page_scroll_to")
}

/// Alto que quedó escondido en la página (hay que desplazarse para verlo).
fn hidden_id() -> egui::Id {
    egui::Id::new("page_hidden")
}

#[cfg(test)]
pub fn hidden(ui: &egui::Ui) -> f32 {
    ui.data(|d| d.get_temp::<f32>(hidden_id())).unwrap_or(0.0)
}

pub fn set_hidden(ui: &egui::Ui, height: f32) {
    ui.data_mut(|d| d.insert_temp(hidden_id(), height));
}

/// Página corta: su contenido va algo por encima del centro. Solo se recoloca al
/// cambiar `key` o el tamaño de la ventana; si el contenido crece, crece hacia abajo.
pub fn middle<R>(ui: &mut egui::Ui, key: impl std::hash::Hash, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let id = egui::Id::new("page_middle");
    let all = ui.available_size();
    let key = egui::Id::new((key, all.x.round() as i32, all.y.round() as i32));
    let known = ui.data(|d| d.get_temp::<Middle>(id)).filter(|m| m.key == key);
    let mut m = known.unwrap_or(Middle { key, top: 0.0, total: 0.0, since: ui.ctx().cumulative_pass_nr(), settle: 4 });
    set_hidden(ui, 0.0);
    let room = ui.available_rect_before_wrap();
    if m.settle == 0 {
        Trip::plan(ui, m.top, m.total, room);
    }
    let trip = Trip::step(ui).filter(|_| m.settle == 0);
    // Ya centrada, si crece sube poco a poco; si es que algo se abre, a su paso.
    let opens = ui.data(|d| d.get_temp::<Opening>(opening_id())).is_some_and(|o| o.pass + 2 >= ui.ctx().cumulative_pass_nr());
    let seconds = if opens || trip.is_some() { 0.0 } else { motion::time(ui.ctx(), Fx::Base, 0.24) };
    m.top = trip.map_or(m.top, |t| t.0);
    let shown = if m.settle > 0 { m.top } else { motion::follow(ui.ctx(), id.with(m.since), m.top, seconds, 0.0) };
    ui.data_mut(|d| {
        let page = d.get_temp_mut_or_default::<Opening>(opening_id());
        (page.top, page.bottom) = (shown, room.bottom());
        d.insert_temp(scroll_to_id(), trip.and_then(|t| t.1));
    });
    ui.add_space(shown);
    let out = ui.scope(add);
    let hidden = ui.data(|d| d.get_temp::<f32>(hidden_id())).unwrap_or(0.0);
    m.total = out.response.rect.height() + hidden;
    let room = (all.y - m.total).max(0.0);
    let top = match m.settle {
        0 if trip.is_some() => m.top,
        0 => m.top.min(room),
        _ => room * 0.4,
    };
    if (top - m.top).abs() > 0.5 {
        if m.settle > 0 {
            ui.ctx().request_discard("sitio de la página");
        }
        ui.ctx().request_repaint();
    }
    if m.settle > 0 {
        m.settle -= 1;
        ui.ctx().request_repaint();
    }
    m.top = top;
    ui.data_mut(|d| d.insert_temp(id, m));
    out.inner
}

/// Lo que se desplaza en una página centrada con `middle`: solo tan alto como su contenido.
/// La barrita va en el margen de la página, para no tapar lo que hay al final de cada fila.
pub fn page_scroll(ui: &mut egui::Ui, id: impl std::hash::Hash, add: impl FnOnce(&mut egui::Ui)) {
    let all = ui.available_rect_before_wrap();
    let mut wide = ui.new_child(egui::UiBuilder::new().max_rect(all.with_max_x(all.right() + 15.0)));
    let normal = wide.spacing().scroll;
    let beside = egui::style::ScrollStyle { floating_allocated_width: 0.0, bar_inner_margin: 0.0, bar_outer_margin: 0.0, ..normal };
    wide.spacing_mut().scroll = beside;
    let to = ui.data_mut(|d| d.remove_temp::<Option<f32>>(scroll_to_id())).flatten();
    let mut area = egui::ScrollArea::vertical().id_salt(id).auto_shrink([false, true]);
    if let Some(to) = to {
        area = area.vertical_scroll_offset(to);
    }
    let pass = ui.ctx().cumulative_pass_nr();
    ui.data_mut(|d| d.insert_temp(Moves::id(), Moves { pass, inside: true, top: all.top(), ..Default::default() }));
    let mut content = 0.0;
    let out = egui::ScrollArea::show(area, &mut wide, |ui| {
        ui.spacing_mut().scroll = normal;
        ui.set_max_width(all.width());
        add(ui);
        content = ui.min_rect().height();
        // A medio abrir puede faltar aún contenido para llegar tan abajo: se completa con aire.
        if let Some(to) = to.filter(|to| *to > 0.0) {
            ui.allocate_space(Vec2::new(0.0, (to + all.height() - content - ui.spacing().item_spacing.y).max(0.0)));
        }
    });
    ui.data_mut(|d| {
        let m = d.get_temp_mut_or_default::<Moves>(Moves::id());
        (m.inside, m.offset, m.content) = (false, out.state.offset.y, content);
    });
    fade_edges(ui, &out, all.width(), colors().bg);
    ui.allocate_space(Vec2::new(all.width(), wide.min_rect().height()));
    // Con el aire de más, lo que se ve puede medir más que lo que hay.
    set_hidden(ui, content - out.content_size.y.min(out.inner_rect.height()));
}

/// `page_scroll` (`id`) que cambia entera al elegir otra cosa arriba (`index`): se va por un lado y llega por el otro.
pub fn page_turn(ui: &mut egui::Ui, name: &str, index: usize, id: impl std::hash::Hash, add: impl FnOnce(&mut egui::Ui)) {
    ui.scope(|ui| {
        // Lo que se desliza no pasa por encima de lo de arriba.
        let top = ui.available_rect_before_wrap().top() - ui.visuals().clip_rect_margin;
        let clip = ui.clip_rect();
        ui.set_clip_rect(clip.with_min_y(top.max(clip.top())));
        // Por fuera del desplazamiento: así su barrita y sus bordes desvanecidos llegan con lo demás.
        motion::turn(ui, name, index, Vec2::RIGHT, |ui| page_scroll(ui, id, add));
    });
}

/// La página que viene se enseña desde arriba.
pub fn page_to_top(ui: &egui::Ui) {
    ui.data_mut(|d| {
        d.remove::<Trip>(Trip::id());
        d.insert_temp(scroll_to_id(), Some(0.0_f32));
    });
}
