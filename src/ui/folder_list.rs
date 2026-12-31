//! La lista de carpetas cuando hay más de una, en «Mover carpetas» y en «Enlazar carpetas»:
//! una fila por carpeta y, al pulsarla, todo sobre a dónde va esa. Solo edita la lista.

use std::path::{Path, PathBuf};

use eframe::egui::{self, vec2, Color32, Rect, RichText, Sense, Stroke};
use egui_phosphor::regular as icon;

use super::create_link::{pick_folder, pick_folders};
use super::sys::window;
use super::{motion, theme};
use crate::core::batch::{self, Item, Known, Master};
use crate::core::i18n::{os, t};
use crate::core::preflight::{self, drive_label, same_path};
use crate::core::settings::Shortcut;
use crate::core::volume::Disk;
use crate::core::{count, human_bytes};
use crate::tr;

/// Alto de una fila con nombre y ruta.
const ROW: f32 = 60.0;
/// Con más filas que estas, la lista se desplaza por dentro. La media fila deja ver que sigue.
const ROWS: f32 = 4.5;
/// Hueco de un sitio en cuadrícula.
const TILE: egui::Vec2 = vec2(120.0, 72.0);

/// En qué va cada carpeta.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Mark {
    #[default]
    Ready,
    /// No puede ir, y por qué.
    Bad(String),
    Waiting,
    /// El paso y, si se sabe, cuánto lleva (0.0 a 1.0).
    Going(&'static str, Option<f32>),
    Done(&'static str),
    Failed(String),
}

/// Lo que se sabe de cada una.
#[derive(Clone, Debug, Default)]
pub struct Row {
    pub size: Option<u64>,
    pub mark: Mark,
}

/// Los sitios que se ofrecen al abrir una fila.
pub struct Places<'a> {
    pub shortcuts: &'a [Shortcut],
    /// Los temporales de «Hacia».
    pub temp: &'a [Shortcut],
    pub disks: &'a [Disk],
    /// Lista o cuadrícula: lo elegido para los atajos.
    pub grid: bool,
    /// Donde van las demás.
    pub common: &'a Path,
    /// Se copian datos: importa si caben.
    pub space: bool,
    /// Lo que ya está movido. `None`: aquí no hay carpetas maestras.
    pub known: Option<&'a Known>,
}

/// La fila que está abierta.
#[derive(Default)]
pub struct ListUi {
    open: Option<PathBuf>,
    /// La carpeta maestra abierta.
    wide: Option<u32>,
    /// La maestra en la que se está eligiendo qué meter.
    adding: Option<u32>,
    /// Nombres repetidos que se prefirió dejar sueltos (en minúsculas).
    loose: Vec<String>,
    /// Dónde se ve cada maestra, para soltar carpetas encima.
    zones: Vec<(Rect, Master)>,
}

impl ListUi {
    /// La maestra que hay en ese punto de la ventana.
    pub fn zone(&self, at: egui::Pos2) -> Option<&(Rect, Master)> {
        self.zones.iter().find(|z| z.0.contains(at))
    }

    pub fn open_master(&mut self, id: u32) {
        self.wide = Some(id);
    }
}

/// Lo que se pidió en la lista. Se hace al terminar de dibujarla.
enum Edit {
    Remove(usize),
    /// A dónde va una: su sitio o su maestra.
    Place(usize, Option<PathBuf>, Option<Master>),
    /// Cambia una maestra en todas las suyas.
    Master(Master),
    /// Las saca de la maestra.
    Loosen(u32),
    Join(Vec<usize>, Master),
    /// Carpetas nuevas, directas a una maestra.
    Add(Vec<PathBuf>, Master),
}

/// Añade carpetas a la lista dentro de una maestra (también si ya estaban sueltas).
pub fn add_to_master(items: &mut Vec<Item>, paths: &[PathBuf], master: &Master) {
    for path in paths {
        batch::add(items, path);
        if let Some(item) = items.iter_mut().find(|i| same_path(&i.source, path)) {
            (item.master, item.folder) = (Some(master.clone()), None);
        }
    }
}

/// Dónde quedaría cada una. Se guarda para no preguntar al disco en cada fotograma.
#[derive(Default)]
pub struct Aims {
    items: Vec<Item>,
    root: String,
    out: Vec<PathBuf>,
}

impl Aims {
    pub fn update(&mut self, items: &[Item], root: &str) -> &[PathBuf] {
        if self.items != items || self.root != root {
            self.out = batch::targets(items, Path::new(root));
            (self.items, self.root) = (items.to_vec(), root.to_owned());
        }
        &self.out
    }
}

