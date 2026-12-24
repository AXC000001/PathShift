//! Vista «Visual» de «Mover» y «Solo enlazar»: dos recuadros y una flecha.
//!
//! Solo dibuja: las rutas, la simulación y los botones son los de `move_link` y
//! `create_link`, iguales que en la vista «Sencilla».

use std::path::{Path, PathBuf};

use eframe::egui::{self, Color32, RichText};
use egui_phosphor::regular as icon;

use super::create_link::kind_choices;
use super::shortcuts::{drop_on, Side};
use super::theme;
use crate::core::i18n::t;
use crate::core::preflight::{self, drive_label, Scan};
use crate::core::volume::{self, Disk};
use crate::core::LinkKind;
use crate::core::{count, human_bytes};
use crate::tr;

/// Ancho del hueco de la flecha entre los dos recuadros.
const ARROW_W: f32 = 96.0;

/// Nueva ubicación real: si se escribió una carpeta que ya existe, con el nombre
/// añadido. Se guarda para no preguntar al disco en cada fotograma.
#[derive(Default)]
pub struct DestPreview {
    typed: (String, String),
    dest: PathBuf,
}

impl DestPreview {
    fn update(&mut self, source: &str, dest: &str) -> &Path {
        if self.typed.0 != source || self.typed.1 != dest {
            self.typed = (source.to_owned(), dest.to_owned());
            let path = Path::new(dest);
            // Solo rutas con letra: una de red podría tardar segundos en contestar.
            self.dest = if volume::drive_root(path).is_some() {
                preflight::dest_in_folder(Path::new(source), path)
            } else {
                path.to_path_buf()
            };
        }
        &self.dest
    }
}

/// Qué pidió el usuario en los recuadros.
#[derive(Default)]
pub struct Clicked {
    pub browse_source: bool,
    pub browse_dest: bool,
    /// Atajo soltado en cada recuadro.
    pub dropped_from: Option<PathBuf>,
    pub dropped_to: Option<PathBuf>,
}

/// En qué va la operación, para la flecha.
#[derive(Clone, Copy, PartialEq)]
pub enum Trip {
    Idle,
    /// Paso y, si se sabe, cuánto lleva (0.0 a 1.0).
    Going(&'static str, Option<f32>),
    Done,
}

/// Los dos recuadros. `scan` es lo medido por la última simulación (si vale).
pub fn show(
    ui: &mut egui::Ui,
    source: &mut String,
    dest: &mut String,
    preview: &mut DestPreview,
    scan: Option<&Scan>,
    disks: &[Disk],
    trip: Trip,
) -> Clicked {
    let mut clicked = Clicked::default();
    let from = PathBuf::from(preflight::clean_path(source));
    let to = preview
        .update(preflight::clean_path(source), preflight::clean_path(dest))
        .to_path_buf();
    let disk = |p: &Path| disks.iter().find(|d| d.letter == drive_label(p));
    let bytes = scan.map(|s| s.bytes);
    // Sin ningún disco que enseñar, los recuadros no guardan sitio para él.
    let space = disk(&from).is_some() || disk(&to).is_some();
    let same_disk = !drive_label(&from).is_empty() && drive_label(&from) == drive_label(&to);

    let done = trip == Trip::Done;
    let (left, right) = pair(
        ui,
        trip,
        |ui| {
            let detail = match scan {
                _ if done => t("Ahora es un enlace", "It is now a link").to_owned(),
                Some(s) => format!("{}, {}", human_bytes(s.bytes), count(s.files, t("archivo", "file"), t("archivos", "files"))),
                None if from.file_name().is_some() => t("«Simular» mide su tamaño", "«Simulate» measures its size").to_owned(),
                None => t("Arrástrala aquí o usa un atajo", "Drag it here or use a shortcut").to_owned(),
            };
            let glyph = if done { icon::LINK } else { icon::FOLDER };
            title(ui, t("Desde", "From"), glyph, &from, t("Elige una carpeta", "Choose a folder"), &detail);
            clicked.browse_source = path_field(ui, source, r"C:\Users\X\AppData\Roaming\Discord");
            let after = bytes.filter(|_| !same_disk);
            if space {
                disk_space(ui, disk(&from), after.map(Change::Leaves), "");
            }
        },
        |ui| {
            let detail = match to.parent().filter(|_| to.file_name().is_some()) {
                Some(parent) => tr!("Dentro de {}", "Inside {}", parent.display()),
                None => t("Puede ser una carpeta que ya tengas", "It can be a folder you already have").to_owned(),
            };
            title(ui, t("Hacia", "To"), icon::FOLDER_PLUS, &to, t("Elige dónde guardarla", "Choose where to keep it"), &detail);
            clicked.browse_dest = path_field(ui, dest, r"D:\AppData");
            let note = if same_disk {
                t("Mismo disco: al instante, sin liberar espacio", "Same drive: instant, frees no space")
            } else {
                ""
            };
            if space {
                disk_space(ui, disk(&to), bytes.filter(|_| !same_disk).map(Change::Arrives), note);
            }
        },
    );
    clicked.dropped_from = drop_on(ui, left, Side::From);
    clicked.dropped_to = drop_on(ui, right, Side::To);
    clicked
}

/// Dos recuadros del mismo ancho con la flecha en medio. Devuelve dónde quedaron.
pub fn pair(ui: &mut egui::Ui, trip: Trip, left: impl FnOnce(&mut egui::Ui), right: impl FnOnce(&mut egui::Ui)) -> (egui::Rect, egui::Rect) {
    let width = ((ui.available_width() - ARROW_W) / 2.0).max(200.0);
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        // Al terminar, el origen ya es un enlace: su borde lo señala.
        let edge = if trip == Trip::Done { theme::colors().teal } else { theme::colors().border };
        let rect = column(ui, width, edge, left);
        arrow(ui, rect.height(), trip);
        (rect, column(ui, width, theme::colors().border, right))
    })
    .inner
}

