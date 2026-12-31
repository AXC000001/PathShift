//! Atajos: carpetas a un clic, que además se arrastran a los campos. Se ven en lista, en
//! cuadrícula o, con la tarjeta cerrada, solo con dos letras.

use std::path::{Path, PathBuf};

use eframe::egui::{self, DragAndDrop, Rect, RichText, Sense, Stroke};
use egui_phosphor::regular as icon;

use super::create_link::pick_folder;
use super::theme;
use crate::core::i18n::t;
use crate::core::preflight::same_path;
use crate::core::settings::Shortcut;

use super::theme::ROW_H;

/// Hueco de un atajo en cuadrícula: ancho mínimo y alto.
pub const CELL: egui::Vec2 = egui::vec2(72.0, 64.0);

/// Cómo se dibujan.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Look {
    List,
    Icons,
    /// Solo dos letras: la tarjeta cerrada. Con el alto de cada fila.
    Badges(f32),
}

/// Casillas por fila: con más, los nombres quedarían muy sueltos.
pub fn columns(width: f32) -> usize {
    ((width / CELL.x) as usize).clamp(1, 3)
}

/// Grupo del atajo y campo donde se usa.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Side {
    /// De dónde sale la carpeta.
    From,
    /// Dónde se guarda.
    To,
}

/// Los dos grupos.
#[derive(Clone, Debug, PartialEq)]
pub struct Lists {
    pub from: Vec<Shortcut>,
    pub to: Vec<Shortcut>,
    /// Van detrás de los de «Hacia» y se olvidan al cerrar PathShift, salvo que se guarden.
    pub temp: Vec<Shortcut>,
}

impl Lists {
    fn of(&mut self, side: Side) -> &mut Vec<Shortcut> {
        match side {
            Side::From => &mut self.from,
            Side::To => &mut self.to,
        }
    }

    /// Cuántos se ven en el grupo, con los temporales.
    pub fn count(&mut self, side: Side) -> usize {
        self.of(side).len() + if side == Side::To { self.temp.len() } else { 0 }
    }

    /// El que ocupa ese sitio y si es temporal.
    fn at(&mut self, side: Side, index: usize) -> (&Shortcut, bool) {
        let own = self.of(side).len();
        if index < own { (&self.of(side)[index], false) } else { (&self.temp[index - own], true) }
    }

    fn take(&mut self, side: Side, index: usize) -> Option<Shortcut> {
        let own = self.of(side).len();
        if index >= self.count(side) {
            None
        } else if index < own {
            Some(self.of(side).remove(index))
        } else {
            Some(self.temp.remove(index - own))
        }
    }

    /// Añade una carpeta (si no estaba ya en ese grupo).
    fn add(&mut self, side: Side, path: PathBuf) {
        let list = self.of(side);
        if !list.iter().any(|s| same_path(&s.path, &path)) {
            list.push(Shortcut::new(path));
        }
    }

    /// Suelta el atajo `from.1` del grupo `from.0` delante de `to.1` del grupo `to.0`. Si era
    /// temporal, se queda.
    fn relocate(&mut self, from: (Side, usize), to: (Side, usize)) {
        let Some(shortcut) = self.take(from.0, from.1) else { return };
        // Al quitarlo, los de detrás suben un puesto.
        let shift = usize::from(from.0 == to.0 && from.1 < to.1);
        let list = self.of(to.0);
        list.insert((to.1 - shift).min(list.len()), shortcut);
    }
}

/// Lo que se lleva el ratón mientras se arrastra un atajo.
struct Dragged {
    side: Side,
    index: usize,
    name: String,
    path: PathBuf,
}

/// Se está arrastrando un atajo.
pub fn dragging(ctx: &egui::Context) -> bool {
    DragAndDrop::has_payload_of_type::<Dragged>(ctx)
}

/// El mismo en cualquiera de sus formas: así el teclado no lo pierde al abrir la tarjeta.
fn shortcut_id(side: Side, index: usize) -> egui::Id {
    egui::Id::new(("shortcut", side, index))
}

