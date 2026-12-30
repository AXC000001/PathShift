//! La tarjeta de atajos y discos.

use egui_phosphor::regular as icon;
use eframe::egui::{self, Id, Order, pos2, Rect, Sense, Stroke, vec2};

use crate::core::effects::Fx;
use crate::core::i18n::t;
use crate::core::interface::{Interface, PANEL_MAX, PANEL_MIN, PanelView, Zones};
use crate::core::preflight::SpaceForecast;
use crate::core::volume::Disk;
use crate::ui::{drives, motion, theme};
use crate::ui::shortcuts::{self, Lists, Look, ShortcutsUi, Side};
use super::{ANIMATION, CARD_SHUT, Dock, floating, GAP, line, Outcome, PAD};
use super::attention::Zone;
use super::room::{beside, docked, Fit, LINE_H, Part, share, TITLE_H, total};

const EDGE_GRIP: f32 = 8.0;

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

pub(super) fn card_layer() -> egui::LayerId {
    egui::LayerId::new(Order::Middle, Id::new("card"))
}

impl Dock {
    /// `menu`: lo que ocupa el menú a cada lado. `there`: cuánto ha salido de su borde.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn card(&mut self, ctx: &egui::Context, i: &mut Interface, lists: &mut Lists, forecast: &[SpaceForecast], menu: [f32; 2], there: f32, f: Fit, out: &mut Outcome) {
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

fn clicked_outside(ctx: &egui::Context, rect: Rect) -> bool {
    ctx.input(|i| i.pointer.any_click() && i.pointer.interact_pos().is_some_and(|p| !rect.contains(p)))
}
