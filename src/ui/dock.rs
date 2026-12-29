//! Lo que rodea a la página: el menú (en cualquiera de los cuatro lados) y la tarjeta de
//! atajos y discos. Se abren por encima, sin mover la página, y solo una cosa a la vez.

use std::path::PathBuf;

use eframe::egui::{self, pos2, vec2, Color32, Id, Order, Rect, Sense, Stroke};
use egui_phosphor::regular as icon;

use super::drives::{self, Disks};
use super::shortcuts::{self, Lists, Look, ShortcutsUi, Side};
use super::{motion, theme};
use crate::core::effects::Fx;
use super::window_bar::{self, WindowBar};
use crate::core::i18n::t;
use crate::core::interface::{Interface, MenuPlace, PanelView, Zones, PANEL_MAX, PANEL_MIN};
use crate::core::preflight::SpaceForecast;
use crate::core::volume::Disk;

/// Aire entre las piezas y con los bordes.
const PAD: f32 = 8.0;
const GAP: f32 = 4.0;
/// Menú de pie: solo iconos y con nombres.
const MENU_SHUT: f32 = theme::CONTROL_H + 2.0 * PAD;
const MENU_OPEN: f32 = 200.0;
/// Tarjeta cerrada.
const CARD_SHUT: f32 = theme::CONTROL_H;
/// Lo que la página necesita: si no queda, lo que está siempre abierto se encoge.
const PAGE_MIN: f32 = 644.0;
const EDGE_GRIP: f32 = 8.0;
const ANIMATION: f32 = 0.16;
/// Lo que tarda el menú en irse por un borde y entrar por otro.
const MOVE: f32 = 0.26;
/// Lo que tarda la tarjeta en hundirse por su borde, y luego en salir por el otro.
const SINK: f32 = 0.18;

/// Una página del menú. `badge`: número de avisos (0 = nada).
pub struct Item<'a> {
    pub icon: &'a str,
    pub name: &'a str,
    pub badge: usize,
    /// Su combinación de teclas.
    pub keys: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Zone {
    Menu,
    Card,
}

/// Qué está abierto por tener el ratón (o el teclado) encima.
#[derive(Default)]
struct Attention {
    open: Option<Zone>,
    /// A qué se quiere cambiar y cuándo.
    wish: Option<(Option<Zone>, f64)>,
    /// Se cerró a propósito con el ratón encima: no se abre hasta que salga.
    dismissed: Option<Zone>,
}

impl Attention {
    fn dismiss(&mut self, zone: Zone) {
        *self = Self { dismissed: Some(zone), ..Self::default() };
    }

    /// `hold`: hay algo a medias (se está arrastrando un borde), no cambies nada.
    /// Devuelve los segundos que faltan para el próximo cambio.
    fn step(&mut self, now: f64, under: Option<Zone>, hold: bool) -> Option<f64> {
        let under = if under.is_some() && under == self.dismissed {
            None
        } else {
            self.dismissed = None;
            under
        };
        if hold || under == self.open {
            self.wish = None;
            return None;
        }
        // Cruzar el menú de paso no lo abre, y salirse un píxel no lo cierra.
        let wait = match under {
            Some(Zone::Card) => 0.15,
            Some(_) => 0.22,
            None => 0.38,
        };
        let due = match self.wish {
            Some((zone, due)) if zone == under => due,
            _ => now + wait,
        };
        if now >= due {
            self.open = under;
            self.wish = None;
            return None;
        }
        self.wish = Some((under, due));
        Some(due - now)
    }
}

/// Lo que cabe en una ventana de este ancho.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Fit {
    /// Ancho reservado al menú de pie y a la tarjeta (0 si no llevan sitio propio).
    menu: f32,
    card: f32,
    names: bool,
    card_open: bool,
}

fn fit(i: &Interface, width: f32, card_away: bool) -> Fit {
    let has_card = i.panel != PanelView::Hidden && !card_away;
    let shut = if has_card { PAD + CARD_SHUT } else { 0.0 };
    let beside = i.menu.beside();
    // Acostado, el sitio de los nombres se mira al dibujarlo.
    let names = i.names && (!beside || width - MENU_OPEN - shut >= PAGE_MIN);
    let menu = match (beside, names) {
        (false, _) => 0.0,
        (true, false) => MENU_SHUT,
        (true, true) => MENU_OPEN,
    };
    let card_open = has_card && i.panel == PanelView::Always && width - menu - PAD - i.panel_width >= PAGE_MIN;
    Fit { menu, card: if card_open { PAD + i.panel_width } else { shut }, names, card_open }
}

/// Dónde se suelta la tarjeta: a qué lado y a qué altura (parte del sitio libre).
fn docked(card: Rect, body: Rect) -> (bool, f32) {
    let room = body.height() - card.height() - 2.0 * PAD;
    let y = if room > 0.0 { ((card.top() - body.top() - PAD) / room).clamp(0.0, 1.0) } else { 0.0 };
    (card.center().x > body.center().x, y)
}

/// Dónde empiezan las pestañas acostadas. `anchor`: la que se señaló y su sitio, que no
/// se mueve al abrirse las demás.
fn tabs_start(widths: &[f32], anchor: Option<(usize, f32)>, center: f32, limits: (f32, f32)) -> f32 {
    let total = widths.iter().sum::<f32>() + GAP * (widths.len().max(1) - 1) as f32;
    let start = match anchor {
        Some((i, x)) => x - widths[..i].iter().sum::<f32>() - GAP * i as f32,
        None => center - total / 2.0,
    };
    start.min(limits.1 - total).max(limits.0)
}

/// «Desde», «Hacia» o «Discos», con lo que mide.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Part {
    /// Su puesto en `Zones`.
    index: usize,
    /// Alto de todo su contenido y de una sola fila (su mínimo).
    content: f32,
    row: f32,
    /// Lo que se ve sin desplazar.
    shown: f32,
}

const TITLE_H: f32 = theme::ROW_H;
/// Línea entre dos zonas: se arrastra para cambiar el alto de la de arriba.
const LINE_H: f32 = 16.0;

/// Alto que ocupan las zonas, con sus títulos y líneas.
fn total(parts: &[Part]) -> f32 {
    parts.iter().map(|p| TITLE_H + p.shown).sum::<f32>() + LINE_H * parts.len().saturating_sub(1) as f32
}

/// Reparte `room` entre las zonas: todas enseñan al menos una fila, luego mandan las que
/// tienen un alto elegido, y el resto se reparte a partes iguales entre las demás.
fn share(parts: &mut [Part], set: &Zones, room: f32) {
    let fixed = TITLE_H * parts.len() as f32 + LINE_H * parts.len().saturating_sub(1) as f32;
    let least: f32 = parts.iter().map(|p| p.row.min(p.content)).sum();
    let mut left = (room - fixed - least).max(0.0);
    let squeeze = ((room - fixed) / least.max(1.0)).clamp(0.0, 1.0);
    for p in parts.iter_mut() {
        p.shown = p.row.min(p.content) * squeeze;
        if let Some(h) = set[p.index] {
            let more = (h.min(p.content) - p.shown).clamp(0.0, left);
            p.shown += more;
            left -= more;
        }
    }
    let mut free: Vec<&mut Part> = parts.iter_mut().filter(|p| set[p.index].is_none()).collect();
    free.sort_by(|a, b| (a.content - a.shown).total_cmp(&(b.content - b.shown)));
    let count = free.len();
    for (n, p) in free.into_iter().enumerate() {
        let more = (p.content - p.shown).clamp(0.0, left / (count - n) as f32);
        p.shown += more;
        left -= more;
    }
}