/// Dibuja las filas. `targets`: dónde quedará cada una. `editable`: se abren y tienen X.
pub fn show(ui: &mut egui::Ui, st: &mut ListUi, items: &mut Vec<Item>, targets: &[PathBuf], rows: &[Row], places: &Places, editable: bool) {
    if !editable {
        st.open = None;
    }
    // Con algo abierto hace falta más sitio.
    let wide = st.open.is_some() || st.wide.is_some() || st.adding.is_some();
    let room = ROWS * ROW + 220.0 * theme::ease(ui, ui.id().with("room"), wide, theme::OPENING);
    let mut edits = Vec::new();
    st.zones.clear();
    let all = ui.available_rect_before_wrap();
    // La barrita sale en el margen, a la derecha.
    let mut wide = ui.new_child(egui::UiBuilder::new().max_rect(all.with_max_x(all.right() + 9.0)));
    {
        let ui = &mut wide;
        ui.spacing_mut().scroll = theme::thin_bar();
        ui.spacing_mut().item_spacing.y = 0.0;
        let out = egui::ScrollArea::vertical().id_salt("folders").auto_shrink([false, true]).max_height(room).show(ui, |ui| {
            ui.set_max_width(all.width());
            let mut offered = false;
            if let Some(known) = places.known.filter(|_| editable) {
                offered = offers(ui, st, items, known, places.common, &mut edits);
            }
            let key = |i: &Item| i.master.as_ref().map_or_else(|| egui::Id::new(&i.source), |m| egui::Id::new(("master", m.id)));
            let keys: Vec<_> = items.iter().map(key).collect();
            let mut lines = motion::leaving(ui.ctx(), "folders", 0, &keys, theme::colors().surface);
            let mut drawn = Vec::new();
            let mut view = View { targets, rows, places, editable, edits: &mut edits };
            for n in 0..items.len() {
                match items[n].master.clone() {
                    None => lines.row(ui, keys[n], |ui| view.item(ui, st, items, n)),
                    Some(m) if !drawn.contains(&m.id) => {
                        drawn.push(m.id);
                        lines.row(ui, keys[n], |ui| view.master(ui, st, items, &m));
                    }
                    Some(_) => {}
                }
            }
            lines.end(ui);
            let loose: Vec<usize> = (0..items.len()).filter(|n| items[*n].master.is_none()).collect();
            let join = editable && places.known.is_some() && !offered && loose.len() > 1;
            motion::swap(ui, "join", join, |ui| if join {
                theme::divider(ui);
                let tip = t("Allí quedan dentro de una sola carpeta, con el nombre que quieras. Cada una conserva su enlace.", "There they stay inside a single folder, with the name you want. Each one keeps its link.");
                let text = format!("{}  {}", icon::FOLDERS, t("Juntarlas en una carpeta maestra", "Put them together in a master folder"));
                if ui.add(theme::quiet(text)).on_hover_text(tip).clicked() {
                    edits.push(Edit::Join(loose, batch::new_master(items, "")));
                }
            });
        });
        theme::fade_edges(ui, &out, all.width(), theme::colors().surface);
    }
    ui.allocate_space(vec2(all.width(), wide.min_rect().height()));
    // De atrás hacia delante: quitar una no cambia el número de las anteriores.
    for edit in edits.into_iter().rev() {
        apply(st, items, edit);
    }
}

fn apply(st: &mut ListUi, items: &mut Vec<Item>, edit: Edit) {
    match edit {
        Edit::Remove(n) => {
            items.remove(n);
        }
        Edit::Place(n, folder, master) => {
            st.open = None;
            if master.as_ref().is_some_and(|m| !batch::masters(items).iter().any(|o| o.id == m.id)) {
                st.wide = master.as_ref().map(|m| m.id);
            }
            (items[n].folder, items[n].master) = (folder, master);
        }
        Edit::Master(master) => {
            for m in items.iter_mut().filter_map(|i| i.master.as_mut()).filter(|m| m.id == master.id) {
                *m = master.clone();
            }
        }
        Edit::Loosen(id) => {
            for item in items.iter_mut().filter(|i| i.master.as_ref().is_some_and(|m| m.id == id)) {
                let master = item.master.take();
                item.folder = master.and_then(|m| m.folder);
                // Que no se vuelva a ofrecer lo que se acaba de rechazar.
                st.loose.push(item.label().to_lowercase());
            }
            (st.wide, st.adding) = (None, None);
        }
        Edit::Join(who, master) => {
            if master.name.is_empty() {
                st.wide = Some(master.id);
            }
            for n in who {
                (items[n].folder, items[n].master) = (None, Some(master.clone()));
            }
        }
        Edit::Add(paths, master) => add_to_master(items, &paths, &master),
    }
    if !items.iter().any(|i| i.master.is_none()) {
        st.adding = None;
    }
}