/// Tarjetas con los tipos de enlace, en su recuadro.
pub fn kind_card(ui: &mut egui::Ui, kind: &mut LinkKind, enabled: impl Fn(LinkKind) -> bool) {
    theme::card(ui, None, |ui| {
        ui.label(t("Tipo de enlace", "Link type"));
        let options = LinkKind::ALL.map(|k| {
            let glyph = match k {
                LinkKind::Symlink => icon::LINK,
                LinkKind::Junction => icon::FOLDER_SIMPLE_PLUS,
                LinkKind::Hardlink => icon::FILE_PLUS,
            };
            (k, glyph, k.label(), k.summary())
        });
        kind_choices(theme::choices(ui, kind, &options, enabled));
    });
}

fn column(ui: &mut egui::Ui, width: f32, edge: Color32, add: impl FnOnce(&mut egui::Ui)) -> egui::Rect {
    ui.allocate_ui_with_layout(egui::vec2(width, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
        ui.spacing_mut().item_spacing = egui::vec2(8.0, 8.0);
        theme::card_frame(edge).show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui);
        });
    })
    .response
    .rect
}

/// La flecha: quieta, con el paso y cuánto lleva, o terminada.
fn arrow(ui: &mut egui::Ui, height: f32, trip: Trip) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ARROW_W, height), egui::Sense::hover());
    let mid = rect.center();
    // Mientras se mueve, los recuadros se apagan; la flecha no.
    let p = &ui.ctx().layer_painter(ui.layer_id()).with_clip_rect(ui.clip_rect());
    let big = |glyph: &str, color| {
        p.text(mid, egui::Align2::CENTER_CENTER, glyph, egui::FontId::proportional(theme::SIZE_TITLE), color);
    };
    let (step, part) = match trip {
        Trip::Idle => return big(icon::ARROW_RIGHT, theme::colors().accent_hover),
        Trip::Done => return big(icon::CHECK_CIRCLE, theme::colors().ok),
        Trip::Going(step, part) => (step, part),
    };
    let note = |dy: f32, text: String| {
        let font = egui::FontId::proportional(theme::SIZE_SMALL);
        p.text(mid + egui::vec2(0.0, dy), egui::Align2::CENTER_CENTER, text, font, theme::colors().text_weak);
    };
    note(-16.0, step.to_owned());
    let bar = egui::Rect::from_center_size(mid, egui::vec2(ARROW_W - 20.0, 6.0));
    p.rect_filled(bar, 3.0, theme::colors().border);
    let full = match part {
        Some(part) => {
            note(16.0, format!("{:.0} %", part * 100.0));
            egui::Rect::from_min_size(bar.min, egui::vec2(bar.width() * part, bar.height()))
        }
        // No se sabe cuánto falta: un tramo que va y viene.
        None => {
            let at = (ui.input(|i| i.time) * 2.0).sin() as f32 * 0.35;
            egui::Rect::from_center_size(bar.center() + egui::vec2(bar.width() * at, 0.0), egui::vec2(bar.width() * 0.3, bar.height()))
        }
    };
    p.rect_filled(full, 3.0, theme::colors().accent_hover);
}

