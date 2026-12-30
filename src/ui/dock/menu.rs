//! El menú: acostado, en pestañas; de pie, en iconos que se abren.

use eframe::egui::{self, Color32, Id, Order, pos2, Rect, Sense, Stroke, vec2};

use crate::core::interface::{Interface, MenuPlace};
use crate::ui::{motion, theme};
use super::{ANIMATION, Dock, floating, GAP, Item, line, MENU_OPEN, MENU_SHUT, PAD};
use super::attention::Zone;
use super::room::{beside, Fit, tabs_start};

/// Lo que tarda el menú en irse por un borde y entrar por otro.
const MOVE: f32 = 0.26;

/// Cuánto hay del menú en ese sitio (de 0.0 a 1.0): al cambiarlo, sale por su borde mientras entra por el otro.
pub(super) fn there(ctx: &egui::Context, i: &Interface, place: MenuPlace) -> f32 {
    theme::ease_in(ctx, Id::new(("menu_at", place as u8)), i.menu == place, MOVE)
}

/// Lo que se pulsa en el menú que se está yendo ya no vale: es el otro el que manda.
fn page_id(here: bool, n: usize) -> Id {
    Id::new((if here { "page" } else { "page_gone" }, n))
}

pub(super) fn menu_layer() -> egui::LayerId {
    egui::LayerId::new(Order::Middle, Id::new("menu"))
}

impl Dock {
    /// El menú acostado, con las pestañas centradas. `place`: dónde está; si ya no es el elegido, se está yendo.
    pub(super) fn tabs(&mut self, ui: &mut egui::Ui, room: Rect, items: &[Item], selected: usize, i: &Interface, place: MenuPlace) -> Option<usize> {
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

    /// El menú de pie de un lado. Devuelve lo que ocupa ahora mismo y la página que se pulsó.
    pub(super) fn side_menu(&mut self, ctx: &egui::Context, items: &[Item], selected: usize, i: &Interface, f: Fit, place: MenuPlace) -> (f32, Option<usize>) {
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