/// Lo que solo importa mientras se usa.
#[derive(Default)]
pub struct ShortcutsUi {
    renaming: Option<(Side, usize, String)>,
}

impl ShortcutsUi {
    /// Alto de una fila de atajos.
    pub fn row_height(look: Look) -> f32 {
        if look == Look::Icons { CELL.y } else { ROW_H }
    }

    /// Lo que ocupan todos los atajos de un grupo, sin su título.
    pub fn height(&self, lists: &mut Lists, side: Side, look: Look, width: f32) -> f32 {
        let count = lists.count(side);
        let cols = if look == Look::Icons { columns(width) } else { 1 };
        let writing = look == Look::Icons && self.renaming.as_ref().is_some_and(|r| r.0 == side);
        let rows = if count == 0 { ROW_H } else { count.div_ceil(cols) as f32 * Self::row_height(look) };
        rows + if writing { theme::CONTROL_H } else { 0.0 }
    }

    /// Título del grupo, con su botón de añadir.
    pub fn title(ui: &mut egui::Ui, rect: Rect, lists: &mut Lists, side: Side) {
        let (title, tip) = match side {
            Side::From => (t("Desde", "From"), t("Añadir una carpeta de donde sueles sacar cosas", "Add a folder you usually move things out of")),
            Side::To => (t("Hacia", "To"), t("Añadir una carpeta donde sueles guardar", "Add a folder where you usually keep things")),
        };
        let weak = theme::colors().text_weak;
        let font = egui::FontId::proportional(theme::SIZE_SMALL);
        ui.painter().text(rect.left_center() + egui::vec2(4.0, 0.0), egui::Align2::LEFT_CENTER, title, font, weak);
        if icon_button(ui, slot(rect, 0), icon::PLUS, tip) {
            if let Some(path) = pick_folder(t("Carpeta para el atajo", "Folder for the shortcut"), "") {
                lists.add(side, path);
            }
        }
    }

