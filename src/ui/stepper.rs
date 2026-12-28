//! Selector con flechas: cambia de una en una, y al pulsar el nombre abre la lista
//! con la opción elegida justo encima, las anteriores arriba y las siguientes abajo. Si para eso hay
//! que salirse de la ventana, se sale (`popup`).

use eframe::egui::{self, Color32, Rect, Sense, Stroke, Vec2};
use egui_phosphor::regular as icon;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use super::popup::{self, Popup};
use super::{motion, theme};
use crate::core::i18n::t;

/// Ancho de los selectores de Configuración (el mismo para todos: así quedan alineados).
pub const WIDTH: f32 = 320.0;
/// Aire entre cada flecha y el nombre.
const GAP: f32 = 8.0;
const ROW_H: f32 = theme::CONTROL_H;
/// Margen de la lista, contando su borde.
const LIST_PAD: f32 = 4.0;

/// Una opción: valor, nombre y colores de muestra (o ninguno).
pub struct Choice<T> {
    pub value: T,
    pub name: String,
    pub sample: Option<[Color32; 3]>,
}

impl<T> Choice<T> {
    pub fn new(value: T, name: impl Into<String>) -> Self {
        Self { value, name: name.into(), sample: None }
    }
}

/// La opción de al lado; de la última se pasa a la primera.
fn next_to(at: usize, count: usize, forward: bool) -> usize {
    if forward { (at + 1) % count } else { (at + count - 1) % count }
}

/// Dibuja el selector, de `width` de ancho. `label` lo identifica (también para lectores de pantalla).
/// Devuelve la opción nueva, si se cambió.
pub fn show<T: PartialEq + Copy>(ui: &mut egui::Ui, label: &str, width: f32, value: T, options: &[Choice<T>]) -> Option<T> {
    let at = options.iter().position(|o| o.value == value)?;
    let c = theme::colors();
    let id = ui.id().with(("stepper", label));
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, theme::CONTROL_H), Sense::hover());
    let side = theme::CONTROL_H;
    let square = Vec2::splat(side);
    let mut picked = None;
    for (forward, place) in [(false, Rect::from_min_size(rect.min, square)), (true, Rect::from_min_size(rect.right_top() - Vec2::new(side, 0.0), square))] {
        let word = if forward { t("siguiente", "next") } else { t("anterior", "previous") };
        if arrow(ui, id.with(forward), place, forward, &format!("{label}: {word}")) {
            picked = Some(next_to(at, options.len(), forward));
            motion::by_arrow(ui.ctx(), id, forward);
        }
    }

    let middle = rect.shrink2(Vec2::new(side + GAP, 0.0));
    let resp = ui.interact(middle, id.with("name"), Sense::click());
    let chosen = &options[at];
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::ComboBox, true, format!("{label}: {}", chosen.name)));
    let edge = if resp.has_focus() {
        c.teal
    } else if resp.hovered() {
        c.accent
    } else {
        c.border
    };
    ui.painter().rect(middle, theme::RADIUS, c.field, Stroke::new(1.0_f32, edge));
    // Con una flecha, el nombre nuevo llega de su lado.
    let left = motion::arrow_left(ui.ctx(), id);
    let mut p = ui.painter().with_clip_rect(middle.shrink(1.0).intersect(ui.clip_rect()));
    p.multiply_opacity(1.0 - 0.7 * left.abs());
    option_text(&p, middle.translate(Vec2::new(28.0 * left, 0.0)), chosen, c.text);
    if let Some(i) = list(ui, id, &resp, middle, at, options) {
        picked = Some(i);
        motion::by_list(ui.ctx(), i > at);
    }
    picked.filter(|i| *i != at).map(|i| options[i].value)
}

/// Cuadrito con flecha: se llena de azul y la flecha se adelanta bajo el ratón.
fn arrow(ui: &egui::Ui, id: egui::Id, rect: Rect, forward: bool, name: &str) -> bool {
    let c = theme::colors();
    let resp = ui.interact(rect, id, Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, name));
    let lit = theme::ease(ui, id, resp.hovered(), 0.12);
    let rest = theme::mix(c.surface, c.accent, 0.16);
    let edge = if resp.has_focus() { c.teal } else { theme::mix(theme::mix(c.border, c.accent, 0.25), c.accent, lit) };
    let from = motion::mark(ui);
    let p = ui.painter();
    p.rect(rect, theme::RADIUS, theme::mix(rest, c.accent, lit), Stroke::new(1.0_f32, edge));
    let shift = if forward { 3.0 } else { -3.0 } * lit;
    let glyph = if forward { icon::CARET_RIGHT } else { icon::CARET_LEFT };
    let color = theme::mix(theme::mix(c.accent_hover, c.text, 0.45), Color32::WHITE, lit);
    p.text(rect.center() + Vec2::new(shift, 0.0), egui::Align2::CENTER_CENTER, glyph, egui::FontId::proportional(theme::ICON), color);
    motion::touch(ui, &resp, from, rect, theme::RADIUS);
    resp.clicked()
}