/// Ofrece juntar las que se llaman igual, o meterlas donde ya hay otras así. `true`: ofreció algo.
fn offers(ui: &mut egui::Ui, st: &mut ListUi, items: &[Item], known: &Known, common: &Path, edits: &mut Vec<Edit>) -> bool {
    let mut names: Vec<(String, Vec<usize>)> = batch::alike(items);
    // Una sola también, si ya hay una maestra con su nombre.
    for (n, item) in items.iter().enumerate().filter(|(_, i)| i.master.is_none() && i.folder.is_none()) {
        if !names.iter().any(|(_, who)| who.contains(&n)) {
            names.push((item.label(), vec![n]));
        }
    }
    let mut any = false;
    for (name, who) in names {
        let low = name.to_lowercase();
        if st.loose.contains(&low) {
            continue;
        }
        let here = batch::masters(items).into_iter().find(|m| m.name.to_lowercase() == low).cloned();
        let home = here.or_else(|| known.master_for(&name, common).map(|p| batch::existing_master(items, p)));
        let one = who.len() == 1;
        let (title, detail, yes, master) = match home {
            Some(m) => (
                tr!("Ya hay una carpeta maestra «{}»", "There is already a master folder «{}»", m.name),
                if one { tr!("¿Metemos ahí {name}?", "Put {name} in there?") } else { tr!("¿Metemos ahí las {} que se llaman igual?", "Put the {} with the same name in there?", who.len()) },
                t("Meter ahí", "Put in there"),
                m,
            ),
            None if one => continue,
            None => (
                tr!("{} carpetas se llaman «{name}»", "{} folders are called «{name}»", who.len()),
                t("Pueden ir juntas. Cada una conserva su enlace.", "They can go together. Each one keeps its link.").to_owned(),
                t("Juntar", "Put together"),
                batch::new_master(items, &name),
            ),
        };
        any = true;
        let c = theme::colors();
        let mut answer = None;
        egui::Frame::none().fill(c.control).stroke(Stroke::new(1.0_f32, c.accent)).rounding(theme::RADIUS).inner_margin(10.0).show(ui, |ui| {
            ui.set_width(ui.available_width());
            theme::row(
                ui,
                ("offer", &low),
                (c.accent_hover, icon::FOLDERS),
                |ui| {
                    let normal = std::mem::replace(&mut ui.spacing_mut().item_spacing.x, 12.0);
                    let no = if one { t("Dejarla suelta", "Leave it loose") } else { t("Dejarlas sueltas", "Leave them loose") };
                    if ui.add(theme::suggested(yes)).clicked() {
                        answer = Some(true);
                    }
                    if ui.add(theme::quiet(no)).clicked() {
                        answer = Some(false);
                    }
                    ui.spacing_mut().item_spacing.x = normal;
                },
                |ui| {
                    theme::slide(ui, RichText::new(&title).color(c.text));
                    theme::slide(ui, RichText::new(&detail).size(theme::SIZE_SMALL).color(c.text_weak));
                },
            );
        });
        ui.add_space(8.0);
        match answer {
            Some(true) => edits.push(Edit::Join(who, master)),
            Some(false) => st.loose.push(low),
            None => {}
        }
    }
    any
}

/// Lo que hace falta para dibujar cualquier fila.
struct View<'a> {
    targets: &'a [PathBuf],
    rows: &'a [Row],
    places: &'a Places<'a>,
    editable: bool,
    edits: &'a mut Vec<Edit>,
}

