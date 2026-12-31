//! Los dos recuadros de «Mover carpeta» y «Solo enlazar», con su flecha, y las tarjetas del
//! tipo de enlace. Solo dibuja.

use std::path::{Path, PathBuf};

use eframe::egui::{self, Color32, RichText};
use egui_phosphor::regular as icon;

use super::shortcuts::{drop_on, Side};
use super::sys::window;
use super::{motion, theme};
use crate::core::i18n::{os, t};
use crate::core::preflight::{self, drive_label, Scan};
use crate::core::volume::{self, Disk};
use crate::core::sys::links::KINDS;
use crate::core::LinkKind;
use crate::core::{count, human_bytes};
use crate::tr;

/// Alto del hueco de la flecha entre los dos recuadros.
const ARROW_H: f32 = 36.0;

/// Nueva ubicación real: si se escribió una carpeta que ya existe, con el nombre
/// añadido. Se guarda para no preguntar al disco en cada fotograma.
#[derive(Default)]
pub struct DestPreview {
    typed: (String, String),
    dest: PathBuf,
}

impl DestPreview {
    pub fn update(&mut self, source: &str, dest: &str) -> &Path {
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
    /// «+ Agregar».
    pub add: bool,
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

/// «D: 210 GB libres», del disco de `p` (vacío si no se sabe).
pub fn free_on(disks: &[Disk], p: &Path) -> String {
    let disk = disks.iter().find(|d| d.label == drive_label(p));
    disk.map_or_else(String::new, |d| tr!("{} {} libres", "{} {} free", d.name(), human_bytes(d.free)))
}

/// Ejemplo de dónde guardar.
pub const OTHER_DRIVE: &str = os!(r"D:\AppData", "/mnt/datos");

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
    let free = |p: &Path| free_on(disks, p);
    // Es el mismo disco: basta con decir una vez cuánto le queda, en «Hacia».
    let same_disk = !drive_label(&from).is_empty() && drive_label(&from) == drive_label(&to);
    let done = trip == Trip::Done;
    let (top, bottom) = pair(
        ui,
        trip,
        |ui| {
            let detail = match scan {
                _ if done => t("Ahora es un enlace", "It is now a link").to_owned(),
                Some(s) => format!("{}, {}", human_bytes(s.bytes), count(s.files, t("archivo", "file"), t("archivos", "files"))),
                None => match from.parent().filter(|_| from.file_name().is_some()) {
                    Some(parent) => parent.display().to_string(),
                    None if window::takes_drops() => t("Arrastra aquí una o varias, o usa un atajo", "Drag one or more here, or use a shortcut").to_owned(),
                    None => t("Copia una o varias y pulsa Ctrl + V, o usa un atajo", "Copy one or more and press Ctrl + V, or use a shortcut").to_owned(),
                },
            };
            let glyph = if done { icon::LINK } else { icon::FOLDER };
            let head = Head { role: t("Desde", "From"), side: &if same_disk { String::new() } else { free(&from) }, glyph, name: name_of(&from), empty: t("Elige una carpeta", "Choose a folder"), detail: &detail, add: !done };
            clicked.add = head.show(ui);
            // Con varias, aquí va la lista (`move_link::list_boxes`).
            clicked.browse_source = motion::swap(ui, "from", 1, |ui| path_field(ui, source, os!(r"C:\Users\X\AppData\Roaming\Discord", "/home/x/.config/discord")));
        },
        |ui| {
            let detail = match to.parent().filter(|_| to.file_name().is_some()) {
                Some(parent) => tr!("Dentro de {}", "Inside {}", parent.display()),
                None => t("Puede ser una carpeta que ya tengas", "It can be a folder you already have").to_owned(),
            };
            Head { role: t("Hacia", "To"), side: &free(&to), glyph: icon::FOLDER_PLUS, name: name_of(&to), empty: t("Elige dónde guardarla", "Choose where to keep it"), detail: &detail, add: false }.show(ui);
            clicked.browse_dest = path_field(ui, dest, OTHER_DRIVE);
        },
    );
    clicked.dropped_from = drop_on(ui, top, Side::From);
    clicked.dropped_to = drop_on(ui, bottom, Side::To);
    clicked
}

/// Dos recuadros, uno sobre otro, con la flecha en medio. Devuelve dónde quedaron.
pub fn pair(ui: &mut egui::Ui, trip: Trip, top: impl FnOnce(&mut egui::Ui), bottom: impl FnOnce(&mut egui::Ui)) -> (egui::Rect, egui::Rect) {
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        // Al terminar, el origen ya es un enlace: su borde lo señala.
        let edge = if trip == Trip::Done { theme::colors().teal } else { theme::colors().border };
        let first = framed(ui, edge, top);
        arrow(ui, trip);
        (first, framed(ui, theme::colors().border, bottom))
    })
    .inner
}

/// Tarjetas con los tipos de enlace, en su recuadro. Si el sistema solo tiene uno, no hay nada que elegir.
pub fn kind_card(ui: &mut egui::Ui, kind: &mut LinkKind, enabled: impl Fn(LinkKind) -> bool) {
    if KINDS.len() < 2 {
        return;
    }
    ui.add_space(theme::GAP);
    theme::card(ui, None, |ui| {
        ui.label(t("Tipo de enlace", "Link type"));
        let option = |k: &LinkKind| {
            let glyph = match k {
                LinkKind::Symlink => icon::LINK,
                LinkKind::Junction => icon::FOLDER_SIMPLE_PLUS,
                LinkKind::Hardlink => icon::FILE_PLUS,
            };
            (*k, glyph, k.label(), k.summary())
        };
        let options: Vec<_> = KINDS.iter().map(option).collect();
        kind_help(theme::choices(ui, kind, &options, enabled));
    });
}