fn line(ui: &mut egui::Ui, text: RichText) {
    theme::slide(ui, text);
}

fn small(text: impl Into<String>, color: Color32) -> RichText {
    RichText::new(text).size(theme::SIZE_SMALL).color(color)
}

/// Icono, nombre de la carpeta en grande y un dato debajo.
pub fn title(ui: &mut egui::Ui, role: &str, glyph: &str, path: &Path, empty: &str, detail: &str) {
    line(ui, small(role, theme::colors().text_weak));
    ui.horizontal(|ui| {
        ui.label(RichText::new(glyph).size(theme::ICON_HUGE).color(theme::colors().teal));
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            match path.file_name() {
                Some(name) => line(ui, theme::title(name.to_string_lossy())),
                None => line(ui, theme::title(empty).color(theme::colors().text_weak)),
            }
            line(ui, small(detail, theme::colors().text_weak));
        });
    });
}

/// Ruta editable con «Examinar» al lado. Devuelve `true` si se pulsó.
pub fn path_field(ui: &mut egui::Ui, value: &mut String, hint: &str) -> bool {
    ui.horizontal(|ui| {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let browse = ui
                .add_sized([40.0, theme::CONTROL_H], egui::Button::new(RichText::new(icon::FOLDER_OPEN).size(theme::ICON)))
                .on_hover_text(t("Examinar…", "Browse…"))
                .clicked();
            theme::path_field(ui, value, hint, ui.available_width());
            browse
        })
        .inner
    })
    .inner
}

/// Cómo cambia el espacio de un disco al mover (en bytes).
#[derive(Clone, Copy)]
pub enum Change {
    Leaves(u64),
    Arrives(u64),
}

impl Change {
    /// Espacio libre que quedará.
    pub fn after(self, d: &Disk) -> u64 {
        match self {
            Change::Leaves(b) => d.free.saturating_add(b).min(d.total),
            Change::Arrives(b) => d.free.saturating_sub(b),
        }
    }

    /// Lo que falta para que quepa (0 = cabe).
    fn missing(self, d: &Disk) -> u64 {
        match self {
            Change::Leaves(_) => 0,
            Change::Arrives(b) => missing_space(d.free, b),
        }
    }

    pub fn color(self, d: &Disk) -> Color32 {
        match self {
            Change::Leaves(_) => theme::colors().ok,
            Change::Arrives(_) if self.missing(d) > 0 => theme::colors().error,
            Change::Arrives(_) => theme::colors().text,
        }
    }
}

/// Barra de un disco: lo ocupado y, si hay cambio, lo que se irá o llegará.
pub fn space_meter(ui: &mut egui::Ui, d: &Disk, change: Option<Change>) {
    let used = d.used();
    let full = theme::level(used);
    let part = |b: u64| if d.total == 0 { 0.0 } else { b as f32 / d.total as f32 };
    match change {
        None => theme::meter(ui, &[(used, full)]),
        Some(Change::Leaves(b)) => {
            let moved = part(b).min(used);
            theme::meter(ui, &[(used - moved, full), (moved, theme::colors().ok)]);
        }
        Some(ch @ Change::Arrives(b)) => {
            let color = if ch.missing(d) > 0 { theme::colors().error } else { theme::colors().accent_hover };
            theme::meter(ui, &[(used, full), (part(b), color)]);
        }
    }
}

/// «Libres: 21 GB, después 39 GB», o cuánto falta.
fn space_text(d: &Disk, change: Option<Change>) -> RichText {
    let free = human_bytes(d.free);
    let Some(ch) = change else {
        return small(tr!("Libres: {free}", "Free: {free}"), theme::colors().text_weak);
    };
    let missing = ch.missing(d);
    let text = if missing > 0 {
        tr!("No cabe: faltan {}", "Not enough room: {} short", human_bytes(missing))
    } else {
        tr!("Libres: {free}, después {}", "Free: {free}, then {}", human_bytes(ch.after(d)))
    };
    small(text, ch.color(d))
}