/// Lo que se enseña en las zonas.
struct Inside<'a> {
    lists: &'a mut Lists,
    disks: &'a [Disk],
    forecast: &'a [SpaceForecast],
    look: Look,
    drives: drives::Look,
    /// Las letras a la derecha, donde están con la tarjeta cerrada.
    flip: bool,
    /// No está cambiando de alto: si no, asomaría la barrita de desplazarse.
    still: bool,
}

/// Se está arrastrando una línea entre zonas, o se acaba de soltar.
#[derive(Clone, Copy, Default, PartialEq)]
struct Pull {
    active: bool,
    done: bool,
}

/// Lo que pasó en un fotograma.
#[derive(Default)]
pub struct Outcome {
    pub page: Option<usize>,
    pub shortcut: Option<(Side, PathBuf)>,
    /// Hay que guardar los ajustes.
    pub save: bool,
}

pub struct Dock {
    pub disks: Disks,
    shortcuts: ShortcutsUi,
    attention: Attention,
    /// La tarjeta, abierta a propósito con las teclas.
    pinned: bool,
    /// «Siempre a la vista», pero guardada con las teclas.
    away: bool,
    /// Esquina de la tarjeta mientras se arrastra.
    moving: Option<egui::Pos2>,
    anchor: Option<(usize, f32)>,
    /// Zona entre las barras de arriba y de abajo.
    body: Rect,
    tabs: Rect,
    /// Ancho de las pestañas con todos sus nombres.
    tabs_full: f32,
    /// Borde de arriba mientras se cambia el alto de una zona: quieto bajo el ratón.
    hold: Option<f32>,
    /// Lo que se le reserva al menú de pie; al irse, conserva lo que medía.
    side: f32,
    /// Lado en el que se ve la tarjeta (al cambiarlo, antes se hunde en el que estaba) y si estaba abierta.
    card_right: bool,
    card_open: bool,
    seen: PanelView,
}

/// Cuánto hay del menú en ese sitio (de 0.0 a 1.0): al cambiarlo, sale por su borde mientras entra por el otro.
fn there(ctx: &egui::Context, i: &Interface, place: MenuPlace) -> f32 {
    theme::ease_in(ctx, Id::new(("menu_at", place as u8)), i.menu == place, MOVE)
}

/// Lo que se pulsa en el menú que se está yendo ya no vale: es el otro el que manda.
fn page_id(here: bool, n: usize) -> Id {
    Id::new((if here { "page" } else { "page_gone" }, n))
}

fn menu_layer() -> egui::LayerId {
    egui::LayerId::new(Order::Middle, Id::new("menu"))
}
fn card_layer() -> egui::LayerId {
    egui::LayerId::new(Order::Middle, Id::new("card"))
}

impl Dock {
    pub fn new(i: &Interface) -> Self {
        Self {
            disks: Disks::default(),
            shortcuts: ShortcutsUi::default(),
            attention: Attention::default(),
            pinned: false,
            away: false,
            moving: None,
            anchor: None,
            body: Rect::ZERO,
            tabs: Rect::NOTHING,
            tabs_full: 0.0,
            hold: None,
            side: 0.0,
            card_right: i.panel_right,
            card_open: false,
            seen: i.panel,
        }
    }

    /// Se pulsó la combinación de teclas: enseña o guarda los atajos y discos.
    pub fn toggle(&mut self, i: &Interface) {
        if i.panel == PanelView::Always {
            self.away = !self.away;
        } else if self.pinned || self.attention.open == Some(Zone::Card) {
            self.put_away();
        } else {
            self.pinned = true;
        }
    }

    fn put_away(&mut self) {
        self.pinned = false;
        self.attention.dismiss(Zone::Card);
    }