    /// Los atajos de un grupo. Devuelve el pulsado. `flip`: las letras a la derecha.
    pub fn group(&mut self, ui: &mut egui::Ui, lists: &mut Lists, side: Side, look: Look, flip: bool) -> Option<(Side, PathBuf)> {
        let mut used = None;
        let width = ui.available_width();
        let top = ui.cursor().top();
        let (count, own) = (lists.count(side), lists.of(side).len());
        if let Look::Badges(row_h) = look {
            for i in 0..count {
                let (s, temp) = lists.at(side, i);
                let (_, rect) = ui.allocate_space(egui::vec2(width, row_h));
                let resp = grab(ui, rect, side, i, s);
                badge(ui, (rect.center(), row_h - 3.0), side, &s.name, resp.hovered() || resp.has_focus(), temp);
                if resp.clicked() {
                    used = Some((side, s.path.clone()));
                }
            }
            return used;
        }
        if count == 0 {
            let (rect, _) = ui.allocate_exact_size(egui::vec2(width, ROW_H), Sense::hover());
            let text = t("Pulsa + para añadir", "Press + to add one");
            let font = egui::FontId::proportional(theme::SIZE_SMALL);
            ui.painter().text(rect.left_center() + egui::vec2(4.0, 0.0), egui::Align2::LEFT_CENTER, text, font, theme::colors().text_weak);
        }
        let (mut remove, mut keep) = (None, None);
        let cols = if look == Look::Icons { columns(width) } else { 1 };
        let cell = if look == Look::Icons { egui::vec2(width / cols as f32, CELL.y) } else { egui::vec2(width, ROW_H) };
        let (_, all) = ui.allocate_space(egui::vec2(width, count.div_ceil(cols) as f32 * cell.y));
        let place = |i: usize| Rect::from_min_size(all.min + egui::vec2((i % cols) as f32 * cell.x, (i / cols) as f32 * cell.y), cell);
        for i in 0..count {
            let renaming = self.renaming.as_ref().is_some_and(|r| (r.0, r.1) == (side, i));
            if renaming && look == Look::List {
                self.rename(ui, lists, place(i));
                continue;
            }
            let s = lists.at(side, i);
            match if look == Look::Icons { tile(ui, place(i), side, i, s) } else { row(ui, place(i), side, i, s, flip) } {
                Some(Click::Use) => used = Some((side, s.0.path.clone())),
                Some(Click::Rename) => self.renaming = Some((side, i, s.0.name.clone())),
                Some(Click::Keep) => keep = Some(i),
                Some(Click::Remove) => remove = Some(i),
                None => {}
            }
        }
        if let Some(i) = remove {
            lists.take(side, i);
            self.renaming = None;
        }
        if let Some(i) = keep {
            lists.relocate((side, i), (side, own));
        }
        // En cuadrícula el nombre no cabe: se escribe debajo.
        if look == Look::Icons && self.renaming.as_ref().is_some_and(|r| r.0 == side) {
            let (_, rect) = ui.allocate_space(egui::vec2(width, theme::CONTROL_H));
            self.rename(ui, lists, rect);
        }

        // Soltar un atajo aquí lo cambia de grupo o de orden.
        let area = Rect::from_x_y_ranges(all.x_range(), top..=all.bottom().max(top + ROW_H)).intersect(ui.clip_rect());
        let Some(pointer) = ui.ctx().pointer_interact_pos() else { return used };
        let from_top = ((pointer.y - top) / cell.y).max(0.0);
        let at = if look == Look::Icons {
            from_top as usize * cols + (((pointer.x - all.left()) / cell.x).round().max(0.0) as usize).min(cols)
        } else {
            from_top.round() as usize
        }
        .min(own);
        let Some(dropped) = zone(ui, area, side) else { return used };
        let mark = Stroke::new(2.0_f32, theme::colors().accent_hover);
        if look == Look::Icons {
            let before = place(at);
            ui.painter().vline(before.left() + 1.0, before.y_range(), mark);
        } else {
            ui.painter().hline(area.x_range(), top + at as f32 * ROW_H, mark);
        }
        if let Some(d) = dropped {
            lists.relocate((d.side, d.index), (side, at));
        }
        used
    }

    /// El atajo que se está renombrando: Intro o salir del campo guarda; Esc cancela.
    fn rename(&mut self, ui: &mut egui::Ui, lists: &mut Lists, rect: Rect) {
        let Some((side, i, text)) = &mut self.renaming else { return };
        let edit = egui::TextEdit::singleline(text).vertical_align(egui::Align::Center);
        let resp = theme::inside(ui, rect, egui::Layout::top_down(egui::Align::Min), |ui| theme::field(ui, rect.size(), edit));
        let first = ui.data_mut(|d| {
            let known = d.get_temp_mut_or(egui::Id::new("renaming_shortcut"), (Side::From, usize::MAX));
            std::mem::replace(known, (*side, *i)) != (*side, *i)
        });
        if first {
            resp.request_focus();
        } else if !resp.has_focus() {
            let name = text.trim();
            if !name.is_empty() && !ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                name.clone_into(&mut lists.of(*side)[*i].name);
            }
            self.renaming = None;
            ui.data_mut(|d| d.remove::<(Side, usize)>(egui::Id::new("renaming_shortcut")));
        }
    }
}

enum Click {
    Use,
    Rename,
    Remove,
    /// Guardar uno temporal.
    Keep,
}

/// Un atajo que se pulsa o se arrastra, con su ayuda. El dibujo es cosa de cada forma.
fn grab(ui: &egui::Ui, rect: Rect, side: Side, index: usize, s: &Shortcut) -> egui::Response {
    let resp = ui.interact(rect, shortcut_id(side, index), Sense::click_and_drag());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &s.name));
    if resp.drag_started() {
        resp.dnd_set_drag_payload(Dragged { side, index, name: s.name.clone(), path: s.path.clone() });
    }
    resp
}