impl View<'_> {
    fn item(&mut self, ui: &mut egui::Ui, st: &mut ListUi, items: &mut [Item], n: usize) {
        let blank = (Row::default(), PathBuf::new());
        let (row, target) = (self.rows.get(n).unwrap_or(&blank.0), self.targets.get(n).unwrap_or(&blank.1));
        let source = items[n].source.clone();
        ui.push_id(&source, |ui| {
            let open = st.open.as_ref() == Some(&source);
            match folder_row(ui, &items[n], target, row, open, self.editable) {
                Some(Press::Remove) => self.edits.push(Edit::Remove(n)),
                Some(Press::Fold) => st.open = (!open).then(|| source.clone()),
                None => {}
            }
            let masters: Vec<Master> = batch::masters(items).into_iter().cloned().collect();
            let fresh = self.places.known.map(|_| batch::new_master(items, &items[n].label()));
            let chosen = theme::unfold(ui, "picker", open, |ui| picker(ui, &mut items[n], target, row.size, self.places, &masters, fresh)).flatten();
            if let Some((folder, master)) = chosen.filter(|_| open) {
                self.edits.push(Edit::Place(n, folder, master));
            }
        });
    }

    /// Una maestra: una línea siempre a la vista que se abre para ver lo que lleva.
    fn master(&mut self, ui: &mut egui::Ui, st: &mut ListUi, items: &mut [Item], m: &Master) {
        let c = theme::colors();
        let who: Vec<usize> = (0..items.len()).filter(|n| items[*n].master.as_ref().is_some_and(|o| o.id == m.id)).collect();
        let home = who.first().and_then(|n| self.targets.get(*n)?.parent()).map(Path::to_path_buf).unwrap_or_default();
        let name = home.file_name().map_or_else(|| m.name.clone(), |n| n.to_string_lossy().into_owned());
        let rows: Vec<&Row> = who.iter().filter_map(|n| self.rows.get(*n)).collect();
        let bad = rows.iter().filter(|r| matches!(r.mark, Mark::Bad(_) | Mark::Failed(_))).count();
        let done = rows.iter().filter(|r| matches!(r.mark, Mark::Done(_))).count();
        let look = if bad > 0 { (c.warn, icon::FOLDERS) } else if done == who.len() { (c.ok, icon::FOLDERS) } else { (c.teal, icon::FOLDERS) };
        // Mientras se mueve se ve cómo va cada una.
        let open = st.wide == Some(m.id) || !self.editable;
        let mut detail = count(who.len() as u64, t("carpeta dentro", "folder inside"), t("carpetas dentro", "folders inside"));
        if bad > 0 {
            detail.push_str(&tr!(" · {bad} con algo que resolver", " · {bad} with something to fix"));
        }
        let mut add = false;
        ui.push_id(("master", m.id), |ui| {
            theme::divider(ui);
            let top = ui.cursor().min;
            let right = ui.max_rect().right();
            let pressed = theme::fold_row(
                ui,
                "row",
                self.editable.then_some(open),
                &name,
                look,
                |ui| {
                    if self.editable {
                        let mut tip = t("Mete otra carpeta aquí.", "Puts another folder in here.").to_owned();
                        if window::takes_drops() {
                            tip.push_str(&tr!(" También puedes soltarla encima desde {}.", " You can also drop it on top from {}.", super::explorer()));
                        }
                        add = ui.add(theme::button(format!("{}  {}", icon::PLUS, t("Agregar", "Add")))).on_hover_text(tip).clicked();
                    }
                    let sizes: Vec<u64> = rows.iter().filter_map(|r| r.size).collect();
                    if sizes.len() == who.len() {
                        ui.label(RichText::new(human_bytes(sizes.iter().sum())).size(theme::SIZE_SMALL).color(c.text_weak));
                    }
                },
                |ui| {
                    theme::slide(ui, RichText::new(&name).color(c.text));
                    theme::slide(ui, RichText::new(&detail).size(theme::SIZE_SMALL).color(c.text_weak));
                    if m.folder.is_some() {
                        theme::slide(ui, RichText::new(tr!("Irá a {}", "It goes to {}", home.display())).size(theme::SIZE_SMALL).color(c.teal));
                    }
                },
            );
            if self.editable {
                st.zones.push((Rect::from_min_max(top, egui::pos2(right, ui.cursor().top())).intersect(ui.clip_rect()), Master { name: name.clone(), ..m.clone() }));
            }
            if pressed {
                st.wide = (!open).then_some(m.id);
            }
            let loose: Vec<usize> = (0..items.len()).filter(|n| items[*n].master.is_none()).collect();
            let mut browse = add && loose.is_empty();
            if add && !loose.is_empty() {
                st.adding = (st.adding != Some(m.id)).then_some(m.id);
            }
            let adding = self.editable && st.adding == Some(m.id);
            let picked = theme::unfold(ui, "adding", adding, |ui| {
                let picked = to_add(ui, items, &loose);
                ui.add_space(8.0);
                picked
            });
            match picked.flatten().filter(|_| adding) {
                Some(Some(n)) => self.edits.push(Edit::Place(n, None, Some(m.clone()))),
                Some(None) => browse = true,
                None => {}
            }
            if browse {
                let near = who.last().map_or_else(String::new, |n| items[*n].source.display().to_string());
                let title = tr!("Carpetas para «{name}» (puedes marcar varias)", "Folders for «{name}» (you can select several)");
                self.edits.push(Edit::Add(pick_folders(&title, &near), m.clone()));
            }
            theme::unfold(ui, "inside", open, |ui| {
                egui::Frame::none().inner_margin(egui::Margin { left: 20.0, ..Default::default() }).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    if self.editable {
                        self.master_options(ui, m, &name, &home);
                    }
                    for n in &who {
                        self.item(ui, st, items, *n);
                    }
                });
            });
        });
    }

    fn master_options(&mut self, ui: &mut egui::Ui, m: &Master, name: &str, home: &Path) {
        let c = theme::colors();
        ui.add_space(14.0);
        egui::Frame::none().fill(c.control).stroke(Stroke::new(1.0_f32, c.border)).rounding(theme::RADIUS).inner_margin(8.0).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new(t("Nombre", "Name")).size(theme::SIZE_SMALL).color(c.text_weak));
                // Mientras no se escriba, se enseña el que tendrá.
                let mut text = if m.fixed { m.name.clone() } else if m.name.is_empty() { String::new() } else { name.to_owned() };
                let hint = t("Carpeta maestra", "Master folder");
                let edit = egui::TextEdit::singleline(&mut text).hint_text(hint).vertical_align(egui::Align::Center).margin(vec2(10.0, 4.0));
                if theme::field(ui, vec2(ui.available_width(), theme::ROW_H), edit).changed() {
                    self.edits.push(Edit::Master(Master { name: batch::clean_name(&text), fixed: true, ..m.clone() }));
                }
            });
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if ui.add(theme::button(t("Guardarla en otro sitio…", "Keep it somewhere else…"))).clicked() {
                    let near = home.parent().unwrap_or(home).display().to_string();
                    if let Some(dir) = pick_folder(t("¿Dónde va la carpeta maestra?", "Where does the master folder go?"), &near) {
                        let folder = (!same_path(&dir, self.places.common)).then_some(dir);
                        self.edits.push(Edit::Master(Master { folder, ..m.clone() }));
                    }
                }
                if ui.add(theme::button(t("Dejarlas sueltas", "Leave them loose"))).clicked() {
                    self.edits.push(Edit::Loosen(m.id));
                }
            });
            ui.add_space(4.0);
            let elsewhere = os!("Windows", super::explorer());
            theme::help(ui, &tr!("Después de mover, cámbiale el nombre desde «Mis enlaces». Si lo haces desde {elsewhere}, los enlaces se rompen.", "After moving, rename it from «My links». If you do it from {elsewhere}, the links break."));
        });
        ui.add_space(8.0);
    }
}