    /// Las barras y el sitio reservado a los lados. Va antes que la página.
    pub fn bars(&mut self, ctx: &egui::Context, bar: Option<&WindowBar>, note: Option<&str>, items: &[Item], selected: usize, i: &Interface) -> Option<usize> {
        self.disks.poll(ctx);
        self.look_around(ctx);
        self.tabs = Rect::NOTHING;
        let mut page = None;
        let (top, bottom) = (there(ctx, i, MenuPlace::Top), there(ctx, i, MenuPlace::Bottom));
        if bar.is_some() || top > 0.0 {
            // La barra de la ventana se queda; sin ella, la de arriba se va con el menú.
            let (height, up) = if bar.is_some() { (window_bar::HEIGHT, 1.0 - top) } else { (window_bar::HEIGHT * top, 0.0) };
            window_bar::show(ctx, bar, note, (i.menu == MenuPlace::Top).then_some(self.tabs_full), height, |ui, room| {
                if top > 0.0 {
                    let room = room.with_min_y(room.bottom() - window_bar::HEIGHT).translate(vec2(0.0, -up * window_bar::HEIGHT));
                    page = self.tabs(ui, room, items, selected, i, MenuPlace::Top);
                }
                [self.tabs]
            });
        }
        if bottom > 0.0 {
            egui::TopBottomPanel::bottom("menu_bar").exact_height(window_bar::HEIGHT * bottom).show_separator_line(false).frame(surface()).show(ctx, |ui| {
                let all = ui.max_rect();
                let all = all.with_max_y(all.top() + window_bar::HEIGHT);
                ui.painter().hline(all.x_range(), all.top(), line());
                page = page.or(self.tabs(ui, all.shrink2(vec2(PAD, 0.0)), items, selected, i, MenuPlace::Bottom));
            });
        }
        self.body = ctx.available_rect();
        let f = fit(i, self.body.width(), self.away);
        if i.menu.beside() {
            self.side = egui::lerp(MENU_SHUT..=MENU_OPEN, theme::ease_in(ctx, Id::new("names_room"), f.names, ANIMATION));
        }
        // La página se estira hasta su nuevo sitio a la vez que se mueve lo que se lo deja.
        let card = |right: bool| {
            let room = Rect::from_min_max(pos2(0.0, 0.0), pos2(if right == i.panel_right { f.card } else { 0.0 }, 0.0));
            motion::cross(ctx, Id::new(("card_room", right)), (i.panel as u8, i.panel_right, f.card_open, self.away), room).right()
        };
        let reserve = |name: &'static str, right: bool, width: f32, frame: egui::Frame| {
            if width > 0.0 {
                let id = Id::new((name, right));
                let panel = if right { egui::SidePanel::right(id) } else { egui::SidePanel::left(id) };
                panel.exact_width(width).resizable(false).show_separator_line(false).frame(frame).show(ctx, |ui| ui.allocate_space(ui.available_size()));
            }
        };
        for (right, place) in [(false, MenuPlace::Left), (true, MenuPlace::Right)] {
            reserve("menu_room", right, self.side * there(ctx, i, place), surface());
            reserve("card_room", right, card(right), egui::Frame::none().fill(theme::colors().bg));
        }
        page
    }

    /// Qué hay bajo el ratón o con el teclado, y qué abre eso.
    fn look_around(&mut self, ctx: &egui::Context) {
        let zone_at = |layer: Option<egui::LayerId>, at: egui::Pos2| {
            if layer == Some(menu_layer()) || self.tabs.contains(at) {
                Some(Zone::Menu)
            } else {
                (layer == Some(card_layer())).then_some(Zone::Card)
            }
        };
        let mouse = ctx.pointer_hover_pos().and_then(|at| zone_at(ctx.layer_id_at(at), at));
        let focus = ctx.memory(|m| m.focused()).and_then(|id| ctx.read_response(id));
        let under = mouse.or_else(|| focus.and_then(|r| zone_at(Some(r.layer_id), r.rect.center())));
        // Con un atajo en la mano, la tarjeta se quita de en medio al salir de ella.
        let hold = self.moving.is_some() || ctx.input(|i| i.pointer.any_down()) && !shortcuts::dragging(ctx);
        let before = self.attention.open;
        if let Some(wait) = self.attention.step(ctx.input(|i| i.time), under, hold) {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(wait));
        }
        if self.attention.open != before {
            ctx.request_repaint();
        }
    }

    /// El menú acostado, con las pestañas centradas. `place`: dónde está; si ya no es el elegido, se está yendo.
    fn tabs(&mut self, ui: &mut egui::Ui, room: Rect, items: &[Item], selected: usize, i: &Interface, place: MenuPlace) -> Option<usize> {
        let here = i.menu == place;
        let mid = room.center().y;
        let right = room.right();
        let font = egui::FontId::proportional(theme::SIZE_BODY);
        let full: Vec<f32> = items
            .iter()
            .map(|it| {
                let text = |s: &str| ui.painter().layout_no_wrap(s.to_owned(), font.clone(), Color32::WHITE).size().x;
                theme::CONTROL_H + text(it.name) + 12.0 + if it.badge > 0 { text(&it.badge.to_string()) + PAD } else { 0.0 }
            })
            .collect();
        self.tabs_full = full.iter().sum::<f32>() + GAP * (items.len() - 1) as f32;
        let fits = self.tabs_full <= right - room.left();
        let open = fits && (i.names || here && self.attention.open == Some(Zone::Menu));
        let part = theme::ease_in(ui.ctx(), Id::new(("tabs_open", place as u8)), open, ANIMATION);
        let widths: Vec<f32> = full
            .iter()
            .enumerate()
            .map(|(n, w)| egui::lerp((if n == selected { *w } else { theme::CONTROL_H })..=*w, part))
            .collect();
        if here && (part == 0.0 && !open || i.names) {
            self.anchor = None;
        }
        let spread = |anchor| {
            let mut x = tabs_start(&widths, anchor, ui.ctx().screen_rect().center().x, (room.left(), right));
            let rects: Vec<Rect> = widths
                .iter()
                .map(|w| {
                    let r = Rect::from_min_size(pos2(x, mid - theme::CONTROL_H / 2.0), vec2(*w, theme::CONTROL_H));
                    x += w + GAP;
                    r
                })
                .collect();
            rects
        };
        let mut rects = spread(self.anchor);
        if here && open && self.anchor.is_none() && !i.names {
            self.anchor = ui.ctx().pointer_hover_pos().and_then(|p| rects.iter().position(|r| r.contains(p))).map(|n| (n, rects[n].left()));
            rects = spread(self.anchor);
        }
        if here {
            self.tabs = rects.iter().copied().reduce(Rect::union).unwrap_or(Rect::NOTHING);
        }
        let mut page = None;
        if let Some(rect) = rects.get(selected) {
            nav_mark(ui, place, selected, *rect);
        }
        for (n, (it, rect)) in items.iter().zip(rects).enumerate() {
            let shown = if n == selected { 1.0 } else { part };
            let resp = nav(ui, rect, page_id(here, n), it, n == selected, shown);
            if here && resp.clicked() {
                page = Some(n);
            }
            resp.on_hover_text(if fits { it.keys.clone() } else { format!("{} ({})", it.name, it.keys) });
        }
        page
    }

    /// Lo que flota sobre la página: menú de pie y tarjeta. Va al final.
    pub fn float(
        &mut self,
        ctx: &egui::Context,
        items: &[Item],
        selected: usize,
        i: &mut Interface,
        lists: &mut Lists,
        forecast: &[SpaceForecast],
    ) -> Outcome {
        let mut out = Outcome::default();
        let before = lists.clone();
        let f = fit(i, self.body.width(), self.away);
        let menu = [MenuPlace::Left, MenuPlace::Right].map(|place| {
            let (width, page) = self.side_menu(ctx, items, selected, i, f, place);
            out.page = out.page.or(page);
            width
        });
        // Mientras se va, aún se dibuja.
        let gone = self.gone(i);
        let up = |on: bool| theme::ease_in(ctx, Id::new("card_there"), on, SINK);
        let mut there = up(!gone && self.card_right == i.panel_right);
        if there <= 0.0 && self.card_right != i.panel_right {
            self.card_right = i.panel_right;
            there = up(!gone);
        }
        if !gone || there > 0.0 {
            self.card(ctx, i, lists, forecast, menu, there, f, &mut out);
        }
        if (self.pinned || self.moving.is_some()) && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            self.put_away();
            self.moving = None;
        }
        if i.panel != self.seen {
            self.pinned = false;
            self.away = false;
        }
        self.seen = i.panel;
        shortcuts::ghost(ctx);
        out.save |= *lists != before;
        out
    }

    /// La tarjeta no debe verse.
    fn gone(&self, i: &Interface) -> bool {
        match i.panel {
            PanelView::Hidden => !self.pinned,
            PanelView::Always => self.away,
            PanelView::Hover => false,
        }
    }

    /// El menú de pie de un lado. Devuelve lo que ocupa ahora mismo y la página que se pulsó.
    fn side_menu(&mut self, ctx: &egui::Context, items: &[Item], selected: usize, i: &Interface, f: Fit, place: MenuPlace) -> (f32, Option<usize>) {
        let there = there(ctx, i, place);
        if there <= 0.0 {
            return (0.0, None);
        }
        let here = i.menu == place;
        let open = f.names || here && self.attention.open == Some(Zone::Menu);
        let part = theme::ease_in(ctx, Id::new(("menu_open", place as u8)), open, ANIMATION);
        let width = egui::lerp(MENU_SHUT..=MENU_OPEN, part);
        let right = place == MenuPlace::Right;
        let rect = beside(self.body, right, -width * (1.0 - there), width);
        let layer = if here { menu_layer() } else { egui::LayerId::new(Order::Middle, Id::new("menu_gone")) };
        let mut page = None;
        floating(ctx, layer, rect, |ui| {
            ui.painter().rect_filled(rect, 0.0, theme::colors().surface);
            ui.painter().vline(if right { rect.left() } else { rect.right() }, rect.y_range(), line());
            let row = |n: usize| {
                let top = rect.top() + PAD + n as f32 * (theme::CONTROL_H + GAP);
                Rect::from_min_size(pos2(rect.left() + PAD, top), vec2(width - 2.0 * PAD, theme::CONTROL_H))
            };
            nav_mark(ui, place, selected, row(selected));
            for (n, it) in items.iter().enumerate() {
                let resp = nav(ui, row(n), page_id(here, n), it, n == selected, part);
                if here && resp.clicked() {
                    page = Some(n);
                }
                if resp.hovered() && part >= 1.0 && there >= 1.0 {
                    key_tag(ctx, if right { rect.left() } else { rect.right() }, right, row(n).center().y, &it.keys);
                }
            }
        });
        (width * there, page)
    }

    /// `menu`: lo que ocupa el menú a cada lado. `there`: cuánto ha salido de su borde.
    #[allow(clippy::too_many_arguments)]
    fn card(&mut self, ctx: &egui::Context, i: &mut Interface, lists: &mut Lists, forecast: &[SpaceForecast], menu: [f32; 2], there: f32, f: Fit, out: &mut Outcome) {
        const HEAD: f32 = theme::ROW_H;
        // Se hunde como estaba, abierta o cerrada.
        if !self.gone(i) {
            self.card_open = f.card_open || self.pinned || self.moving.is_some() || self.attention.open == Some(Zone::Card);
        }
        let open = self.card_open;
        // Si solo se ve con las teclas, no tiene forma cerrada: sale ya entera.
        let part = if i.panel == PanelView::Hidden { f32::from(u8::from(open)) } else { theme::ease_in(ctx, Id::new("card_open"), open, ANIMATION) };
        // Al cerrarse, su borde va tapando lo de dentro, igual que lo descubrió.
        let whole = open || part > 0.0;
        let disks = self.disks.list().to_vec();
        let room = (self.body.height() - 2.0 * PAD).max(0.0);
        let extra = HEAD + 2.0 * PAD + GAP;
        let inside = i.panel_width - 2.0 * PAD;
        // En cuadrícula, cerrada enseña una fila de casillas apilada en el mismo alto.
        let stacked = |row: f32| row / shortcuts::columns(inside) as f32;
        let (look, drives) = match (whole, i.shortcuts_grid, i.drives_grid) {
            (true, list, disks) => (if list { Look::Icons } else { Look::List }, if disks { drives::Look::Grid } else { drives::Look::Rows }),
            (false, list, disks) => (
                Look::Badges(if list { stacked(shortcuts::CELL.y) } else { theme::ROW_H }),
                drives::Look::Strip(if disks { stacked(drives::DISK_H) } else { drives::DISK_H }),
            ),
        };
        let mut content = Inside { lists, disks: &disks, forecast, look, drives, flip: self.card_right, still: true };
        let mut parts = self.parts(&mut content, i, inside, room - extra);
        // Al pasar de lista a cuadrícula, cada zona va poco a poco a su nuevo alto.
        let changing = [("shortcuts_grid", i.shortcuts_grid), ("drives_grid", i.drives_grid)].map(|(id, grid)| {
            let end = f32::from(u8::from(grid));
            (motion::follow(ctx, Id::new(id), end, motion::time(ctx, Fx::Base, 0.22), 0.0) - end).abs()
        });
        let left = changing[0].max(changing[1]);
        content.still = left <= 0.0;
        if left > 0.0 {
            let mut old = i.clone();
            old.shortcuts_grid ^= changing[0] > 0.0;
            old.drives_grid ^= changing[1] > 0.0;
            for (p, old) in parts.iter_mut().zip(self.parts(&mut content, &old, inside, room - extra)) {
                p.shown = egui::lerp(p.shown..=old.shown, left);
            }
        }
        // Abierta y cerrada mide lo mismo de alto: solo se ensancha, y nada se mueve bajo el ratón.
        let size = vec2(egui::lerp(CARD_SHUT..=i.panel_width, part), (total(&parts) + extra).min(room));
        let right = self.card_right;
        let taken = menu[usize::from(right)];
        let column = beside(self.body, right, taken + PAD - (1.0 - there) * (size.x + PAD), size.x);
        let top = self.held(size.y).unwrap_or(self.body.top() + PAD + i.panel_y * (room - size.y));
        let docked_at = pos2(column.left(), top);
        // Al soltarla, va desde ahí hasta su sitio.
        let rect = motion::cross(ctx, Id::new("card_at"), self.moving.is_some(), Rect::from_min_size(self.moving.unwrap_or(docked_at), size));
        if self.moving.is_some() {
            // Señala el lado donde quedará.
            let side = docked(rect, self.body).0;
            let mark = beside(self.body, side, menu[usize::from(side)], 4.0);
            ctx.layer_painter(egui::LayerId::new(Order::Middle, Id::new("card_mark"))).rect_filled(mark, 0.0, theme::colors().accent);
        }
        floating(ctx, card_layer(), rect, |ui| {
            // Se hunde por detrás del menú, si lo tiene al lado.
            ui.set_clip_rect(rect.intersect(beside(self.body, !right, 0.0, self.body.width() - taken)));
            let c = theme::colors();
            let edge = if self.moving.is_some() { c.accent_hover } else { c.border };
            ui.painter().rect(rect.shrink(0.5), theme::CARD_RADIUS, theme::mix(c.surface, c.control, part), Stroke::new(1.0_f32, edge));
            // Al abrirse, el contenido ya está en su sitio y el borde lo va descubriendo.
            let (width, side) = if whole { (i.panel_width, PAD) } else { (CARD_SHUT, 2.0) };
            let left = if right { rect.right() - width } else { rect.left() };
            let inner = Rect::from_min_max(pos2(left + side, rect.top() + PAD), pos2(left + width - side, rect.bottom() - PAD - GAP));
            let head = inner.with_max_y(inner.top() + HEAD);
            if !whole {
                glyph(ui, head, icon::DOTS_SIX_VERTICAL);
                self.zones(ui, inner.with_min_y(head.bottom()), &parts, &mut i.panel_zones, &mut content, out);
                return;
            }
            out.save |= self.title(ui, head, rect, i);
            let pull = self.zones(ui, inner.with_min_y(head.bottom()), &parts, &mut i.panel_zones, &mut content, out);
            if pull.done {
                // Se queda donde está: su altura pasa a ser esta.
                i.panel_y = docked(rect, self.body).1;
            }
            self.pulled(pull, rect, out);
            let (width, done) = widen(ui, rect, !right, i.panel_width);
            i.panel_width = width;
            out.save |= done;
        });
        if self.pinned && clicked_outside(ctx, rect) {
            self.pinned = false;
        }
    }

    /// Título de la tarjeta, por el que se arrastra (o se mueve con las flechas).
    fn title(&mut self, ui: &mut egui::Ui, rect: Rect, card: Rect, i: &mut Interface) -> bool {
        let c = theme::colors();
        let name = t("Atajos y discos", "Shortcuts and drives");
        let resp = ui.interact(rect, Id::new("card_title"), Sense::click_and_drag());
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, name));
        let lit = resp.hovered() || resp.has_focus() || self.moving.is_some();
        let color = if lit { c.text } else { c.text_weak };
        let p = ui.painter();
        p.text(rect.left_center() + vec2(4.0, 0.0), egui::Align2::LEFT_CENTER, icon::DOTS_SIX_VERTICAL, egui::FontId::proportional(theme::ICON), color);
        p.text(rect.left_center() + vec2(28.0, 0.0), egui::Align2::LEFT_CENTER, name, theme::strong_font(theme::SIZE_SMALL), c.text);
        if resp.has_focus() {
            p.rect_stroke(rect, theme::RADIUS, Stroke::new(1.0_f32, c.teal));
        }
        let mut save = false;
        if resp.dragged() {
            let at = self.moving.unwrap_or(card.min) + resp.drag_delta();
            let last = self.body.max - card.size();
            self.moving = Some(at.max(self.body.min).min(last.max(self.body.min)));
        }
        if resp.drag_stopped() {
            if let Some(at) = self.moving.take() {
                (i.panel_right, i.panel_y) = docked(Rect::from_min_size(at, card.size()), self.body);
                self.card_right = i.panel_right;
                save = true;
            }
        }
        if resp.has_focus() {
            let arrows = egui::EventFilter { horizontal_arrows: true, vertical_arrows: true, ..Default::default() };
            ui.memory_mut(|m| m.set_focus_lock_filter(resp.id, arrows));
            let (x, y) = ui.input(|i| {
                let n = |k| i32::from(i.key_pressed(k));
                (n(egui::Key::ArrowRight) - n(egui::Key::ArrowLeft), n(egui::Key::ArrowDown) - n(egui::Key::ArrowUp))
            });
            if x != 0 || y != 0 {
                i.panel_right = if x == 0 { i.panel_right } else { x > 0 };
                i.panel_y = (i.panel_y + y as f32 * 0.1).clamp(0.0, 1.0);
                save = true;
            }
        }
        let cursor = if self.moving.is_some() { egui::CursorIcon::Grabbing } else { egui::CursorIcon::Grab };
        resp.on_hover_cursor(cursor);
        save
    }

    /// El borde de arriba mientras se arrastra una línea, si cabe ahí.
    fn held(&self, height: f32) -> Option<f32> {
        self.hold.map(|top| top.min(self.body.bottom() - PAD - height).max(self.body.top() + PAD))
    }

    fn pulled(&mut self, pull: Pull, rect: Rect, out: &mut Outcome) {
        self.hold = pull.active.then_some(self.hold.unwrap_or(rect.top()));
        out.save |= pull.done;
    }

    /// Las zonas, repartidas en `room` de alto. Miden lo de la tarjeta abierta, también cerrada.
    fn parts(&self, content: &mut Inside, i: &Interface, width: f32, room: f32) -> Vec<Part> {
        let look = if i.shortcuts_grid { Look::Icons } else { Look::List };
        let mut parts = Vec::new();
        for (index, side) in [(0, Side::From), (1, Side::To)] {
            let row = ShortcutsUi::row_height(look);
            parts.push(Part { index, row, content: self.shortcuts.height(content.lists, side, look, width), shown: 0.0 });
        }
        if !content.disks.is_empty() {
            let columns = if i.drives_grid { shortcuts::columns(width) } else { 1 };
            let rows = content.disks.len().div_ceil(columns) as f32;
            parts.push(Part { index: 2, row: drives::DISK_H, content: rows * drives::DISK_H, shown: 0.0 });
        }
        share(&mut parts, &i.panel_zones, room);
        parts
    }

    /// Dibuja las zonas en `rect`, cada una con su desplazamiento.
    fn zones(&mut self, ui: &mut egui::Ui, rect: Rect, parts: &[Part], set: &mut Zones, content: &mut Inside, out: &mut Outcome) -> Pull {
        let mut pull = Pull::default();
        let shut = matches!(content.look, Look::Badges(_));
        let mut y = rect.top();
        for (n, p) in parts.iter().enumerate() {
            let slice = |from: f32, height: f32| Rect::from_x_y_ranges(rect.x_range(), from..=from + height);
            let head = slice(y, TITLE_H);
            let body = slice(head.bottom(), p.shown);
            let side = if p.index == 0 { Side::From } else { Side::To };
            if shut {
                glyph(ui, head, [icon::FOLDER, icon::FOLDER_SIMPLE_PLUS, icon::HARD_DRIVES][p.index]);
            }
            if p.index == 2 {
                if !shut {
                    let font = egui::FontId::proportional(theme::SIZE_SMALL);
                    ui.painter().text(head.left_center() + vec2(4.0, 0.0), egui::Align2::LEFT_CENTER, t("Discos", "Drives"), font, theme::colors().text_weak);
                }
                theme::scroll_in(ui, body, "disks", content.still, |ui| {
                    // Abierta y cerrada son cosas distintas: ahí es el borde el que descubre.
                    motion::swap(ui, ("disks", shut), format!("{:?}", content.drives), |ui| drives::show(ui, content.disks, content.forecast, content.drives));
                });
            } else {
                if !shut {
                    ShortcutsUi::title(ui, head, content.lists, side);
                }
                theme::scroll_in(ui, body, ("shortcuts", p.index), content.still, |ui| {
                    // Vacía, dice lo mismo en lista que en cuadrícula.
                    let what = (content.lists.count(side) > 0).then(|| format!("{:?}", content.look));
                    let used = motion::swap(ui, ("shortcuts", p.index, shut), what, |ui| self.shortcuts.group(ui, content.lists, side, content.look, content.flip));
                    if let Some(used) = used {
                        out.shortcut = Some(used);
                    }
                });
            }
            // La última línea es el borde de abajo.
            let last = n + 1 == parts.len();
            let line_rect = slice(body.bottom(), if last { PAD } else { LINE_H });
            if !last {
                ui.painter().hline(line_rect.x_range(), line_rect.center().y, line());
            }
            y = line_rect.bottom();
            if shut {
                continue;
            }
            let now = taller(ui, line_rect, p, &mut set[p.index]);
            pull = Pull { active: pull.active || now.active, done: pull.done || now.done };
        }
        pull
    }
}