/// Al dejar el ratón quieto: la carpeta entera, a un lado para no tapar los demás atajos.
fn with_help(ui: &egui::Ui, resp: &egui::Response, s: &Shortcut, temp: bool) {
    const WIDTH: f32 = 240.0;
    const WAIT: f32 = 0.5;
    if !resp.hovered() || ui.input(|i| i.pointer.any_down()) {
        return;
    }
    let still = ui.input(|i| i.pointer.time_since_last_movement());
    if still < WAIT && !resp.is_tooltip_open() {
        ui.ctx().request_repaint_after(std::time::Duration::from_secs_f32(WAIT - still));
        return;
    }
    let (list, screen) = (ui.clip_rect(), ui.ctx().screen_rect());
    let x = if list.center().x < screen.center().x { list.right() + theme::GAP } else { list.left() - theme::GAP - WIDTH - 16.0 };
    egui::show_tooltip_at(ui.ctx(), resp.layer_id, resp.id, egui::pos2(x, resp.rect.top() - 4.0), |ui| {
        ui.set_width(WIDTH);
        ui.label(&s.name);
        theme::help(ui, &s.path.display().to_string());
        theme::help(ui, t("Púlsalo o arrástralo a un campo.", "Press it or drag it onto a field."));
        if temp {
            theme::help(ui, t("Es temporal: se quita al cerrar PathShift. Con + se queda.", "It is temporary: it goes away when PathShift closes. Press + to keep it."));
        }
    });
}

/// Las dos primeras letras: «Ro» de Roaming, «D:» de un disco.
fn letters(name: &str) -> String {
    name.trim().chars().take(2).collect()
}

/// Cuadrito con las letras, verde si es de «Desde» y azul si es de «Hacia».
fn badge(ui: &egui::Ui, (center, room): (egui::Pos2, f32), side: Side, name: &str, lit: bool, temp: bool) {
    let c = theme::colors();
    let color = if side == Side::From { c.teal } else { c.accent_hover };
    let rect = Rect::from_center_size(center, egui::vec2(28.0, room.min(24.0)));
    // Uno temporal, solo con el borde.
    let edge = if lit { color } else if temp { theme::mix(c.surface, color, 0.4) } else { egui::Color32::TRANSPARENT };
    let fill = if temp { c.surface } else { theme::mix(c.surface, color, 0.2) };
    let text = if temp { c.text_weak } else { theme::mix(color, c.text, 0.5) };
    ui.painter().rect(rect, theme::RADIUS - 2.0, fill, Stroke::new(1.0_f32, edge));
    ui.painter().text(center, egui::Align2::CENTER_CENTER, letters(name), egui::FontId::proportional(theme::SIZE_SMALL), text);
}

/// «Cambiar el nombre» y «Quitar», cada uno en su hueco, si el ratón está encima (`lit`). Uno
/// temporal lleva siempre a la vista el «+» para guardarlo, en el hueco del final.
fn edit_buttons(ui: &mut egui::Ui, rename: Rect, remove: Rect, lit: bool, temp: bool) -> Option<Click> {
    let mut click = None;
    if temp {
        if lit && icon_button(ui, rename, icon::X, t("Quitar de aquí (la carpeta no se toca)", "Remove from here (the folder is not touched)")) {
            click = Some(Click::Remove);
        }
        if icon_button(ui, remove, icon::PLUS, t("Guardar como atajo", "Keep as a shortcut")) {
            click = Some(Click::Keep);
        }
        return click;
    }
    if !lit {
        return None;
    }
    if icon_button(ui, rename, icon::PENCIL_SIMPLE, t("Cambiar el nombre", "Rename")) {
        click = Some(Click::Rename);
    }
    if icon_button(ui, remove, icon::X, t("Quitar el atajo (la carpeta no se toca)", "Remove the shortcut (the folder is not touched)")) {
        click = Some(Click::Remove);
    }
    click
}

