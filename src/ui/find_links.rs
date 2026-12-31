//! «Buscar enlaces»: encuentra enlaces que no creó PathShift y los registra
//! para vigilarlos. Buscar es solo lectura; registrar solo escribe el journal.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc};
use std::time::Duration;

use eframe::egui;
use egui_phosphor::regular as icon;

use super::create_link::{path_row_drop, pick_folder};
use super::shortcuts::Side;
use super::{motion, theme, green, red, yellow};
use crate::app::{lock, SharedJournal};
use crate::core::journal::Stage;
use crate::core::scan::{self, ScanResult};
use crate::core::i18n::{os, t, SYSTEM};
use crate::core::{count, mover, preflight};
use crate::tr;

#[derive(Default)]
pub struct FindState {
    root: String,
    job: Option<ScanJob>,
    /// Resultado de la última búsqueda y qué enlaces están marcados.
    result: Option<(ScanResult, Vec<bool>)>,
    message: Option<(egui::Color32, String)>,
}

impl FindState {
    /// Carpeta donde buscar (al usar un atajo).
    pub fn set_root(&mut self, path: &std::path::Path) {
        if self.job.is_none() {
            self.root = path.display().to_string();
        }
    }

    /// Al cambiar de idioma: quita el mensaje escrito en el anterior.
    pub fn forget_texts(&mut self) {
        self.message = None;
    }
}

struct ScanJob {
    rx: mpsc::Receiver<ScanResult>,
    visited: Arc<AtomicU64>,
    cancel: Arc<AtomicBool>,
}

/// Devuelve `true` si se registró algún enlace (hay que revisar la lista).
pub fn show(ui: &mut egui::Ui, st: &mut FindState, journal: &SharedJournal) -> bool {
    poll(st);
    let idle = st.job.is_none();
    theme::card(ui, None, |ui| {
        ui.add_enabled_ui(idle, |ui| theme::form(ui, |ui| fields(ui, st)));
    });
    ui.add_space(theme::GAP);
    theme::card(ui, None, |ui| show_status(ui, st));
    ui.add_space(theme::GAP);

    let selected = st.result.as_ref().map_or(0, |(_, marks)| marks.iter().filter(|m| **m).count());
    let mut registered = false;
    ui.horizontal(|ui| {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if let Some(job) = &st.job {
                if ui.add(theme::button(t("Cancelar", "Cancel"))).clicked() {
                    job.cancel.store(true, Ordering::Relaxed);
                }
                return;
            }
            // Con enlaces marcados, lo siguiente es registrarlos: pasa a ser el principal.
            if selected > 0
                && ui
                    .add(theme::primary(&tr!("Registrar {selected}", "Register {selected}")))
                    .on_hover_text(t("Solo los apunta en PathShift. No cambia nada en el disco.", "It only notes them in PathShift. Nothing changes on disk."))
                    .clicked()
            {
                registered = register(st, journal);
            }
            let root = PathBuf::from(preflight::clean_path(&st.root));
            let can_search = root.is_absolute() && root.is_dir();
            let label = t("Buscar", "Search");
            let button = if selected > 0 { theme::button(label) } else { theme::primary(label) };
            if ui
                .add_enabled(can_search, button)
                .on_disabled_hover_text(t("Elige una carpeta que exista.", "Choose a folder that exists."))
                .clicked()
            {
                st.message = None;
                st.result = None;
                st.job = Some(start(ui.ctx(), journal, root));
            }
        });
    });
    show_links(ui, st);
    registered
}

/// Carpeta a revisar.
fn fields(ui: &mut egui::Ui, st: &mut FindState) {
    let (browse, dropped) = path_row_drop(
        ui,
        Side::From,
        t("Buscar en", "Search in"),
        t("Se buscan enlaces dentro de esta carpeta y sus subcarpetas.", "Links are searched for inside this folder and its subfolders."),
        &mut st.root,
        os!(r"C:\Users\X\AppData\Roaming", "/home/x/.config"),
    );
    if let Some(path) = dropped {
        st.set_root(&path);
    }
    if browse {
        if let Some(p) = pick_folder(t("Carpeta a revisar", "Folder to check"), &st.root) {
            st.root = p.display().to_string();
        }
    }
}