/// Nombre centrado, con su muestra de colores delante.
fn option_text<T>(p: &egui::Painter, rect: Rect, option: &Choice<T>, color: Color32) {
    const DOT: f32 = 7.0;
    const STEP: f32 = 11.0;
    let text = p.layout_no_wrap(option.name.clone(), egui::FontId::proportional(theme::SIZE_BODY), color);
    let dots = if option.sample.is_some() { 2.0 * DOT + 2.0 * STEP + 10.0 } else { 0.0 };
    let left = rect.center().x - (text.size().x + dots) / 2.0;
    for (i, fill) in option.sample.iter().flatten().enumerate() {
        let at = egui::pos2(left + DOT + STEP * i as f32, rect.center().y);
        p.circle(at, DOT, *fill, Stroke::new(1.0_f32, theme::colors().text_weak));
    }
    p.galley(egui::pos2(left + dots, rect.center().y - text.size().y / 2.0), text, color);
}

/// Dónde empezaría la lista con la elegida (`at`) justo encima del nombre (`over`).
fn top_over(at: usize, over: Rect) -> f32 {
    over.center().y - ROW_H * (at as f32 + 0.5) - LIST_PAD
}

fn list_size(over: Rect, count: usize) -> Vec2 {
    Vec2::new(over.width(), ROW_H * count as f32 + 2.0 * LIST_PAD)
}

/// Dónde empieza la lista dentro de la ventana. Con la elegida (`at`) justo encima del nombre (`over`) si así cabe en `room`; si
/// no, debajo de él, o arriba si tampoco. Si sobre el nombre no cabe ni una fila, siempre debajo: que
/// cada opción salga en el mismo sitio se elija la que se elija. El orden no cambia nunca.
fn list_top(at: usize, count: usize, over: Rect, room: Rect) -> f32 {
    const AWAY: f32 = 4.0;
    let height = ROW_H * count as f32 + 2.0 * LIST_PAD;
    let with = |at: usize| top_over(at, over);
    let some_above = count < 2 || with(1) >= room.top();
    if some_above && with(at) >= room.top() && with(at) + height <= room.bottom() {
        with(at)
    } else if over.bottom() + AWAY + height <= room.bottom() || over.top() - AWAY - height < room.top() {
        over.bottom() + AWAY
    } else {
        over.top() - AWAY - height
    }
}

/// La fila `i` de una lista dibujada en `rect`.
fn row_at(rect: Rect, i: usize) -> Rect {
    Rect::from_min_size(rect.min + Vec2::new(LIST_PAD, LIST_PAD + ROW_H * i as f32), Vec2::new(rect.width() - 2.0 * LIST_PAD, ROW_H))
}

/// De dónde sale: de la elegida si está sobre el nombre; si va aparte, del borde que lo toca.
fn grows_from(rect: Rect, over: Rect, at: usize) -> Rect {
    if rect.top() >= over.bottom() {
        rect.with_max_y(rect.top())
    } else if rect.bottom() <= over.top() {
        rect.with_min_y(rect.bottom())
    } else {
        row_at(rect, at)
    }
}

/// Lo que baja lo de dentro al recogerse: la recién elegida acaba donde estaba la de antes (`at`), sobre el nombre.
fn slide(at: usize, picked: Option<usize>) -> f32 {
    picked.map_or(0.0, |i| (at as f32 - i as f32) * ROW_H)
}

