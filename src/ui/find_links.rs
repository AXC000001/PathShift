//! «Buscar enlaces»: encuentra enlaces que no creó PathShift y los registra
//! para vigilarlos. Buscar es solo lectura; registrar solo escribe el journal.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc};
use std::time::Duration;

use eframe::egui;

use super::create_link::{path_row, pick_folder};
use super::{theme, GREEN, RED, YELLOW};
use crate::app::{lock, SharedJournal};
use crate::core::journal::Stage;
use crate::core::scan::{self, ScanResult};
use crate::core::i18n::t;
use crate::core::{count, mover};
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
    let mut registered = false;
    egui::CollapsingHeader::new(t("🔎 Buscar enlaces que no creó PathShift", "🔎 Find links that PathShift did not create"))
        .default_open(false)
        .show(ui, |ui| {
            theme::help(ui, t(
                "Revisa una carpeta (solo lectura) y te deja registrar los enlaces que \
                 encuentre, para vigilarlos y repararlos igual que los tuyos.",
                "Checks a folder (read only) and lets you register the links it \
                 finds, to watch and repair them just like yours.",
            ));
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label(t("Atajos:", "Shortcuts:"));
                for (name, var) in [("%APPDATA%", "APPDATA"), ("%LOCALAPPDATA%", "LOCALAPPDATA")] {
                    if let Some(p) = std::env::var_os(var) {
                        if ui.small_button(name).clicked() {
                            st.root = PathBuf::from(p).display().to_string();
                        }
                    }
                }
            });
            if path_row(
                ui,
                t("Carpeta a revisar:", "Folder to check:"),
                t("Se buscan enlaces dentro de esta carpeta y sus subcarpetas.", "Links are searched for inside this folder and its subfolders."),
                &mut st.root,
                r"C:\Users\X\AppData\Roaming",
            ) {
                if let Some(p) = pick_folder(t("Carpeta a revisar", "Folder to check"), &st.root) {
                    st.root = p.display().to_string();
                }
            }
            ui.add_space(6.0);

            poll(st);
            if let Some(job) = &st.job {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(tr!(
                        "Buscando… {} revisados", "Searching… {} checked",
                        count(job.visited.load(Ordering::Relaxed), t("elemento", "item"), t("elementos", "items"))
                    ));
                    if ui.button(t("Cancelar", "Cancel")).clicked() {
                        job.cancel.store(true, Ordering::Relaxed);
                    }
                });
                ui.ctx().request_repaint_after(Duration::from_millis(150));
                return;
            }

            let root = PathBuf::from(st.root.trim());
            let can_search = root.is_absolute() && root.is_dir();
            if ui
                .add_enabled(can_search, egui::Button::new(t("🔎 Buscar", "🔎 Search")))
                .on_disabled_hover_text(t("Elige una carpeta que exista.", "Choose a folder that exists."))
                .clicked()
            {
                st.message = None;
                st.result = None;
                st.job = Some(start(ui.ctx(), journal, root));
            }

            if let Some((color, msg)) = &st.message {
                theme::status(ui, *color, msg);
            }
            if show_result(ui, st, journal) {
                registered = true;
            }
        });
    registered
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
            st.message = Some((RED, t("❌ La búsqueda se detuvo inesperadamente.", "❌ The search stopped unexpectedly.").into()));
        }
    }
}

/// Lista de resultados con casillas. Devuelve `true` si se registró algo.
fn show_result(ui: &mut egui::Ui, st: &mut FindState, journal: &SharedJournal) -> bool {
    let Some((r, marks)) = &mut st.result else { return false };
    ui.add_space(6.0);
    if r.cancelled {
        ui.colored_label(YELLOW, t("Búsqueda cancelada: la lista puede estar incompleta.", "Search cancelled: the list may be incomplete."));
    }
    let new = r.links.iter().filter(|l| !l.known).count() as u64;
    ui.label(tr!(
        "Encontré {} ({} sin registrar).", "I found {} ({} not registered).",
        count(r.links.len() as u64, t("enlace de carpeta", "folder link"), t("enlaces de carpeta", "folder links")),
        new
    ));
    let mut notes = Vec::new();
    if r.system_skipped > 0 {
        notes.push(tr!(
            "{} de Windows ignorados", "{} from Windows ignored",
            count(r.system_skipped as u64, t("enlace", "link"), t("enlaces", "links"))
        ));
    }
    if r.file_links > 0 {
        notes.push(tr!(
            "{} a archivos ignorados", "{} to files ignored",
            count(r.file_links as u64, t("enlace", "link"), t("enlaces", "links"))
        ));
    }
    if r.unreadable > 0 {
        notes.push(tr!(
            "{} sin permiso de lectura", "{} without read permission",
            count(r.unreadable as u64, t("elemento", "item"), t("elementos", "items"))
        ));
    }
    if !notes.is_empty() {
        ui.weak(format!("({})", notes.join(", ")));
    }

    egui::ScrollArea::vertical()
        .id_salt("found_links")
        .max_height(220.0)
        .show(ui, |ui| {
            for (link, mark) in r.links.iter().zip(marks.iter_mut()) {
                let text = format!(
                    "{}  ->  {}   ({})",
                    link.path.display(),
                    link.target.display(),
                    link.kind.name()
                );
                if link.known {
                    ui.add_enabled(false, egui::Checkbox::new(&mut true, text))
                        .on_disabled_hover_text(t("Ya está registrado.", "Already registered."));
                } else {
                    ui.checkbox(mark, text);
                }
            }
        });

    let selected = marks.iter().filter(|m| **m).count();
    let mut registered = false;
    if new > 0
        && ui
            .add_enabled(
                selected > 0,
                egui::Button::new(tr!("📌 Registrar seleccionados ({selected})", "📌 Register selected ({selected})")),
            )
            .on_hover_text(t("Solo los apunta en el registro. No cambia nada en el disco.", "It only notes them in the log. Nothing changes on disk."))
            .clicked()
    {
        let mut j = lock(journal);
        let (mut ok, mut errors) = (0u64, Vec::new());
        for (link, _) in r.links.iter().zip(marks.iter()).filter(|(l, m)| **m && !l.known) {
            match mover::register(&mut j, &link.path, &link.target, link.kind) {
                Ok(_) => ok += 1,
                Err(e) => errors.push(e.to_string()),
            }
        }
        st.message = Some(if errors.is_empty() {
            (
                GREEN,
                tr!("✅ {} para vigilar.", "✅ {} to watch.", count(ok, t("enlace registrado", "registered link"), t("enlaces registrados", "registered links"))),
            )
        } else {
            (
                RED,
                tr!(
                    "Se registraron {ok}; con problemas: {}", "{ok} were registered; with problems: {}",
                    errors.join("; ")
                ),
            )
        });
        st.result = None;
        registered = ok > 0;
    }
    registered
}