fn row(ui: &mut egui::Ui, rect: Rect, side: Side, index: usize, (s, temp): (&Shortcut, bool), flip: bool) -> Option<Click> {
    let c = theme::colors();
    let resp = grab(ui, rect, side, index, s);
    let lit = ui.rect_contains_pointer(rect) && !dragging(ui.ctx());
    if lit || resp.has_focus() {
        let edge = if resp.has_focus() { c.teal } else { egui::Color32::TRANSPARENT };
        ui.painter().rect(rect, theme::RADIUS, c.control_hover, Stroke::new(1.0_f32, edge));
    }
    // Lo que queda para el nombre y los botones: así las letras nunca caen bajo «Quitar».
    let (letters_x, rest) = if flip {
        (rect.right() - 18.0, rect.with_max_x(rect.right() - 36.0).with_min_x(rect.left() + 8.0))
    } else {
        (rect.left() + 18.0, rect.with_min_x(rect.left() + 40.0))
    };
    badge(ui, (egui::pos2(letters_x, rect.center().y), ROW_H), side, &s.name, false, temp);
    let end = if lit { slot(rest, 1).left() } else if temp { slot(rest, 0).left() } else { rest.right() } - 4.0;
    let name = rest.with_max_x(end);
    theme::inside(ui, name, egui::Layout::left_to_right(egui::Align::Center), |ui| {
        theme::slide_quiet(ui, RichText::new(&s.name).size(theme::SIZE_SMALL).color(if temp { c.text_weak } else { c.text }));
    });

    let click = edit_buttons(ui, slot(rest, 1), slot(rest, 0), lit, temp);
    let used = resp.clicked();
    with_help(ui, &resp, s, temp);
    click.or(used.then_some(Click::Use))
}

/// Un atajo de la cuadrícula: carpeta grande y nombre debajo.
fn tile(ui: &mut egui::Ui, rect: Rect, side: Side, index: usize, (s, temp): (&Shortcut, bool)) -> Option<Click> {
    let c = theme::colors();
    let resp = grab(ui, rect, side, index, s);
    let lit = ui.rect_contains_pointer(rect) && !dragging(ui.ctx());
    if lit || resp.has_focus() {
        let edge = if resp.has_focus() { c.teal } else { egui::Color32::TRANSPARENT };
        ui.painter().rect(rect.shrink(1.0), theme::RADIUS, c.control_hover, Stroke::new(1.0_f32, edge));
    }
    let (glyph, color) = if side == Side::From { (icon::FOLDER, c.teal) } else { (icon::FOLDER_SIMPLE_PLUS, c.accent_hover) };
    let color = if temp { theme::mix(c.surface, color, 0.5) } else { color };
    ui.painter().text(rect.center_top() + egui::vec2(0.0, 24.0), egui::Align2::CENTER_CENTER, glyph, egui::FontId::proportional(theme::ICON_BIG), color);
    let name = Rect::from_min_max(egui::pos2(rect.left() + 4.0, rect.top() + 38.0), rect.max - egui::vec2(4.0, 4.0));
    theme::inside(ui, name, egui::Layout::top_down(egui::Align::Center), |ui| {
        theme::slide_quiet(ui, RichText::new(&s.name).size(theme::SIZE_SMALL).color(if temp { c.text_weak } else { c.text }));
    });
    let corner = |x: f32| Rect::from_center_size(egui::pos2(x, rect.top() + 14.0), egui::Vec2::splat(20.0));
    let click = edit_buttons(ui, corner(rect.left() + 13.0), corner(rect.right() - 13.0), lit, temp);
    let used = resp.clicked();
    with_help(ui, &resp, s, temp);
    click.or(used.then_some(Click::Use))
}

/// Hueco para un botón pequeño, contando desde la derecha.
fn slot(rect: Rect, from_right: usize) -> Rect {
    let x = rect.right() - 13.0 - 25.0 * from_right as f32;
    Rect::from_center_size(egui::pos2(x, rect.center().y), egui::vec2(24.0, 24.0))
}