/// Las filas de la lista, dentro de `rect`. `lit`: la señalada con el teclado. Devuelve la pulsada.
fn rows<T>(ui: &egui::Ui, id: egui::Id, rect: Rect, at: usize, lit: Option<usize>, options: &[Choice<T>], mut each: impl FnMut(usize, &egui::Response)) -> Option<usize> {
    let c = theme::colors();
    let mut picked = None;
    let mut all = Vec::with_capacity(options.len());
    for (i, option) in options.iter().enumerate() {
        let row = row_at(rect, i);
        let r = ui.interact(row, id.with(i), Sense::click());
        r.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::RadioButton, true, i == at, &option.name));
        each(i, &r);
        if r.clicked() {
            picked = Some(i);
        }
        all.push((row, r));
    }
    // Lo pulsado sale ya marcado: puede ser lo último que se dibuje de la lista.
    let at = picked.unwrap_or(at);
    for (i, (option, (row, r))) in options.iter().zip(all).enumerate() {
        let pointed = r.has_focus() || lit == Some(i);
        let fill = if i == at {
            c.selected
        } else if r.hovered() || pointed {
            c.control_hover
        } else {
            Color32::TRANSPARENT
        };
        let edge = if i == at { c.accent } else if pointed { c.teal } else { Color32::TRANSPARENT };
        ui.painter().rect(row.shrink(1.0), theme::RADIUS, fill, Stroke::new(1.0_f32, edge));
        option_text(ui.painter(), row, option, c.text);
    }
    picked
}

/// La opción que empieza por la letra o el número que se acaba de escribir: la siguiente a `from`, dando la vuelta.
/// Sin mirar mayúsculas ni acentos.
fn typed<T>(ctx: &egui::Context, from: usize, options: &[Choice<T>]) -> Option<usize> {
    let first = |text: &str| super::help::plain(text).chars().find(|c| c.is_alphanumeric());
    let wanted = ctx.input(|i| i.events.iter().rev().find_map(|e| if let egui::Event::Text(s) = e { first(s) } else { None }))?;
    (1..=options.len()).map(|n| (from + n) % options.len()).find(|i| first(&options[*i].name) == Some(wanted))
}

/// La lista, cuando se sale de la ventana.
#[derive(Clone)]
struct Outside {
    popup: Popup,
    /// La señalada, con el ratón o con las flechas del teclado.
    lit: Arc<AtomicUsize>,
    /// La pulsada, o `NONE`.
    picked: Arc<AtomicUsize>,
}

const NONE: usize = usize::MAX;

/// La lista en su propia ventana. El teclado lo sigue recibiendo la principal. `None`: no se pudo abrir.
/// Si no, la opción elegida y si hay que cerrarla.
fn outside<T>(ui: &egui::Ui, resp: &egui::Response, over: Rect, at: usize, options: &[Choice<T>], opening: bool, out: &Outside) -> Option<(Option<usize>, bool)> {
    let ctx = ui.ctx();
    if opening {
        resp.request_focus();
    }
    // Que las flechas y Tab no se lleven el foco a otro control.
    let keep = egui::EventFilter { tab: true, horizontal_arrows: true, vertical_arrows: true, escape: true };
    ctx.memory_mut(|m| m.set_focus_lock_filter(resp.id, keep));
    let pressed = |key| ctx.input(|i| i.key_pressed(key));
    let lit = out.lit.load(Ordering::Relaxed).min(options.len() - 1);
    let step = usize::from(pressed(egui::Key::ArrowDown)) as isize - usize::from(pressed(egui::Key::ArrowUp)) as isize;
    let next = typed(ctx, lit, options).unwrap_or_else(|| lit.saturating_add_signed(step).min(options.len() - 1));
    if next != lit {
        out.lit.store(next, Ordering::Relaxed);
        ctx.request_repaint_of(out.popup.viewport());
    }
    let enter = !opening && (pressed(egui::Key::Enter) || pressed(egui::Key::Space));
    let picked = Some(out.picked.load(Ordering::Relaxed)).filter(|i| *i < options.len()).or(enter.then_some(next));
    let list = Rect::from_min_size(egui::pos2(over.left(), top_over(at, over)), list_size(over, options.len()));
    let moved = out.popup.moved(ctx, list);
    let elsewhere = !ctx.input(|i| i.focused);
    let away = ctx.input(|i| i.pointer.any_pressed()) && !resp.contains_pointer();
    let leave = !opening && (resp.clicked() || away || pressed(egui::Key::Escape) || pressed(egui::Key::Tab) || moved || elsewhere);
    let names: Vec<_> = options.iter().map(|o| Choice { value: (), name: o.name.clone(), sample: o.sample }).collect();
    let (lit, chosen, popup) = (out.lit.clone(), out.picked.clone(), out.popup.clone());
    let draw: popup::Draw = Arc::new(move |ui| {
        let id = ui.id().with("rows");
        let all = ui.max_rect();
        let moved = ui.input(|i| i.pointer.is_moving());
        let pressed = rows(ui, id, all, at, Some(lit.load(Ordering::Relaxed)), &names, |i, r| {
            // El ratón quieto no le quita el sitio a las flechas del teclado.
            if r.hovered() && moved {
                lit.store(i, Ordering::Relaxed);
            }
        });
        if let Some(i) = pressed {
            chosen.store(i, Ordering::Relaxed);
            ui.ctx().request_repaint_of(egui::ViewportId::ROOT);
            popup.let_go();
        }
        popup.unfold(ui, row_at(all, at));
    });
    if picked.is_some() || leave {
        if let Some(i) = picked {
            out.picked.store(i, Ordering::Relaxed);
        }
        let row = row_at(Rect::from_min_size(egui::Pos2::ZERO, list.size()), at);
        out.popup.leave(ctx, list.size(), draw, row, slide(at, picked), !moved);
        return Some((picked, true));
    }
    out.popup.show(ctx, list.size(), draw).then_some((None, false))
}