/// Ayuda de cada tipo de enlace al pasar el ratón.
fn kind_help(resps: Vec<egui::Response>) {
    for (k, resp) in KINDS.iter().zip(resps) {
        if resp.sense.click {
            resp.on_hover_text(k.tooltip());
        } else {
            resp.on_hover_text(tr!("{}\n\n(No disponible aquí)", "{}\n\n(Not available here)", k.tooltip()));
        }
    }
}

fn framed(ui: &mut egui::Ui, edge: Color32, add: impl FnOnce(&mut egui::Ui)) -> egui::Rect {
    let frame = theme::lit_frame(ui, theme::card_frame(edge), |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing = egui::vec2(8.0, 8.0);
        add(ui);
    });
    frame.response.rect
}

/// La flecha: quieta, con el paso y cuánto lleva al lado, o terminada.
fn arrow(ui: &mut egui::Ui, trip: Trip) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), ARROW_H), egui::Sense::hover());
    // Mientras se mueve, los recuadros se apagan; la flecha no. Pero sí aparece con su página.
    let mut p = ui.ctx().layer_painter(ui.layer_id()).with_clip_rect(ui.clip_rect());
    p.set_opacity(ui.painter().opacity());
    let (glyph, color) = match trip {
        Trip::Done => (icon::CHECK_CIRCLE, theme::colors().ok),
        _ => (icon::ARROW_DOWN, theme::colors().accent_hover),
    };
    p.text(rect.center(), egui::Align2::CENTER_CENTER, glyph, egui::FontId::proportional(theme::SIZE_TITLE), color);
    if let Trip::Going(step, part) = trip {
        let text = part.map_or_else(|| step.to_owned(), |part| format!("{step} · {:.0} %", part * 100.0));
        let at = rect.center() + egui::vec2(20.0, 0.0);
        p.text(at, egui::Align2::LEFT_CENTER, text, egui::FontId::proportional(theme::SIZE_SMALL), theme::colors().text_weak);
    }
}

fn line(ui: &mut egui::Ui, text: RichText) {
    theme::slide(ui, text);
}

fn small(text: impl Into<String>, color: Color32) -> RichText {
    RichText::new(text).size(theme::SIZE_SMALL).color(color)
}

/// Nombre de la carpeta, si lo tiene.
pub fn name_of(path: &Path) -> Option<String> {
    path.file_name().map(|n| n.to_string_lossy().into_owned())
}

/// Lo de arriba de un recuadro: qué es y un dato a su derecha; debajo, icono, nombre en grande
/// y `detail`.
pub struct Head<'a> {
    pub role: &'a str,
    pub side: &'a str,
    pub glyph: &'a str,
    pub name: Option<String>,
    /// Lo que se lee sin nombre.
    pub empty: &'a str,
    pub detail: &'a str,
    /// Con «+ Agregar».
    pub add: bool,
}

impl Head<'_> {
    /// `true`: se pulsó «+ Agregar».
    pub fn show(self, ui: &mut egui::Ui) -> bool {
        let weak = theme::colors().text_weak;
        ui.scope(|ui| {
            ui.spacing_mut().interact_size.y = 0.0;
            ui.horizontal(|ui| {
                ui.label(small(self.role, weak));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| line(ui, small(self.side, weak)));
            });
        });
        ui.horizontal(|ui| {
            ui.label(RichText::new(self.glyph).size(theme::ICON_HUGE).color(theme::colors().teal));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let text = format!("{} {}", icon::PLUS, t("Agregar", "Add"));
                let files = super::explorer();
                let tip = if window::takes_drops() {
                    tr!("Añadir más carpetas. Puedes marcar varias a la vez, arrastrarlas aquí o copiarlas en {files} y pegarlas con Ctrl + V.", "Add more folders. You can select several at once, drag them here, or copy them in {files} and paste them with Ctrl + V.")
                } else {
                    tr!("Añadir más carpetas. Puedes marcar varias a la vez, o copiarlas en {files} y pegarlas con Ctrl + V.", "Add more folders. You can select several at once, or copy them in {files} and paste them with Ctrl + V.")
                };
                let add = self.add && ui.add(theme::button(text).min_size(egui::vec2(0.0, theme::ROW_H))).on_hover_text(tip).clicked();
                ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    match self.name {
                        Some(name) => line(ui, theme::title(name)),
                        None => line(ui, theme::title(self.empty).color(weak)),
                    }
                    line(ui, small(self.detail, weak));
                });
                add
            })
            .inner
        })
        .inner
    }
}

/// Ruta editable con «Examinar» al lado. Devuelve `true` si se pulsó.
pub fn path_field(ui: &mut egui::Ui, value: &mut String, hint: &str) -> bool {
    ui.horizontal(|ui| {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let browse = ui
                .add_sized([40.0, theme::CONTROL_H], theme::button(RichText::new(icon::FOLDER_OPEN).size(theme::ICON)))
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

/// Cuánto falta para que quepa, con el mismo margen que exige la simulación.
fn missing_space(free: u64, bytes: u64) -> u64 {
    preflight::space_needed(bytes).saturating_sub(free)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::safe_fs::test_util::full;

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
        let source = &full("x/Discord-inventado").display().to_string();
        assert_eq!(p.update(source, &tmp.display().to_string()), tmp.join("Discord-inventado"));
        let network = os!(r"\\servidor\carpeta", "/red/carpeta");
        assert_eq!(p.update(source, network), Path::new(network));
        assert_eq!(p.update("", ""), Path::new(""));
    }
}