/// Recuadro de estado: qué hacer, cómo va la búsqueda o qué se encontró.
fn show_status(ui: &mut egui::Ui, st: &FindState) {
    let what = (st.job.is_some(), st.message.is_some(), st.result.as_ref().map(|(r, _)| r.links.len()));
    motion::swap(ui, "find_status", what, |ui| status(ui, st));
}

fn status(ui: &mut egui::Ui, st: &FindState) {
    if let Some(job) = &st.job {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(tr!(
                "Buscando… {} revisados", "Searching… {} checked",
                count(job.visited.load(Ordering::Relaxed), t("elemento", "item"), t("elementos", "items"))
            ));
        });
        ui.ctx().request_repaint_after(Duration::from_millis(150));
        return;
    }
    super::help::notice(ui, "message", st.message.as_ref().map(|(c, m)| (*c, m.as_str(), *c != super::green())), (0.0, 0.0));
    if st.message.is_some() {
        return;
    }
    let (color, glyph, title, detail) = match &st.result {
        None => (
            theme::colors().teal,
            icon::INFO,
            t("Elige una carpeta o un atajo del menú y pulsa «Buscar»", "Choose a folder or a menu shortcut and press «Search»").to_owned(),
            t("Solo mira: no cambia nada en el disco.", "It only looks: nothing changes on disk.").to_owned(),
        ),
        Some((r, _)) => {
            let new = r.links.iter().filter(|l| !l.known).count();
            let title = if r.links.is_empty() {
                t("No hay enlaces de carpeta aquí", "There are no folder links here").to_owned()
            } else {
                tr!(
                    "Encontré {}, {} sin registrar", "I found {}, {} not registered",
                    count(r.links.len() as u64, t("enlace de carpeta", "folder link"), t("enlaces de carpeta", "folder links")),
                    new
                )
            };
            let (color, glyph) = if r.cancelled { (yellow(), icon::WARNING) } else { (green(), icon::CHECK_CIRCLE) };
            (color, glyph, title, notes(r))
        }
    };
    theme::row(ui, "find_status", (color, glyph), |_| {}, |ui| {
        theme::status(ui, theme::colors().text, &title);
        if !detail.is_empty() {
            theme::help(ui, &detail);
        }
    });
}

/// Lo que se dejó fuera de la búsqueda, en una línea.
fn notes(r: &ScanResult) -> String {
    let links = |n: usize| count(n as u64, t("enlace", "link"), t("enlaces", "links"));
    let mut notes = Vec::new();
    if r.cancelled {
        notes.push(t("Búsqueda cancelada: puede faltar alguno", "Search cancelled: some may be missing").to_owned());
    }
    if r.system_skipped > 0 {
        notes.push(tr!("{} de {SYSTEM} ignorados", "{} from {SYSTEM} ignored", links(r.system_skipped)));
    }
    if r.file_links > 0 {
        notes.push(tr!("{} a archivos ignorados", "{} to files ignored", links(r.file_links)));
    }
    if r.unreadable > 0 {
        notes.push(tr!(
            "{} sin permiso de lectura", "{} without read permission",
            count(r.unreadable as u64, t("elemento", "item"), t("elementos", "items"))
        ));
    }
    notes.join(". ")
}

fn start(ctx: &egui::Context, journal: &SharedJournal, root: PathBuf) -> ScanJob {
    // Los ya registrados se toman ahora: la búsqueda no bloquea el journal.
    let known: Vec<PathBuf> = lock(journal)
        .ops()
        .iter()
        .filter(|o| o.stage == Stage::Done)
        .map(|o| o.source.clone())
        .collect();
    let (tx, rx) = mpsc::channel();
    let visited = Arc::new(AtomicU64::new(0));
    let cancel = Arc::new(AtomicBool::new(false));
    let (v, c, ctx) = (visited.clone(), cancel.clone(), ctx.clone());
    std::thread::spawn(move || {
        let _ = tx.send(scan::find_links(&root, &known, &v, &c));
        ctx.request_repaint();
    });
    ScanJob { rx, visited, cancel }
}