/// La lista, mientras esté abierta. Devuelve la opción pulsada.
fn list<T>(ui: &egui::Ui, id: egui::Id, resp: &egui::Response, over: Rect, at: usize, options: &[Choice<T>]) -> Option<usize> {
    let ctx = ui.ctx();
    let id = id.with("list");
    // Se guarda cuándo se dibujó por última vez: al cambiar de página queda cerrada.
    let now = ctx.cumulative_pass_nr();
    let was_open = ctx.data(|d| d.get_temp::<u64>(id)).is_some_and(|last| now <= last + 1);
    if !resp.clicked() && !was_open {
        return None;
    }
    let room = theme::room(ctx);
    let top = list_top(at, options.len(), over, room);
    let size = list_size(over, options.len());
    let out_id = id.with("outside");
    if !was_open {
        // Si dentro no puede salir sobre el nombre, fuera sí, siempre que quepa en la pantalla.
        let wanted = Rect::from_min_size(egui::pos2(over.left(), top_over(at, over)), size);
        let place = (top != wanted.top()).then(|| popup::place(ctx, wanted)).flatten();
        let new = place.map(|p| Outside { popup: Popup::new(ctx, p, size, row_at(Rect::from_min_size(egui::Pos2::ZERO, size), at)), lit: Arc::new(AtomicUsize::new(at)), picked: Arc::new(AtomicUsize::new(NONE)) });
        ctx.data_mut(|d| d.insert_temp(out_id, new));
    }
    if let Some(out) = ctx.data(|d| d.get_temp::<Option<Outside>>(out_id)).flatten() {
        if let Some((picked, close)) = outside(ui, resp, over, at, options, !was_open, &out) {
            ctx.data_mut(|d| if close { d.remove::<u64>(id) } else { d.insert_temp(id, now) });
            return picked;
        }
        // Windows no la abrió: sigue por dentro.
        ctx.data_mut(|d| d.insert_temp(out_id, None::<Outside>));
    }
    if was_open {
        let from = ctx.memory(|m| (0..options.len()).find(|i| m.has_focus(id.with(i)))).unwrap_or(at);
        if let Some(i) = typed(ctx, from, options) {
            ctx.memory_mut(|m| m.request_focus(id.with(i)));
        }
    }
    let mut picked = None;
    // Solo si la ventana es diminuta se corre algo más.
    let area = egui::Area::new(id).order(egui::Order::Foreground).fixed_pos(egui::pos2(over.left(), top)).constrain_to(room).fade_in(motion::list_times(ctx).0 <= 0.0).show(ctx, |ui| {
        // El hueco permitido también recorta: sin esto se comería el borde de la lista.
        ui.set_clip_rect(ctx.screen_rect());
        let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
        ui.painter().rect(rect, theme::CARD_RADIUS, theme::colors().control, Stroke::new(1.0_f32, theme::list_edge()));
        picked = rows(ui, id, rect, at, None, options, |i, r| {
            if !was_open && i == at {
                r.request_focus();
            }
        });
    });
    let leave = was_open && (resp.clicked() || area.response.clicked_elsewhere() || ctx.input(|i| i.key_pressed(egui::Key::Escape)));
    let rect = area.response.rect;
    let from = grows_from(rect, over, at);
    // Si va aparte del nombre, solo se recoge en su borde.
    let down = if from == row_at(rect, at) { slide(at, picked) } else { 0.0 };
    motion::list(ctx, id, area.response.layer_id, rect, from, (picked.is_some() || leave).then_some(down));
    if picked.is_some() || leave {
        ctx.data_mut(|d| d.remove::<u64>(id));
        if !area.response.clicked_elsewhere() {
            resp.request_focus();
        }
    } else {
        ctx.data_mut(|d| d.insert_temp(id, now));
    }
    picked
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{pos2, Event, PointerButton};

    /// Selector de cinco opciones en una ventana de 600 x 400.
    struct Bench {
        ctx: egui::Context,
        value: usize,
        place: Rect,
    }

    impl Bench {
        fn new(value: usize) -> Self {
            let mut b = Self { ctx: egui::Context::default(), value, place: Rect::NOTHING };
            b.frame(vec![], true);
            b
        }

        /// `visible`: si se está viendo la página del selector.
        fn frame(&mut self, events: Vec<Event>, visible: bool) {
            let options: Vec<_> = (0..5).map(|i| Choice::new(i, format!("Opción {i}"))).collect();
            let screen = Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(600.0, 400.0));
            let ctx = self.ctx.clone();
            let _ = ctx.run(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    ui.add_space(180.0);
                    if visible {
                        self.place = Rect::from_min_size(ui.cursor().min, Vec2::new(WIDTH, theme::CONTROL_H));
                        if let Some(v) = show(ui, "Prueba", WIDTH, self.value, &options) {
                            self.value = v;
                        }
                    }
                });
            });
        }

        fn click(&mut self, at: egui::Pos2) {
            let button = |pressed| Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Default::default() };
            self.frame(vec![Event::PointerMoved(at)], true);
            self.frame(vec![button(true)], true);
            self.frame(vec![button(false)], true);
            self.frame(vec![], true);
        }

        fn open(&self) -> bool {
            self.ctx.memory(|m| m.layer_id_at(self.place.center())).is_some_and(|l| l.order == egui::Order::Foreground)
        }
    }

    #[test]
    fn arrows_go_around() {
        let mut b = Bench::new(3);
        let (left, right) = (b.place.left_center() + Vec2::new(10.0, 0.0), b.place.right_center() - Vec2::new(10.0, 0.0));
        for (at, expect) in [(right, 4), (right, 0), (left, 4), (left, 3)] {
            b.click(at);
            assert_eq!(b.value, expect);
        }
    }

    #[test]
    fn near_the_edge_the_list_keeps_away_from_the_window_bar() {
        let ctx = egui::Context::default();
        let mut place = Rect::NOTHING;
        let mut frame = |events: Vec<Event>| {
            let options: Vec<_> = (0..5).map(|i| Choice::new(i, format!("Opción {i}"))).collect();
            let screen = Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(600.0, 400.0));
            let out = ctx.run(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ctx| {
                egui::TopBottomPanel::top("barra").exact_height(48.0).show(ctx, |_| {});
                egui::CentralPanel::default().show(ctx, |ui| {
                    place = Rect::from_min_size(ui.cursor().min, Vec2::new(WIDTH, theme::CONTROL_H));
                    show(ui, "Prueba", WIDTH, 4, &options);
                });
            });
            let rows: Vec<_> = out.shapes.iter().filter_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.text().starts_with("Opción") => Some((t.galley.text().to_owned(), t.visual_bounding_rect().center().y)),
                _ => None,
            }).collect();
            (place.center(), rows)
        };
        let at = frame(vec![]).0;
        let button = |pressed| Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Default::default() };
        frame(vec![Event::PointerMoved(at)]);
        frame(vec![button(true)]);
        frame(vec![button(false)]);
        // Que acabe de abrirse.
        for _ in 0..40 {
            frame(vec![]);
        }
        // El nombre del propio selector se dibuja antes que la lista.
        let rows = frame(vec![]).1.split_off(1);
        assert!(rows.iter().all(|r| r.1 > 60.0), "ninguna bajo la barra: {rows:?}");
        let names: Vec<_> = rows.iter().map(|r| r.0.as_str()).collect();
        assert_eq!(names, ["Opción 0", "Opción 1", "Opción 2", "Opción 3", "Opción 4"], "el orden no cambia");
        assert!(rows[0].1 > at.y + theme::CONTROL_H / 2.0, "debajo del nombre, que sigue a la vista: {rows:?}, {at:?}");
        // Con el nombre a la vista, pulsarlo otra vez la cierra.
        frame(vec![button(true)]);
        frame(vec![button(false)]);
        for _ in 0..40 {
            frame(vec![]);
        }
        assert_eq!(frame(vec![]).1.len(), 1);
    }

    #[test]
    fn the_list_opens_over_the_name_only_if_it_fits() {
        let room = Rect::from_min_max(pos2(0.0, 50.0), pos2(600.0, 800.0));
        let name = |y: f32| Rect::from_center_size(pos2(100.0, y), Vec2::new(200.0, 40.0));
        // Con sitio: la elegida, sobre el nombre.
        assert_eq!(list_top(3, 6, name(400.0), room), 400.0 - 3.5 * ROW_H - LIST_PAD);
        // Pegado arriba: siempre en el mismo sitio, también con la primera.
        for at in 0..6 {
            assert_eq!(list_top(at, 6, name(75.0), room), 99.0);
        }
        // Cabe con esta, aunque no cabría con la última.
        assert_eq!(list_top(1, 6, name(140.0), room), 140.0 - 1.5 * ROW_H - LIST_PAD);
        assert_eq!(list_top(5, 6, name(140.0), room), 164.0);
        // Pegado abajo: encima del nombre, sin taparlo.
        assert!(list_top(0, 6, name(770.0), room) + 6.0 * ROW_H + 2.0 * LIST_PAD < 750.0);
    }

    #[test]
    fn the_list_opens_over_the_chosen_option() {
        let mut b = Bench::new(2);
        let center = b.place.center();
        b.click(center);
        b.click(center);
        assert_eq!(b.value, 2, "la elegida está justo debajo del ratón");
        for (from, rows, expect) in [(2, -1.0, 1), (1, 2.0, 3), (3, -3.0, 0)] {
            assert_eq!(b.value, from);
            b.click(center);
            b.click(center + Vec2::new(0.0, rows * ROW_H));
            assert_eq!(b.value, expect);
        }
    }

    #[test]
    fn a_letter_goes_to_the_next_option_that_starts_with_it() {
        let names = ["Más reciente", "Nombre", "Tamaño", "Más antiguo", "Ámbar", "50 %"];
        let options: Vec<_> = names.iter().enumerate().map(|(i, n)| Choice::new(i, (*n).to_owned())).collect();
        let ctx = egui::Context::default();
        let go = |from: usize, key: &str| {
            let mut to = None;
            let events = vec![Event::Text(key.into())];
            let _ = ctx.run(egui::RawInput { events, ..Default::default() }, |ctx| to = typed(ctx, from, &options));
            to
        };
        assert_eq!((go(0, "t"), go(0, "m"), go(3, "M")), (Some(2), Some(3), Some(0)));
        assert_eq!((go(0, "a"), go(4, "5"), go(1, "z"), go(1, " ")), (Some(4), Some(5), None, None));
        // En la lista de verdad: letra e Intro. Todas empiezan igual, así que pasa a la siguiente.
        let mut b = Bench::new(2);
        b.click(b.place.center());
        b.frame(vec![Event::Text("o".into())], true);
        assert_eq!((b.value, b.open()), (2, true), "solo señala");
        let enter = |pressed| Event::Key { key: egui::Key::Enter, physical_key: None, pressed, repeat: false, modifiers: Default::default() };
        b.frame(vec![enter(true)], true);
        b.frame(vec![enter(false)], true);
        assert_eq!(b.value, 3);
    }

    #[test]
    fn a_very_quick_click_opens_it_and_it_stays() {
        let mut b = Bench::new(2);
        let at = b.place.center();
        let button = |pressed| Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Default::default() };
        b.frame(vec![Event::PointerMoved(at), button(true), button(false)], true);
        for _ in 0..5 {
            b.frame(vec![], true);
            assert!(b.open());
        }
    }

    #[test]
    fn the_list_closes_without_changing_anything() {
        let mut b = Bench::new(2);
        let center = b.place.center();
        let row_above = center - Vec2::new(0.0, ROW_H);
        // Fuera de la lista.
        b.click(center);
        assert!(b.open());
        b.click(pos2(580.0, 20.0));
        b.click(row_above);
        assert_eq!(b.value, 2);
        // Esc.
        b.click(center);
        b.frame(vec![Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() }], true);
        b.click(row_above);
        assert_eq!(b.value, 2);
        // Al volver a la página sigue cerrada.
        b.click(center);
        b.frame(vec![], false);
        b.frame(vec![], false);
        b.frame(vec![], true);
        b.click(row_above);
        assert_eq!(b.value, 2);
    }
}