/// «Mayús» en el idioma de la app.
pub fn shift() -> &'static str {
    t("Mayús", "Shift")
}

fn surface() -> egui::Frame {
    egui::Frame::none().fill(theme::colors().surface)
}
fn line() -> Stroke {
    Stroke::new(1.0_f32, theme::colors().border)
}

/// Columna de `width` pegada a un lado de `body`, a `off` del borde.
fn beside(body: Rect, right: bool, off: f32, width: f32) -> Rect {
    let left = if right { body.right() - off - width } else { body.left() + off };
    Rect::from_x_y_ranges(left..=left + width, body.y_range())
}

/// Una capa sobre la página, recortada a `rect`.
fn floating(ctx: &egui::Context, layer: egui::LayerId, rect: Rect, add: impl FnOnce(&mut egui::Ui)) {
    egui::Area::new(layer.id).order(layer.order).fixed_pos(rect.min).constrain(false).fade_in(false).show(ctx, |ui| {
        ui.allocate_exact_size(rect.size(), Sense::hover());
        ui.set_clip_rect(rect);
        add(ui);
    });
}


/// Con la tarjeta cerrada, lo que hay en el sitio de un título.
fn glyph(ui: &egui::Ui, rect: Rect, icon: &str) {
    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, icon, egui::FontId::proportional(theme::SIZE_BODY), theme::colors().text_weak);
}