fn icon_button(ui: &mut egui::Ui, rect: Rect, glyph: &str, tip: &str) -> bool {
    let c = theme::colors();
    let resp = ui.interact(rect, ui.id().with((glyph, rect.left() as i32, rect.top() as i32)), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, tip));
    let lit = resp.hovered() || resp.has_focus();
    if lit {
        ui.painter().rect_filled(rect, theme::RADIUS - 2.0, theme::mix(c.control_hover, c.text_weak, 0.35));
    }
    let color = if lit { c.text } else { c.text_weak };
    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, glyph, egui::FontId::proportional(theme::SIZE_SMALL), color);
    resp.on_hover_text(tip).clicked()
}

/// El nombre, pegado al ratón, mientras se arrastra un atajo (aunque su tarjeta se haya cerrado).
pub fn ghost(ctx: &egui::Context) {
    let (Some(dragged), Some(at)) = (DragAndDrop::payload::<Dragged>(ctx), ctx.pointer_interact_pos()) else { return };
    ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
    let c = theme::colors();
    let p = ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::new("dragged_shortcut")));
    let text = p.layout_no_wrap(dragged.name.clone(), egui::FontId::proportional(theme::SIZE_SMALL), c.text);
    let rect = Rect::from_min_size(at + egui::vec2(12.0, 10.0), text.size() + egui::vec2(16.0, 8.0));
    p.rect(rect, theme::RADIUS, c.selected, Stroke::new(1.0_f32, c.accent));
    p.galley(rect.min + egui::vec2(8.0, 4.0), text, c.text);
}

/// Señala `rect` mientras se arrastra un atajo. `None`: el ratón no está encima;
/// `Some(Some(..))`: se acaba de soltar ahí.
fn zone(ui: &egui::Ui, rect: Rect, id: impl std::hash::Hash) -> Option<Option<std::sync::Arc<Dragged>>> {
    if !ui.is_enabled() || !dragging(ui.ctx()) {
        return None;
    }
    let c = theme::colors();
    let resp = ui.interact(rect, ui.id().with(("drop", id)), Sense::hover());
    let over = resp.contains_pointer();
    let fill = if over { c.accent.gamma_multiply(0.18) } else { egui::Color32::TRANSPARENT };
    ui.painter().rect(rect, theme::RADIUS, fill, Stroke::new(1.5_f32, if over { c.accent_hover } else { c.accent.gamma_multiply(0.6) }));
    over.then(|| resp.dnd_release_payload::<Dragged>())
}

/// Un campo donde se puede soltar un atajo. Devuelve su carpeta si se soltó aquí.
pub fn drop_on(ui: &egui::Ui, rect: Rect, side: Side) -> Option<PathBuf> {
    zone(ui, rect, (side, "field"))?.map(|d| Path::to_path_buf(&d.path))
}

#[cfg(test)]
mod tests {
    use super::*;

    const TITLE_H: f32 = ROW_H;
    const SPLIT_H: f32 = 16.0;