fn poll(st: &mut FindState) {
    let Some(job) = &st.job else { return };
    match job.rx.try_recv() {
        Ok(r) => {
            let marks = r.links.iter().map(|l| !l.known).collect();
            st.result = Some((r, marks));
            st.job = None;
        }
        Err(mpsc::TryRecvError::Empty) => {}
        Err(mpsc::TryRecvError::Disconnected) => {
            st.job = None;
            st.message = Some((red(), t("\u{E4F8} La búsqueda se detuvo inesperadamente.", "\u{E4F8} The search stopped unexpectedly.").into()));
        }
    }
}

/// Lista de enlaces encontrados, con una casilla en los que se pueden registrar.
fn show_links(ui: &mut egui::Ui, st: &mut FindState) {
    let searching = (st.job.is_some(), st.result.is_some());
    let mut found: Vec<_> = st.result.iter_mut().flat_map(|(r, marks)| r.links.iter().zip(marks)).collect();
    ui.add_space(theme::GAP);
    let keys: Vec<_> = found.iter().map(|(l, _)| egui::Id::new(&l.path)).collect();
    let mut lines = motion::leaving(ui.ctx(), "found", searching, &keys, theme::colors().bg);
    for ((link, mark), key) in found.iter_mut().zip(&keys) {
        lines.row(ui, *key, |ui| found_row(ui, link, mark));
    }
    lines.end(ui);
}

fn found_row(ui: &mut egui::Ui, link: &scan::FoundLink, mark: &mut bool) {
    let route = format!("{}  >  {}", link.path.display(), link.target.display());
    let name = link.path.file_name().unwrap_or(link.path.as_os_str()).to_string_lossy();
    let mut toggled = false;
    theme::row_with(
        ui,
        &link.path,
        |ui| {
            ui.spacing_mut().interact_size.y = 24.0;
            let mut known = true;
            let value = if link.known { &mut known } else { &mut *mark };
            ui.add_enabled(!link.known, egui::Checkbox::without_text(value));
        },
        |ui| {
            let tag = if link.known { t("ya registrado", "already registered") } else { link.kind.name() };
            ui.label(egui::RichText::new(tag).size(theme::SIZE_SMALL).color(theme::colors().text_weak));
        },
        |ui| {
            toggled = theme::slide_with(ui, name, egui::Sense::click()).clicked();
            let text = egui::RichText::new(&route).size(theme::SIZE_SMALL).color(theme::colors().text_weak);
            theme::slide(ui, text);
        },
    );
    if toggled && !link.known {
        *mark = !*mark;
    }
    theme::divider(ui);
}

/// Apunta los marcados en el registro. Devuelve `true` si se registró alguno.
fn register(st: &mut FindState, journal: &SharedJournal) -> bool {
    let Some((r, marks)) = st.result.take() else { return false };
    let mut j = lock(journal);
    let (mut ok, mut errors) = (0u64, Vec::new());
    for (link, _) in r.links.iter().zip(marks).filter(|(l, m)| *m && !l.known) {
        match mover::register(&mut j, &link.path, &link.target, link.kind) {
            Ok(_) => ok += 1,
            Err(e) => errors.push(e.to_string()),
        }
    }
    st.message = Some(if errors.is_empty() {
        (
            green(),
            tr!(
                "\u{E184} {}. Míralos en «Mis enlaces».", "\u{E184} {}. See them in «My links».",
                count(ok, t("enlace registrado", "registered link"), t("enlaces registrados", "registered links"))
            ),
        )
    } else {
        (
            red(),
            tr!("Se registraron {ok}; con problemas: {}", "{ok} were registered; with problems: {}", errors.join("; ")),
        )
    });
    ok > 0
}