/// La línea de debajo de una zona: arrastrarla cambia su alto (sin dejar hueco vacío) y con
/// doble clic vuelve al de su contenido.
fn taller(ui: &mut egui::Ui, rect: Rect, p: &Part, set: &mut Option<f32>) -> Pull {
    if p.content <= p.row {
        return Pull::default();
    }
    let resp = ui.interact(rect, Id::new(("taller", p.index)), Sense::click_and_drag());
    if resp.hovered() || resp.dragged() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
        ui.painter().hline(rect.x_range(), rect.center().y, Stroke::new(3.0_f32, theme::colors().accent));
    }
    let start = resp.id.with("start");
    if resp.drag_started() {
        ui.data_mut(|d| d.insert_temp(start, p.shown));
    }
    if resp.dragged() {
        let from = ui.data(|d| d.get_temp::<f32>(start)).unwrap_or(p.shown);
        let moved = ui.input(|i| Some(i.pointer.interact_pos()?.y - i.pointer.press_origin()?.y)).unwrap_or(0.0);
        let new = (from + moved).round().max(p.row);
        *set = (new < p.content).then_some(new);
    }
    if resp.double_clicked() {
        *set = None;
    }
    Pull { active: resp.dragged(), done: resp.drag_stopped() || resp.double_clicked() }
}

/// El borde libre, para cambiar el ancho. Devuelve el ancho y si se acaba de soltar.
fn widen(ui: &mut egui::Ui, rect: Rect, right_edge: bool, width: f32) -> (f32, bool) {
    let edge = if right_edge { rect.with_min_x(rect.right() - EDGE_GRIP) } else { rect.with_max_x(rect.left() + EDGE_GRIP) };
    // Sin las esquinas redondeadas.
    let edge = edge.shrink2(vec2(0.0, theme::CARD_RADIUS));
    let resp = ui.interact(edge, ui.id().with("widen"), Sense::drag());
    if resp.hovered() || resp.dragged() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
        let x = if right_edge { rect.right() - 2.0 } else { rect.left() + 2.0 };
        ui.painter().vline(x, edge.y_range(), Stroke::new(3.0_f32, theme::colors().accent));
    }
    let start = resp.id.with("start");
    if resp.drag_started() {
        ui.data_mut(|d| d.insert_temp(start, width));
    }
    let mut new = width;
    if resp.dragged() {
        // Desde donde empezó: así no se despega del ratón al llegar al tope.
        let from = ui.data(|d| d.get_temp::<f32>(start)).unwrap_or(width);
        let moved = ui.input(|i| Some(i.pointer.interact_pos()?.x - i.pointer.press_origin()?.x)).unwrap_or(0.0);
        new = ((from + if right_edge { moved } else { -moved }) / 8.0).round() * 8.0;
    }
    (new.clamp(PANEL_MIN, PANEL_MAX), resp.drag_stopped())
}

