//! Lo que se cuenta al terminar.

use std::path::{Path, PathBuf};

use eframe::egui;
use egui_phosphor::regular as icon;

use crate::tr;
use crate::core::human_bytes;
use crate::core::i18n::{t, BIN};
use crate::core::journal::Operation;
use crate::core::preflight::{BACKUP_SUFFIX, with_suffix};
use crate::ui::{green, guide, help, motion, red, theme, yellow};
use crate::ui::manager::Freeing;
use crate::ui::move_visual::name_of;
use super::has_backup;
use super::page::Wish;
use super::plan::first_sentence;
use super::run::Ended;

/// Cómo es una noticia: de eso sale su color y su icono.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Tone {
    Good,
    Care,
    Bad,
}

pub(super) struct Note {
    tone: Tone,
    pub(super) title: String,
    pub(super) detail: String,
    /// Deja de contarse cuando esta carpeta ya no está.
    pub(super) about: Option<PathBuf>,
}

impl Note {
    pub(super) fn new(tone: Tone, title: impl Into<String>, detail: impl Into<String>) -> Self {
        Self { tone, title: title.into(), detail: detail.into(), about: None }
    }

    pub(super) fn show(&self, ui: &mut egui::Ui) {
        let mark = match self.tone {
            Tone::Good => (green(), icon::CHECK_CIRCLE),
            Tone::Care => (yellow(), icon::WARNING),
            Tone::Bad => (red(), icon::WARNING_CIRCLE),
        };
        guide::line(ui, mark, &self.title, &self.detail);
        if self.tone != Tone::Good {
            help::why(ui, &format!("{}. {}", self.title, self.detail));
        }
    }
}

/// Lo que se cuenta tras mover una.
pub(super) fn moved_notes(op: &Operation, not_released: Option<String>, permanent: bool) -> Vec<Note> {
    let mut notes = vec![Note::new(
        Tone::Good,
        moved_title(&op.source),
        tr!(
            "Sus archivos están en {}. Tus programas usan la ruta de siempre.",
            "Its files are in {}. Your programs use the usual path.",
            op.dest.display()
        ),
    )];
    let bak = with_suffix(&op.source, BACKUP_SUFFIX);
    if op.space_released {
        notes.push(released_note(permanent));
    } else if let Some(e) = not_released {
        notes.push(Note::new(
            Tone::Care,
            t("No se pudo quitar el original", "The original could not be removed"),
            tr!("{e}. Sigue en {}; usa «Liberar espacio» en Mis enlaces.", "{e}. It is still at {}; use «Free space» in My links.", bak.display()),
        ));
    } else if !op.same_volume {
        notes.push(Note {
            about: Some(bak.clone()),
            ..Note::new(
                Tone::Care,
                t("Falta recuperar el espacio", "The space is not back yet"),
                tr!(
                    "El original sigue en {}, por si quieres deshacer. Prueba antes tu programa y luego libéralo.",
                    "The original is still at {}, in case you want to undo. Try your program first and then free it.",
                    bak.display()
                ),
            )
        });
    }
    notes
}

fn released_note(permanent: bool) -> Note {
    let detail = if permanent {
        t("El original se borró. La única copia es la del destino.", "The original was deleted. The only copy is at the destination.").to_owned()
    } else {
        tr!(
            "El original está en la Papelera. El espacio se recupera al vaciarla.",
            "The original is in the {BIN}. You get the space back once you empty it.",
        )
    };
    Note::new(Tone::Care, t("Sin respaldo", "No backup"), detail)
}

/// «Liberar 1.2 GB». Después, el avance y cómo quedó, sin salir de la página.
pub(super) fn free_button(ui: &mut egui::Ui, ops: &[&Operation], freeing: Option<&Freeing>) -> Option<Wish> {
    let what = freeing.map(|f| matches!(f, Freeing::Working));
    motion::swap(ui, "free", what, |ui| free_state(ui, ops, freeing))
}

fn free_state(ui: &mut egui::Ui, ops: &[&Operation], freeing: Option<&Freeing>) -> Option<Wish> {
    match freeing {
        Some(Freeing::Working) => {
            ui.horizontal(|ui| {
                ui.add(egui::Spinner::new().size(theme::ICON));
                theme::status(ui, theme::colors().text, t("Liberando espacio…", "Freeing space…"));
            });
            return None;
        }
        Some(Freeing::Done(color, text)) => {
            // El icono del texto ya va delante.
            let (title, detail) = first_sentence(text.trim_start_matches(|c: char| ('\u{E000}'..='\u{F8FF}').contains(&c) || c == ' '));
            let glyph = if *color == green() { icon::CHECK_CIRCLE } else { icon::WARNING };
            guide::line(ui, (*color, glyph), title, detail);
            if *color != green() {
                help::why(ui, text);
            }
        }
        None => {}
    }
    let ops: Vec<_> = ops.iter().filter(|o| has_backup(o)).collect();
    if ops.is_empty() {
        return None;
    }
    let size = human_bytes(ops.iter().map(|o| o.bytes).sum());
    let button = theme::suggested(tr!("Liberar {size}", "Free {size}")).min_size(egui::vec2(ui.available_width(), theme::CONTROL_H));
    let tip = t("Quita el respaldo. Prueba antes que tu programa funciona.", "Removes the backup. Check first that your program works.");
    ui.add(button).on_hover_text(tip).clicked().then(|| Wish::Free(ops.iter().map(|o| o.id).collect()))
}

pub(super) fn moved_title(source: &Path) -> String {
    let name = name_of(source).unwrap_or_else(|| source.display().to_string());
    tr!("{name} ahora es un enlace", "{name} is now a link")
}

/// Lo que se cuenta al terminar una lista. El primero es el principal.
pub(super) fn ended_notes(ended: &Ended, left: usize) -> Vec<Note> {
    let done: Vec<_> = ended.done().collect();
    let mut notes = Vec::new();
    if !done.is_empty() {
        let title = if done.len() == 1 { t("1 carpeta movida", "1 folder moved").to_owned() } else { tr!("{} carpetas movidas", "{} folders moved", done.len()) };
        notes.push(Note::new(Tone::Good, title, t("Tus programas usan la ruta de siempre.", "Your programs use the usual path.")));
    }
    if left > 0 {
        let detail = if ended.cancelled() {
            t("Siguen en su sitio. Se borró la copia a medias.", "They are still in their place. The unfinished copy was deleted.")
        } else {
            t("En la lista dice por qué. No se borró nada.", "The list says why. Nothing was deleted.")
        };
        notes.push(Note::new(Tone::Care, tr!("{left} sin mover", "{left} not moved"), detail));
    }
    if done.iter().any(|(op, _)| op.space_released) {
        notes.push(released_note(ended.permanent));
    }
    let waiting: u64 = done.iter().map(|(op, _)| op).filter(|op| has_backup(op)).map(|op| op.bytes).sum();
    if waiting > 0 {
        notes.push(Note::new(
            Tone::Care,
            tr!("Falta recuperar {}", "{} not back yet", human_bytes(waiting)),
            t(
                "Los originales siguen de respaldo. Prueba antes tus programas y luego libéralos.",
                "The originals are still there as a backup. Try your programs first and then free them.",
            ),
        ));
    }
    notes
}
