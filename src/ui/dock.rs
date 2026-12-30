//! Lo que rodea a la página: el menú (en cualquiera de los cuatro lados) y la tarjeta de
//! atajos y discos. Se abren por encima, sin mover la página, y solo una cosa a la vez.

mod attention;
mod card;
mod menu;
mod room;
#[cfg(test)]
mod tests;

use std::path::PathBuf;

use eframe::egui::{self, Id, pos2, Rect, Sense, Stroke, vec2};

use crate::core::i18n::t;
use crate::core::interface::{Interface, MenuPlace, PanelView};
use crate::core::preflight::SpaceForecast;
use super::{motion, theme};
use super::drives::Disks;
use super::shortcuts::{self, Lists, ShortcutsUi, Side};
use super::window_bar::{self, WindowBar};

use attention::{Attention, Zone};
use card::card_layer;
use menu::{menu_layer, there};
use room::fit;

/// Aire entre las piezas y con los bordes.
const PAD: f32 = 8.0;
const GAP: f32 = 4.0;

/// Menú de pie: solo iconos y con nombres.
const MENU_SHUT: f32 = theme::CONTROL_H + 2.0 * PAD;
const MENU_OPEN: f32 = 200.0;

/// Tarjeta cerrada.
const CARD_SHUT: f32 = theme::CONTROL_H;
const ANIMATION: f32 = 0.16;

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

/// Una capa sobre la página, recortada a `rect`.
fn floating(ctx: &egui::Context, layer: egui::LayerId, rect: Rect, add: impl FnOnce(&mut egui::Ui)) {
    egui::Area::new(layer.id).order(layer.order).fixed_pos(rect.min).constrain(false).fade_in(false).show(ctx, |ui| {
        ui.allocate_exact_size(rect.size(), Sense::hover());
        ui.set_clip_rect(rect);
        add(ui);
    });
}