/// Qué meter en una maestra: las sueltas de la lista (`Some(n)`) o buscar otra (`None`).
fn to_add(ui: &mut egui::Ui, items: &[Item], loose: &[usize]) -> Option<Option<usize>> {
    let c = theme::colors();
    let mut picked = None;
    ui.add_space(8.0);
    egui::Frame::none().fill(c.control).stroke(Stroke::new(1.0_f32, c.accent)).rounding(theme::RADIUS).inner_margin(8.0).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
        let place = |glyph, name, path| Place { glyph, name, path, note: String::new(), usable: true, chosen: false };
        for n in loose {
            if place_row(ui, &place(icon::PLUS, items[*n].label(), items[*n].source.clone())) {
                picked = Some(Some(*n));
            }
        }
        if place_row(ui, &place(icon::FOLDER_OPEN, t("Elegir otra carpeta…", "Choose another folder…").to_owned(), PathBuf::new())) {
            picked = Some(None);
        }
    });
    picked
}

enum Press {
    Fold,
    Remove,
}

fn folder_row(ui: &mut egui::Ui, item: &Item, target: &Path, row: &Row, open: bool, editable: bool) -> Option<Press> {
    let c = theme::colors();
    let (glyph, color, third) = match &row.mark {
        Mark::Ready => (icon::FOLDER, c.teal, None),
        Mark::Bad(why) => (icon::WARNING_CIRCLE, c.error, Some((why.clone(), c.error))),
        Mark::Waiting => (icon::CLOCK, c.text_weak, Some((t("En espera", "Waiting").to_owned(), c.text_weak))),
        Mark::Going(step, part) => {
            let text = part.map_or_else(|| (*step).to_owned(), |p| format!("{step} · {:.0} %", p * 100.0));
            (icon::ARROW_RIGHT, c.accent_hover, Some((text, c.accent_hover)))
        }
        Mark::Done(text) => (icon::CHECK_CIRCLE, c.ok, Some(((*text).to_owned(), c.ok))),
        Mark::Failed(why) => (icon::WARNING, c.warn, Some((why.clone(), c.warn))),
    };
    // Con otro sitio u otro nombre se dice cuál.
    let third = third.or_else(|| {
        let name = target.file_name()?.to_string_lossy();
        let text = match &item.folder {
            Some(_) if item.master.is_none() => tr!("Irá a {}", "It goes to {}", target.display()),
            _ if name != item.label() => tr!("Se llamará {name}", "It will be called {name}"),
            _ => return None,
        };
        Some((text, c.teal))
    });

    theme::divider(ui);
    let mut remove = false;
    let pressed = theme::fold_row(
        ui,
        "row",
        editable.then_some(open),
        &item.label(),
        (color, glyph),
        |ui| {
            if editable {
                remove = small_button(ui, icon::X, t("Quitar de la lista (la carpeta no se toca)", "Remove from the list (the folder is not touched)"));
            }
            if let Some(size) = row.size {
                ui.label(RichText::new(human_bytes(size)).size(theme::SIZE_SMALL).color(c.text_weak));
            }
        },
        |ui| {
            theme::slide(ui, RichText::new(item.label()).color(c.text));
            let from = item.source.parent().unwrap_or(&item.source).display().to_string();
            theme::slide(ui, RichText::new(from).size(theme::SIZE_SMALL).color(c.text_weak));
            if let Some((text, color)) = third {
                theme::slide(ui, RichText::new(text).size(theme::SIZE_SMALL).color(color));
            }
        },
    );
    if remove { Some(Press::Remove) } else { pressed.then_some(Press::Fold) }
}