/// Disco, barra y espacio antes / después. Ocupa siempre lo mismo, para que
/// los dos recuadros midan igual aunque falten datos.
fn disk_space(ui: &mut egui::Ui, disk: Option<&Disk>, change: Option<Change>, note: &str) {
    ui.add_space(8.0);
    ui.spacing_mut().item_spacing.y = 8.0;
    let Some(d) = disk else {
        line(ui, RichText::new(" "));
        ui.allocate_space(egui::vec2(0.0, 6.0)); // donde iría la barra
        line(ui, small(" ", theme::colors().text_weak));
        return;
    };
    line(ui, RichText::new(tr!("Disco {}", "Drive {}", d.letter)));
    space_meter(ui, d, change);
    line(ui, if note.is_empty() { space_text(d, change) } else { small(note, theme::colors().text_weak) });
}

/// ¿Están las dos rutas en el mismo disco?
pub fn same_drive(source: &str, dest: &str) -> bool {
    let letter = |p: &str| drive_label(Path::new(preflight::clean_path(p)));
    let from = letter(source);
    !from.is_empty() && from == letter(dest)
}

const SPACE_H: f32 = 24.0;

/// Vista «Sencilla»: el disco de la ruta, justo debajo de su campo. Sale siempre;
/// sin ruta, `missing` dice qué falta.
pub fn space_row(ui: &mut egui::Ui, path: &str, disks: &[Disk], change: Option<Change>, missing: &str) {
    let letter = drive_label(Path::new(preflight::clean_path(path)));
    let disk = disks.iter().find(|d| d.letter == letter);
    let text = match disk {
        Some(d) => space_text(d, change),
        None if letter.is_empty() => small(missing, theme::colors().text_weak),
        None => small(t("Sin datos de este disco", "No data for this drive"), theme::colors().text_weak),
    };
    let name = if letter.is_empty() { String::new() } else { tr!("Disco {letter}", "Drive {letter}") };
    under_field(ui, &name, |ui| {
        // El texto, siempre del mismo ancho: así las dos barras miden igual.
        const TEXT_W: f32 = 270.0;
        let bar = (ui.available_width() - TEXT_W - ui.spacing().item_spacing.x).max(60.0);
        ui.allocate_ui_with_layout(egui::vec2(bar, SPACE_H), egui::Layout::left_to_right(egui::Align::Center), |ui| {
            ui.set_min_size(egui::vec2(bar, SPACE_H));
            match disk {
                Some(d) => space_meter(ui, d, change),
                None => theme::meter(ui, &[]),
            }
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| line(ui, text));
    });
}

/// Como `space_row`, con solo una explicación (si los dos discos son el mismo).
pub fn space_note(ui: &mut egui::Ui, text: &str) {
    under_field(ui, "", |ui| line(ui, small(text, theme::colors().text_weak)));
}

fn under_field(ui: &mut egui::Ui, name: &str, add: impl FnOnce(&mut egui::Ui)) {
    ui.scope(|ui| {
        // Pegado a su campo, no a medio camino del siguiente.
        ui.add_space(4.0 - ui.spacing().item_spacing.y);
        ui.spacing_mut().interact_size.y = SPACE_H;
        ui.horizontal(|ui| {
            super::create_link::label_cell_sized(ui, small(name, theme::colors().text_weak), SPACE_H);
            add(ui);
        });
    });
}

/// Cuánto falta para que quepa, con el mismo margen que exige la simulación.
fn missing_space(free: u64, bytes: u64) -> u64 {
    preflight::space_needed(bytes).saturating_sub(free)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_space_counts_the_safety_margin() {
        assert_eq!(missing_space(1100, 1000), 0);
        assert_eq!(missing_space(1000, 1000), 100);
        assert_eq!(missing_space(0, 0), 0);
    }

    #[test]
    fn preview_adds_the_name_to_an_existing_folder() {
        let tmp = std::env::temp_dir();
        let mut p = DestPreview::default();
        let source = r"C:\Users\X\AppData\Roaming\Discord-inventado";
        assert_eq!(p.update(source, &tmp.display().to_string()), tmp.join("Discord-inventado"));
        assert_eq!(p.update(source, r"\\servidor\carpeta"), Path::new(r"\\servidor\carpeta"));
        assert_eq!(p.update("", ""), Path::new(""));
    }
}