    fn lists(from: &[&str], to: &[&str]) -> Lists {
        let make = |names: &[&str]| names.iter().map(|n| Shortcut::new(Path::new(r"C:\").join(n))).collect();
        Lists { from: make(from), to: make(to), temp: vec![] }
    }

    #[test]
    fn shortcuts_change_place_and_group() {
        let mut l = lists(&["a", "b", "c"], &[]);
        l.relocate((Side::From, 0), (Side::From, 3));
        assert_eq!(l, lists(&["b", "c", "a"], &[]));
        l.relocate((Side::From, 2), (Side::From, 0));
        assert_eq!(l, lists(&["a", "b", "c"], &[]));
        l.relocate((Side::From, 1), (Side::From, 1));
        assert_eq!(l, lists(&["a", "b", "c"], &[]));
        l.relocate((Side::From, 1), (Side::To, 0));
        assert_eq!(l, lists(&["a", "c"], &["b"]));
        l.relocate((Side::To, 5), (Side::From, 0));
        assert_eq!(l, lists(&["a", "c"], &["b"]));
    }

    #[test]
    fn a_temporary_one_is_kept_by_moving_it() {
        let with = |temp: &[&str]| Lists { temp: lists(temp, &[]).from, ..lists(&["a"], &["b"]) };
        let mut l = with(&["c", "d"]);
        assert_eq!((l.count(Side::From), l.count(Side::To)), (1, 3));
        assert!(!l.at(Side::To, 0).1 && l.at(Side::To, 1).1);
        l.relocate((Side::To, 2), (Side::To, 0));
        assert_eq!(l, Lists { temp: lists(&["c"], &[]).from, ..lists(&["a"], &["d", "b"]) });
        l.relocate((Side::To, 2), (Side::From, 0));
        assert_eq!(l, lists(&["c", "a"], &["d", "b"]));
    }

    #[test]
    fn a_closed_shortcut_shows_two_letters() {
        assert_eq!([letters("Roaming"), letters(r"D:\"), letters("ñu"), letters("x")], ["Ro", "D:", "ñu", "x"]);
    }

    #[test]
    #[cfg_attr(not(windows), ignore = "etapa 5 (docs/linux.md)")]
    fn the_same_folder_is_added_once() {
        let mut l = lists(&["a"], &[]);
        l.add(Side::From, r"c:\A".into());
        l.add(Side::To, r"C:\a".into());
        assert_eq!(l, lists(&["a"], &["a"]));
    }

    /// Se arrastra el primer atajo hasta un campo que está al lado del menú.
    #[test]
    #[cfg_attr(not(windows), ignore = "etapa 5 (docs/linux.md)")]
    fn a_shortcut_can_be_dropped_on_a_field() {
        use egui::{pos2, Event, PointerButton};
        let mut l = lists(&["a", "b"], &["d"]);
        let before = l.clone();
        let mut state = ShortcutsUi::default();
        let ctx = egui::Context::default();
        let field = Rect::from_min_size(pos2(250.0, 20.0), egui::vec2(200.0, 100.0));
        let mut frame = |l: &mut Lists, events: Vec<Event>| {
            let screen = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(500.0, 400.0));
            let mut out = (None, None);
            let _ = ctx.run(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ctx| {
                egui::SidePanel::left("m").exact_width(200.0).frame(egui::Frame::none()).show(ctx, |ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    for side in [Side::From, Side::To] {
                        ui.allocate_space(egui::vec2(200.0, TITLE_H));
                        out.0 = out.0.take().or(state.group(ui, l, side, Look::List, false));
                        ui.allocate_space(egui::vec2(200.0, SPLIT_H));
                    }
                });
                egui::CentralPanel::default().show(ctx, |ui| out.1 = out.1.take().or(drop_on(ui, field, Side::From)));
            });
            out
        };
        let button = |at: egui::Pos2, pressed| Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Default::default() };
        let first = pos2(60.0, TITLE_H + ROW_H / 2.0);
        let mut drag = |l: &mut Lists, to: egui::Pos2| {
            frame(l, vec![Event::PointerMoved(first)]);
            frame(l, vec![button(first, true)]);
            frame(l, vec![Event::PointerMoved(first + (to - first) / 2.0)]);
            frame(l, vec![Event::PointerMoved(to)]);
            frame(l, vec![Event::PointerMoved(to)]);
            let out = frame(l, vec![button(to, false)]);
            frame(l, vec![]);
            out
        };
        assert_eq!(drag(&mut l, first), (Some((Side::From, r"C:\a".into())), None), "sin moverlo, se usa");
        assert_eq!(drag(&mut l, field.center()), (None, Some(r"C:\a".into())), "soltado en el campo");
        assert_eq!(l, before);
        // Al final del otro grupo: 2 títulos, 3 filas y la línea.
        let end = pos2(60.0, 2.0 * TITLE_H + 3.0 * ROW_H + SPLIT_H - 2.0);
        assert_eq!(drag(&mut l, end), (None, None));
        assert_eq!(l, lists(&["b"], &["d", "a"]));
    }
}