fn small_button(ui: &mut egui::Ui, glyph: &str, tip: &str) -> bool {
    let c = theme::colors();
    let (rect, resp) = ui.allocate_exact_size(egui::Vec2::splat(theme::ROW_H), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, tip));
    let lit = resp.hovered() || resp.has_focus();
    if lit {
        ui.painter().rect_filled(rect, theme::RADIUS, c.border);
    }
    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, glyph, egui::FontId::proportional(theme::SIZE_BODY), if lit { c.text } else { c.text_weak });
    resp.on_hover_text(tip).clicked()
}

/// Un sitio de los que se ofrecen.
struct Place {
    glyph: &'static str,
    name: String,
    path: PathBuf,
    /// Lo que hay libre, o por qué no sirve.
    note: String,
    usable: bool,
    chosen: bool,
}

/// Todo sobre a dónde va una carpeta. Devuelve lo elegido: su sitio o su maestra. `fresh`: la
/// maestra que se crearía con ella.
fn picker(ui: &mut egui::Ui, item: &mut Item, target: &Path, size: Option<u64>, places: &Places, masters: &[Master], fresh: Option<Master>) -> Option<(Option<PathBuf>, Option<Master>)> {
    let c = theme::colors();
    let mut chosen = None;
    ui.add_space(8.0);
    egui::Frame::none().fill(c.control).stroke(Stroke::new(1.0_f32, c.accent)).rounding(theme::RADIUS).inner_margin(8.0).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
        let common = Place {
            glyph: icon::FOLDER,
            name: if item.master.is_some() { t("Suelta, con las demás", "Loose, with the others") } else { t("Con las demás", "With the others") }.to_owned(),
            path: places.common.to_path_buf(),
            note: String::new(),
            usable: true,
            chosen: item.folder.is_none() && item.master.is_none(),
        };
        if place_row(ui, &common) {
            chosen = Some((None, None));
        }
        for m in masters {
            let own = item.master.as_ref().is_some_and(|o| o.id == m.id);
            let path = m.path(places.common);
            let name = path.file_name().map_or_else(|| m.name.clone(), |n| n.to_string_lossy().into_owned());
            if place_row(ui, &Place { glyph: icon::FOLDERS, name: tr!("Dentro de «{name}»", "Inside «{name}»"), path, note: String::new(), usable: true, chosen: own }) {
                chosen = Some((None, Some(m.clone())));
            }
        }
        if let Some(fresh) = fresh.filter(|_| item.master.is_none()) {
            let name = t("Nueva carpeta maestra", "New master folder").to_owned();
            if place_row(ui, &Place { glyph: icon::FOLDER_PLUS, name, path: PathBuf::new(), note: String::new(), usable: true, chosen: false }) {
                chosen = Some((None, Some(fresh)));
            }
        }
        let list = offered(item, size, places);
        if places.grid {
            ui.horizontal_wrapped(|ui| {
                for p in &list {
                    if place_tile(ui, p) {
                        chosen = Some((Some(p.path.clone()), None));
                    }
                }
            });
        } else {
            for p in &list {
                if place_row(ui, p) {
                    chosen = Some((Some(p.path.clone()), None));
                }
            }
        }
        let other = item.folder.as_ref().filter(|f| !list.iter().any(|p| same_path(&p.path, f)));
        let other = Place {
            glyph: icon::FOLDER_OPEN,
            name: t("Elegir otra carpeta…", "Choose another folder…").to_owned(),
            path: other.cloned().unwrap_or_default(),
            note: String::new(),
            usable: true,
            chosen: other.is_some(),
        };
        if place_row(ui, &other) {
            let near = item.folder.as_deref().unwrap_or(places.common).display().to_string();
            chosen = pick_folder(t("¿En qué carpeta va esta?", "Which folder should this one go in?"), &near).map(|dir| (Some(dir), None));
        }
        ui.horizontal(|ui| {
            ui.label(RichText::new(t("Nombre ahí", "Name there")).size(theme::SIZE_SMALL).color(c.text_weak));
            let own = target.file_name().map_or_else(|| item.label(), |n| n.to_string_lossy().into_owned());
            let mut name = item.name.clone().unwrap_or(own);
            let edit = egui::TextEdit::singleline(&mut name).hint_text(item.label()).vertical_align(egui::Align::Center).margin(vec2(10.0, 4.0));
            let tip = t("Solo cambia allí. Tus programas siguen usando el nombre de siempre.", "It only changes there. Your programs keep using the usual name.");
            if theme::field(ui, vec2(ui.available_width(), theme::ROW_H), edit).on_hover_text(tip).changed() {
                item.name = Some(batch::clean_name(&name));
            }
        });
    });
    ui.add_space(8.0);
    chosen
}