/// La tecla de una página, junto al menú: un recuadro debajo taparía la siguiente.
fn key_tag(ctx: &egui::Context, x: f32, left: bool, y: f32, keys: &str) {
    let c = theme::colors();
    let p = ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, Id::new("key_tag")));
    let text = p.layout_no_wrap(keys.to_owned(), egui::FontId::proportional(theme::SIZE_SMALL), c.text);
    let size = text.size() + vec2(2.0 * PAD, PAD);
    let at = pos2(if left { x - PAD - size.x } else { x + PAD }, y - size.y / 2.0);
    p.rect(Rect::from_min_size(at, size), theme::RADIUS, c.control, Stroke::new(1.0_f32, c.border));
    p.galley(at + vec2(PAD, PAD / 2.0), text, c.text);
}

fn clicked_outside(ctx: &egui::Context, rect: Rect) -> bool {
    ctx.input(|i| i.pointer.any_click() && i.pointer.interact_pos().is_some_and(|p| !rect.contains(p)))
}

/// La marca de la página abierta, por detrás de los nombres: se desliza de una a otra.
fn nav_mark(ui: &egui::Ui, place: MenuPlace, selected: usize, rect: Rect) {
    let rect = motion::glide(ui.ctx(), Id::new(("nav", place as u8)), selected, rect);
    ui.painter().rect_filled(rect.shrink(0.75), theme::RADIUS, theme::colors().selected);
}