/// Los atajos del usuario o, si no tiene, los discos. Detrás, los temporales.
fn offered(item: &Item, size: Option<u64>, places: &Places) -> Vec<Place> {
    let drives: Vec<Shortcut>;
    let (list, glyph) = if places.shortcuts.is_empty() {
        drives = places.disks.iter().filter(|d| d.open).map(|d| Shortcut::new(d.root.clone())).collect();
        (&drives[..], icon::HARD_DRIVES)
    } else {
        (places.shortcuts, icon::STAR)
    };
    let from = drive_label(&item.source);
    let place = |(s, glyph): (&Shortcut, &'static str)| {
        let label = drive_label(&s.path);
        let disk = places.disks.iter().find(|d| places.space && d.label == label);
        // En el mismo disco no se copia nada.
        let full = label != from && disk.zip(size).is_some_and(|(d, b)| preflight::space_needed(b) > d.free);
        let note = match disk {
            _ if full => t("No cabe", "Does not fit").to_owned(),
            Some(d) => tr!("{} libres", "{} free", human_bytes(d.free)),
            None => String::new(),
        };
        let chosen = item.master.is_none() && item.folder.as_ref().is_some_and(|f| same_path(f, &s.path));
        Place { glyph, name: s.name.clone(), path: s.path.clone(), note, usable: !full, chosen }
    };
    let temp = places.temp.iter().filter(|s| !list.iter().any(|l| same_path(&l.path, &s.path)));
    list.iter().map(|s| (s, glyph)).chain(temp.map(|s| (s, icon::CLOCK))).map(place).collect()
}

/// Fondo, borde y color de los textos de un sitio.
fn place_base(ui: &egui::Ui, rect: Rect, resp: &egui::Response, p: &Place) -> [Color32; 2] {
    let c = theme::colors();
    resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::RadioButton, p.usable, p.chosen, &p.name));
    let fill = if p.usable && (resp.hovered() || resp.has_focus()) { c.control_hover } else { Color32::TRANSPARENT };
    let edge = if p.chosen { c.accent } else { Color32::TRANSPARENT };
    ui.painter().rect(rect, theme::RADIUS, fill, Stroke::new(1.0_f32, edge));
    if p.usable { [c.text, c.text_weak] } else { [c.text_weak.gamma_multiply(0.6); 2] }
}

fn place_row(ui: &mut egui::Ui, p: &Place) -> bool {
    let sense = if p.usable { Sense::click() } else { Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), theme::ROW_H), sense);
    let [text, weak] = place_base(ui, rect, &resp, p);
    let c = theme::colors();
    let (glyph, color) = if p.chosen { (icon::CHECK, c.ok) } else { (p.glyph, weak) };
    ui.painter().text(egui::pos2(rect.left() + 16.0, rect.center().y), egui::Align2::CENTER_CENTER, glyph, egui::FontId::proportional(theme::SIZE_BODY), color);
    theme::inside(ui, rect.with_min_x(rect.left() + 32.0).with_max_x(rect.right() - 8.0), egui::Layout::right_to_left(egui::Align::Center), |ui| {
        let small = |s: &str| RichText::new(s).size(theme::SIZE_SMALL).color(weak);
        theme::slide_quiet(ui, small(&p.note));
        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
            theme::slide_quiet(ui, RichText::new(&p.name).color(text));
            theme::slide_quiet(ui, small(&p.path.display().to_string()));
        });
    });
    resp.clicked()
}

fn place_tile(ui: &mut egui::Ui, p: &Place) -> bool {
    let sense = if p.usable { Sense::click() } else { Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(TILE, sense);
    let [text, weak] = place_base(ui, rect, &resp, p);
    let c = theme::colors();
    let (glyph, color) = if p.chosen { (icon::CHECK, c.ok) } else { (p.glyph, if p.usable { c.accent_hover } else { weak }) };
    ui.painter().text(rect.center_top() + vec2(0.0, 18.0), egui::Align2::CENTER_CENTER, glyph, egui::FontId::proportional(theme::ICON_BIG), color);
    theme::inside(ui, rect.shrink(4.0).with_min_y(rect.top() + 32.0), egui::Layout::top_down(egui::Align::Center), |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        theme::slide_quiet(ui, RichText::new(&p.name).size(theme::SIZE_SMALL).color(text));
        theme::slide_quiet(ui, RichText::new(&p.note).size(theme::SIZE_SMALL).color(weak));
    });
    resp.on_hover_text(p.path.display().to_string()).clicked()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::safe_fs::test_util::{full, other, DRIVES};

    #[test]
    fn places_say_what_fits() {
        let disk = |root: &str, free| Disk { label: drive_label(Path::new(root)), root: root.into(), open: true, free, total: 10_000 };
        let shortcuts = [other("Apps"), full("Otro")].map(Shortcut::new);
        let mut item = Item::new(full("X/Juego"));
        // Windows no distingue mayúsculas.
        item.folder = Some(os!(r"d:\apps".into(), other("Apps")));
        let seen = |shortcuts: &[Shortcut], temp: &[Shortcut], room, space, size| {
            let disks = [disk(DRIVES[0], 10), disk(DRIVES[1], room)];
            let places = Places { shortcuts, temp, disks: &disks, grid: false, common: Path::new(DRIVES[1]), space, known: None };
            offered(&item, size, &places).iter().map(|p| (p.name.clone(), p.usable, p.chosen)).collect::<Vec<_>>()
        };
        let row = |name: &str, usable, chosen| (name.to_owned(), usable, chosen);
        // En su propio disco siempre cabe.
        assert_eq!(seen(&shortcuts, &[], 5_000, true, Some(1_000)), [row("Apps", true, true), row("Otro", true, false)]);
        assert_eq!(seen(&shortcuts, &[], 100, true, Some(1_000)), [row("Apps", false, true), row("Otro", true, false)]);
        // Sin medir todavía, o al enlazar, se puede elegir cualquiera.
        assert!(seen(&shortcuts, &[], 100, true, None).iter().all(|p| p.1));
        assert!(seen(&shortcuts, &[], 100, false, Some(1_000)).iter().all(|p| p.1));
        // Sin atajos, los discos.
        assert_eq!(seen(&[], &[], 100, true, None).len(), 2);
        // Los temporales, detrás y sin repetir.
        let temp = [other("Apps"), other("Nuevo")].map(Shortcut::new);
        let all = seen(&shortcuts, &temp, 100, true, None);
        assert_eq!((all.len(), all[2].0.as_str()), (3, "Nuevo"));
    }
}