/// Una página del menú. `shown`: cuánto se ve el nombre (0.0 = solo el icono).
fn nav(ui: &egui::Ui, rect: Rect, id: Id, item: &Item, selected: bool, shown: f32) -> egui::Response {
    let c = theme::colors();
    let resp = ui.interact(rect, id, Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Button, true, selected, item.name));
    let lit = motion::lit(ui.ctx(), id, !selected && resp.hovered());
    let color = if selected { c.text } else { theme::mix(c.text_weak, c.text, lit) };
    let from = motion::mark(ui);
    let stroke = if resp.has_focus() { Stroke::new(1.5_f32, c.teal) } else { Stroke::NONE };
    let p = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    p.rect(rect.shrink(0.75), theme::RADIUS, c.control.gamma_multiply(lit), stroke);
    let at = rect.left_center() + vec2(theme::CONTROL_H / 2.0, 0.0);
    p.text(at, egui::Align2::CENTER_CENTER, item.icon, egui::FontId::proportional(theme::ICON), color);
    let font = egui::FontId::proportional(theme::SIZE_BODY);
    if shown > 0.0 {
        let name = rect.left_center() + vec2(theme::CONTROL_H, 0.0);
        p.text(name, egui::Align2::LEFT_CENTER, item.name, font.clone(), color.gamma_multiply(shown));
    }
    if item.badge > 0 {
        if shown > 0.5 {
            p.text(rect.right_center() - vec2(12.0, 0.0), egui::Align2::RIGHT_CENTER, item.badge, font, c.warn);
        } else {
            p.circle(at + vec2(9.0, -9.0), 4.0, c.warn, Stroke::new(1.5_f32, if selected { c.selected } else { c.surface }));
        }
    }
    motion::touch(ui, &resp, from, rect.shrink(0.75), theme::RADIUS);
    resp
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::settings::Shortcut;
    use egui::{Event, PointerButton};

    /// Menú de pie y tarjeta a la izquierda, elija lo que elija la app de fábrica.
    fn aside() -> Interface {
        Interface { menu: MenuPlace::Left, panel_right: false, ..Interface::default() }
    }

    #[test]
    fn only_one_thing_opens_and_never_in_passing() {
        let mut a = Attention::default();
        a.step(0.0, Some(Zone::Menu), false);
        a.step(0.1, Some(Zone::Card), false);
        assert_eq!(a.open, None, "el menú se cruzó de paso");
        a.step(0.3, Some(Zone::Card), false);
        assert_eq!(a.open, Some(Zone::Card));
        a.step(0.4, None, false);
        a.step(0.5, Some(Zone::Card), false);
        a.step(0.9, None, false);
        assert_eq!(a.open, Some(Zone::Card), "salirse un momento no la cierra");
        a.step(1.0, Some(Zone::Menu), false);
        a.step(1.3, Some(Zone::Menu), false);
        assert_eq!(a.open, Some(Zone::Menu), "se cierra una y se abre la otra");
        a.step(2.0, None, true);
        a.step(3.0, None, true);
        assert_eq!(a.open, Some(Zone::Menu), "con algo a medias no cambia");
        a.step(3.1, None, false);
        a.step(3.6, None, false);
        assert_eq!(a.open, None);
    }

    #[test]
    fn the_page_keeps_its_room() {
        let i = |names, panel, menu| Interface { names, panel, menu, ..aside() };
        let f = fit(&i(false, PanelView::Hover, MenuPlace::Left), 844.0, false);
        assert_eq!((f.menu, f.card), (56.0, 48.0));
        let all = i(true, PanelView::Always, MenuPlace::Right);
        let wide = fit(&all, 1200.0, false);
        assert!(wide.names && wide.card_open && wide.menu + wide.card == 448.0);
        let mid = fit(&all, 1000.0, false);
        assert!(mid.names && !mid.card_open, "la tarjeta cede antes que el menú");
        assert_eq!(fit(&all, 844.0, false), Fit { menu: 56.0, card: 48.0, names: false, card_open: false });
        assert_eq!(fit(&all, 1200.0, true).card, 0.0, "guardada con las teclas");
        assert_eq!(fit(&i(false, PanelView::Hidden, MenuPlace::Top), 1200.0, false), Fit { menu: 0.0, card: 0.0, names: false, card_open: false });
    }

    #[test]
    fn the_card_docks_to_the_nearest_side() {
        let body = Rect::from_min_size(pos2(0.0, 48.0), vec2(1000.0, 616.0));
        let at = |x, y| docked(Rect::from_min_size(pos2(x, y), vec2(240.0, 300.0)), body);
        assert_eq!(at(100.0, 56.0), (false, 0.0));
        assert_eq!(at(500.0, 206.0), (true, 0.5));
        assert_eq!(at(700.0, 900.0), (true, 1.0));
        assert_eq!(docked(body, body), (false, 0.0), "más alta que la ventana");
    }

    #[test]
    fn the_pointed_tab_stays_under_the_mouse() {
        let shut = [140.0, 40.0, 40.0, 40.0, 40.0];
        let open = [140.0, 130.0, 130.0, 150.0, 150.0];
        let limits = (100.0, 1400.0);
        let left = |w: &[f32], start: f32, n: usize| start + w[..n].iter().sum::<f32>() + GAP * n as f32;
        let start = tabs_start(&shut, None, 700.0, limits);
        assert_eq!(start + (300.0 + 4.0 * GAP) / 2.0, 700.0, "centradas");
        for n in 0..5 {
            let x = left(&shut, start, n);
            assert_eq!(left(&open, tabs_start(&open, Some((n, x)), 700.0, limits), n), x);
        }
        assert_eq!(tabs_start(&open, Some((4, 150.0)), 700.0, limits), 100.0, "sin salirse");
    }

    #[test]
    fn zones_share_the_room() {
        let part = |index, content, row| Part { index, content, row, shown: 0.0 };
        let fixed = 3.0 * TITLE_H + 2.0 * LINE_H;
        let shown = |set: Zones, room: f32| {
            let mut parts = [part(0, 320.0, 32.0), part(1, 64.0, 32.0), part(2, 128.0, 64.0)];
            share(&mut parts, &set, room);
            assert!(total(&parts) <= room.max(fixed) + 0.1);
            parts.map(|p| p.shown)
        };
        assert_eq!(shown([None; 3], 900.0), [320.0, 64.0, 128.0], "cabe todo");
        assert_eq!(shown([Some(96.0), None, None], 900.0), [96.0, 64.0, 128.0]);
        assert_eq!(shown([Some(999.0), None, None], 900.0)[0], 320.0, "sin hueco vacío");
        let tight = shown([None; 3], fixed + 300.0);
        assert!(tight[1] == 64.0 && tight[2] >= 64.0 && tight[0] > 64.0, "{tight:?}");
        assert_eq!(shown([Some(300.0), None, None], fixed + 300.0), [204.0, 32.0, 64.0], "manda el elegido, pero todas se ven");
        assert!(shown([None; 3], 20.0).iter().all(|h| *h == 0.0));
    }

    /// Ventana de 1000 x 700 con un campo a la derecha.
    struct Bench {
        ctx: egui::Context,
        dock: Dock,
        i: Interface,
        lists: Lists,
        time: f64,
        got: Option<PathBuf>,
        used: Option<(Side, PathBuf)>,
        page: Option<usize>,
    }

    const FIELD: Rect = Rect { min: pos2(120.0, 200.0), max: pos2(700.0, 260.0) };

    impl Bench {
        fn new(i: Interface) -> Self {
            let ctx = egui::Context::default();
            theme::apply(&ctx);
            let lists = Lists { from: vec![Shortcut::new(r"C:\aa".into())], to: vec![Shortcut::new(r"C:\bb".into())], temp: vec![] };
            let disks = Disks::fixed(vec![Disk { letter: "C:".into(), free: 1 << 30, total: 1 << 31 }]);
            let mut b = Self { ctx, dock: Dock { disks, ..Dock::new(&i) }, i, lists, time: 0.0, got: None, used: None, page: None };
            b.wait(5);
            b
        }

        /// Devuelve los textos dibujados.
        fn frame(&mut self, events: Vec<Event>) -> Vec<String> {
            self.time += 0.05;
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(1000.0, 700.0))),
                time: Some(self.time),
                events,
                ..Default::default()
            };
            let ctx = self.ctx.clone();
            let drawn = ctx.run(input, |ctx| {
                let items = ["Uno", "Dos", "Tres"].map(|name| Item { icon: "x", name, badge: 1, keys: String::new() });
                let first = self.dock.bars(ctx, None, None, &items, 0, &self.i);
                egui::CentralPanel::default().show(ctx, |ui| {
                    self.got = self.got.take().or(shortcuts::drop_on(ui, FIELD, Side::From));
                });
                let out = self.dock.float(ctx, &items, 0, &mut self.i, &mut self.lists, &[]);
                self.page = self.page.or(first).or(out.page);
                self.used = self.used.take().or(out.shortcut);
            });
            let text = |s: &egui::epaint::ClippedShape| if let egui::Shape::Text(t) = &s.shape { Some(t.galley.text().to_owned()) } else { None };
            drawn.shapes.iter().filter_map(text).collect()
        }

        fn wait(&mut self, frames: usize) {
            for _ in 0..frames {
                self.frame(vec![]);
            }
        }

        fn point(&mut self, at: egui::Pos2) {
            self.frame(vec![Event::PointerMoved(at)]);
            self.wait(20);
        }

        fn press(&mut self, at: egui::Pos2, pressed: bool) {
            self.frame(vec![Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Default::default() }]);
        }

        fn click(&mut self, at: egui::Pos2) {
            self.point(at);
            self.press(at, true);
            self.press(at, false);
            self.wait(2);
        }

        fn rect(&self, layer: egui::LayerId) -> Rect {
            self.ctx.memory(|m| m.area_rect(layer.id)).unwrap_or(Rect::NOTHING)
        }
    }

    #[test]
    fn menu_and_card_take_turns() {
        let mut b = Bench::new(aside());
        assert_eq!((b.rect(menu_layer()).width(), b.rect(card_layer()).left(), b.rect(card_layer()).width()), (56.0, 64.0, 40.0));
        b.point(pos2(20.0, 30.0));
        assert_eq!((b.rect(menu_layer()).width(), b.rect(card_layer()).left()), (200.0, 208.0), "la tarjeta se hace a un lado");
        b.point(pos2(220.0, 30.0));
        assert_eq!(b.rect(menu_layer()).width(), 56.0);
        assert!(b.rect(card_layer()).contains(pos2(220.0, 30.0)), "se abre bajo el ratón");
        assert_eq!(b.rect(card_layer()).height(), 308.0, "solo lo que ocupa");
        b.point(pos2(900.0, 600.0));
        assert_eq!(b.rect(card_layer()).width(), 40.0);
        b.click(pos2(20.0, 80.0));
        assert_eq!(b.page, Some(1));
    }

    #[test]
    fn a_shortcut_leaves_the_card_and_lands_on_a_field() {
        let mut b = Bench::new(aside());
        let from = pos2(84.0, PAD + PAD + 2.0 * theme::ROW_H + 16.0);
        b.point(from);
        b.press(from, true);
        b.frame(vec![Event::PointerMoved(from + vec2(30.0, 0.0))]);
        b.frame(vec![Event::PointerMoved(FIELD.center())]);
        b.wait(20);
        assert_eq!(b.rect(card_layer()).width(), CARD_SHUT, "se quita de en medio");
        b.press(FIELD.center(), false);
        b.wait(1);
        assert_eq!((b.got.clone(), b.used.clone()), (Some(r"C:\aa".into()), None));
        assert!(!shortcuts::dragging(&b.ctx));
    }

    #[test]
    fn the_pointed_shortcut_stays_under_the_mouse() {
        for panel_right in [false, true] {
            let mut b = Bench::new(Interface { panel_right, ..aside() });
            b.lists.from.push(Shortcut::new(r"C:\cc".into()));
            b.wait(5);
            let shut = b.rect(card_layer());
            let second = pos2(shut.center().x, shut.top() + PAD + 2.0 * theme::ROW_H + 48.0);
            b.point(second);
            let open = b.rect(card_layer());
            assert_eq!((open.width(), open.y_range()), (240.0, shut.y_range()), "solo se ensancha");
            b.click(second);
            assert_eq!((b.used, b.lists.from.len()), (Some((Side::From, r"C:\cc".into())), 2));
        }
    }

    #[test]
    fn the_card_moves_and_widens_with_the_mouse() {
        let mut b = Bench::new(Interface { panel: PanelView::Always, ..aside() });
        assert_eq!(b.rect(card_layer()).width(), 240.0);
        let drag = |b: &mut Bench, from: egui::Pos2, to: egui::Pos2| {
            b.point(from);
            b.press(from, true);
            b.frame(vec![Event::PointerMoved(from + (to - from) / 2.0)]);
            b.frame(vec![Event::PointerMoved(to)]);
            b.press(to, false);
            b.wait(5);
        };
        let edge = pos2(b.rect(card_layer()).right() - 3.0, 100.0);
        drag(&mut b, edge, edge + vec2(40.0, 0.0));
        assert_eq!(b.i.panel_width, 280.0);
        drag(&mut b, pos2(120.0, 30.0), pos2(900.0, 690.0));
        b.wait(5);
        assert!(b.i.panel_right && b.i.panel_y > 0.9);
        assert_eq!(b.rect(card_layer()).right(), 992.0);
    }

    #[test]
    fn many_shortcuts_scroll_and_the_line_changes_their_room() {
        let mut b = Bench::new(Interface { panel: PanelView::Always, panel_y: 1.0, ..aside() });
        b.lists.from = (0..30).map(|n| Shortcut::new(format!(r"C:\carpeta{n}").into())).collect();
        b.wait(5);
        let card = b.rect(card_layer());
        assert_eq!((card.top(), card.bottom()), (PAD, 692.0), "hasta donde cabe");
        // La línea de debajo de «Desde», contando desde abajo.
        let below = PAD + GAP + (TITLE_H + 64.0) + LINE_H + (TITLE_H + 32.0) + LINE_H / 2.0;
        let line = pos2(150.0, card.bottom() - below);
        b.point(line);
        b.press(line, true);
        b.frame(vec![Event::PointerMoved(line - vec2(0.0, 100.0))]);
        b.frame(vec![Event::PointerMoved(line - vec2(0.0, 200.0))]);
        assert_eq!(b.rect(card_layer()).top(), PAD, "el borde de arriba no se mueve");
        b.press(line - vec2(0.0, 200.0), false);
        b.wait(5);
        let less = b.rect(card_layer());
        assert_eq!((less.top(), less.height()), (PAD, card.height() - 200.0));
        assert!(b.i.panel_zones[0].is_some() && b.i.panel_y == 0.0);
        // La rueda baja por la lista: arriba del todo queda otro atajo.
        let first = pos2(120.0, PAD + PAD + 2.0 * theme::ROW_H + 16.0);
        b.point(first);
        b.frame(vec![Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: vec2(0.0, -320.0), modifiers: Default::default() }]);
        b.wait(30);
        b.click(first);
        assert_eq!(b.used, Some((Side::From, r"C:\carpeta10".into())));
    }

    #[test]
    fn the_grid_keeps_everything_the_list_does() {
        let mut b = Bench::new(Interface { shortcuts_grid: true, drives_grid: true, ..aside() });
        b.lists.from = (0..5).map(|n| Shortcut::new(format!(r"C:\carpeta{n}").into())).collect();
        b.wait(5);
        let shut = b.rect(card_layer());
        // Título, «Desde» y su primera fila de casillas.
        let top = PAD + PAD + 2.0 * theme::ROW_H;
        let second = pos2(64.0 + PAD + 1.5 * (224.0 / 3.0), top + 44.0);
        b.point(pos2(84.0, 30.0));
        let open = b.rect(card_layer());
        assert_eq!((open.width(), open.y_range()), (240.0, shut.y_range()), "solo se ensancha");
        assert_eq!(open.height(), 2.0 * PAD + GAP + theme::ROW_H + 3.0 * TITLE_H + 2.0 * LINE_H + 4.0 * 64.0, "dos filas, una y una");
        b.click(second);
        assert_eq!(b.used.take(), Some((Side::From, r"C:\carpeta1".into())));
        // La «X» de la esquina lo quita.
        b.click(pos2(64.0 + PAD + 2.0 * (224.0 / 3.0) - 13.0, top + 14.0));
        assert_eq!((b.lists.from.len(), b.lists.from[1].name.as_str(), b.used.clone()), (4, "carpeta2", None));
        // La línea de debajo de «Desde» le deja una sola fila.
        let line = pos2(150.0, top + 128.0 + LINE_H / 2.0);
        b.point(line);
        b.press(line, true);
        b.frame(vec![Event::PointerMoved(line - vec2(0.0, 30.0))]);
        b.frame(vec![Event::PointerMoved(line - vec2(0.0, 64.0))]);
        b.press(line - vec2(0.0, 64.0), false);
        b.wait(5);
        assert_eq!(b.i.panel_zones[0], Some(64.0));
        assert_eq!(b.rect(card_layer()).height(), open.height() - 64.0);
    }

    #[test]
    fn the_keys_bring_it_and_escape_puts_it_away() {
        let mut b = Bench::new(Interface { panel: PanelView::Hidden, ..aside() });
        assert_eq!(b.rect(card_layer()), Rect::NOTHING);
        b.dock.toggle(&b.i.clone());
        b.wait(10);
        assert_eq!(b.rect(card_layer()).width(), 240.0);
        b.frame(vec![Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() }]);
        assert!(!b.dock.pinned);
    }

    #[test]
    fn closing_covers_the_card_or_sinks_it_whole() {
        let titles = |b: &mut Bench| b.frame(vec![]).iter().any(|t| t == "Atajos y discos");
        for (panel, sinks) in [(PanelView::Hover, false), (PanelView::Hidden, true)] {
            let mut b = Bench::new(Interface { panel, ..aside() });
            b.dock.toggle(&b.i.clone());
            b.wait(20);
            assert!(titles(&mut b) && b.rect(card_layer()).width() == 240.0);
            b.dock.toggle(&b.i.clone());
            b.wait(2);
            let card = b.rect(card_layer());
            assert_eq!((card.width() == 240.0, card.left() < MENU_SHUT + PAD), (sinks, sinks), "{card:?}");
            assert!(titles(&mut b) && card.width() > CARD_SHUT);
            b.wait(30);
            assert!(!titles(&mut b));
        }
    }

    #[test]
    fn once_put_away_it_waits_for_the_mouse_to_leave() {
        let mut b = Bench::new(aside());
        let at = pos2(80.0, 70.0);
        b.point(at);
        assert_eq!(b.rect(card_layer()).width(), 240.0);
        b.dock.toggle(&b.i.clone());
        b.wait(20);
        assert_eq!(b.rect(card_layer()).width(), CARD_SHUT, "con el ratón encima no vuelve");
        b.point(pos2(600.0, 500.0));
        b.point(at);
        assert_eq!(b.rect(card_layer()).width(), 240.0);
    }

    #[test]
    fn the_menu_leaves_by_its_edge_and_comes_in_by_the_new_one() {
        let mut b = Bench::new(aside());
        b.i.menu = MenuPlace::Right;
        b.wait(3);
        let (new, old) = (b.rect(menu_layer()), b.rect(egui::LayerId::new(Order::Middle, Id::new("menu_gone"))));
        assert!(new.right() > 1000.0 && new.left() < 1000.0, "entra por la derecha: {new:?}");
        assert!(old.left() < 0.0 && old.right() > 0.0, "sale por la izquierda: {old:?}");
        let card = b.rect(card_layer()).left();
        assert!(card > PAD && card < 64.0, "la tarjeta va ocupando el sitio que queda: {card}");
        assert_eq!(b.frame(vec![]).iter().filter(|t| *t == "x").count(), 6, "uno se va y el otro llega");
        b.wait(20);
        assert_eq!((b.rect(menu_layer()).right(), b.rect(card_layer()).left()), (1000.0, PAD));
        assert_eq!(b.frame(vec![]).iter().filter(|t| *t == "x").count(), 3, "queda uno");
    }

    #[test]
    fn the_card_sinks_into_its_edge_and_comes_out_of_the_other() {
        let mut b = Bench::new(Interface { menu: MenuPlace::Top, ..aside() });
        assert_eq!(b.rect(card_layer()).left(), PAD);
        b.i.panel_right = true;
        b.wait(3);
        let mid = b.rect(card_layer());
        assert!(mid.left() < 0.0, "se hunde por la izquierda: {mid:?}");
        for _ in 0..20 {
            b.wait(1);
            let card = b.rect(card_layer());
            assert!(card.left() < PAD || card.right() >= 992.0, "nunca cruza la página: {card:?}");
        }
        assert_eq!(b.rect(card_layer()).right(), 992.0);
        b.i.panel = PanelView::Hidden;
        b.wait(3);
        let card = b.rect(card_layer());
        assert!(card.width() == CARD_SHUT && card.right() > 992.0, "se hunde, no desaparece: {card:?}");
        b.wait(20);
        assert!(!b.frame(vec![]).iter().any(|t| t == "C:"));
    }

    #[test]
    fn lying_tabs_can_be_pressed() {
        for (menu, y) in [(MenuPlace::Top, 24.0), (MenuPlace::Bottom, 676.0)] {
            let mut b = Bench::new(Interface { menu, ..aside() });
            assert!((b.dock.tabs.center().x - 500.0).abs() < 1.0, "centradas");
            let at = pos2(b.dock.tabs.right() - 10.0, y);
            b.click(at);
            assert_eq!(b.page, Some(2));
        }
    }
}
