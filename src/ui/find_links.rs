//! «Buscar enlaces»: encuentra enlaces que no creó PathShift y los registra
//! para vigilarlos. Buscar es solo lectura; registrar solo escribe el journal.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc};
use std::time::Duration;

use eframe::egui;

use super::create_link::path_row;
use super::{GREEN, RED, YELLOW};
use crate::app::{lock, SharedJournal};
use crate::core::journal::Stage;
use crate::core::scan::{self, ScanResult};
use crate::core::{count, mover};

#[derive(Default)]
pub struct FindState {
    root: String,
    job: Option<ScanJob>,
    /// Resultado de la última búsqueda y qué enlaces están marcados.
    result: Option<(ScanResult, Vec<bool>)>,
    message: Option<(egui::Color32, String)>,
}

struct ScanJob {
    rx: mpsc::Receiver<ScanResult>,
    visited: Arc<AtomicU64>,
    cancel: Arc<AtomicBool>,
}

/// Devuelve `true` si se registró algún enlace (hay que revisar la lista).
pub fn show(ui: &mut egui::Ui, st: &mut FindState, journal: &SharedJournal) -> bool {
    let mut registered = false;
    egui::CollapsingHeader::new("🔎 Buscar enlaces que no creó PathShift")
        .default_open(false)
        .show(ui, |ui| {
            ui.weak(
                "Revisa una carpeta (solo lectura) y te deja registrar los enlaces que \
                 encuentre, para vigilarlos y repararlos igual que los tuyos.",
            );
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label("Atajos:");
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
                "Carpeta a revisar:",
                "Se buscan enlaces dentro de esta carpeta y sus subcarpetas.",
                &mut st.root,
                r"C:\Users\tú\AppData\Roaming",
            ) {
                if let Some(p) = rfd::FileDialog::new()
                    .set_title("Carpeta a revisar")
                    .pick_folder()
                {
                    st.root = p.display().to_string();
                }
            }
            ui.add_space(6.0);

            poll(st);
            if let Some(job) = &st.job {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(format!(
                        "Buscando… {} revisados",
                        count(job.visited.load(Ordering::Relaxed), "elemento", "elementos")
                    ));
                    if ui.button("Cancelar").clicked() {
                        job.cancel.store(true, Ordering::Relaxed);
                    }
                });
                ui.ctx().request_repaint_after(Duration::from_millis(150));
                return;
            }

            let root = PathBuf::from(st.root.trim());
            let can_search = root.is_absolute() && root.is_dir();
            if ui
                .add_enabled(can_search, egui::Button::new("🔎 Buscar"))
                .on_disabled_hover_text("Elige una carpeta que exista.")
                .clicked()
            {
                st.message = None;
                st.result = None;
                st.job = Some(start(ui.ctx(), journal, root));
            }

            if let Some((color, msg)) = &st.message {
                ui.colored_label(*color, msg);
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
            st.message = Some((RED, "❌ La búsqueda se detuvo inesperadamente.".into()));
        }
    }
}

/// Lista de resultados con casillas. Devuelve `true` si se registró algo.
fn show_result(ui: &mut egui::Ui, st: &mut FindState, journal: &SharedJournal) -> bool {
    let Some((r, marks)) = &mut st.result else { return false };
    ui.add_space(6.0);
    if r.cancelled {
        ui.colored_label(YELLOW, "Búsqueda cancelada: la lista puede estar incompleta.");
    }
    let new = r.links.iter().filter(|l| !l.known).count() as u64;
    ui.label(format!(
        "Encontré {} ({} sin registrar).",
        count(r.links.len() as u64, "enlace de carpeta", "enlaces de carpeta"),
        new
    ));
    let mut notes = Vec::new();
    if r.system_skipped > 0 {
        notes.push(format!(
            "{} de Windows ignorados",
            count(r.system_skipped as u64, "enlace", "enlaces")
        ));
    }
    if r.file_links > 0 {
        notes.push(format!(
            "{} a archivos ignorados",
            count(r.file_links as u64, "enlace", "enlaces")
        ));
    }
    if r.unreadable > 0 {
        notes.push(format!(
            "{} sin permiso de lectura",
            count(r.unreadable as u64, "elemento", "elementos")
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
                        .on_disabled_hover_text("Ya está registrado.");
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
                egui::Button::new(format!("📌 Registrar seleccionados ({selected})")),
            )
            .on_hover_text("Solo los apunta en el registro. No cambia nada en el disco.")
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
                format!("✅ {} para vigilar.", count(ok, "enlace registrado", "enlaces registrados")),
            )
        } else {
            (
                RED,
                format!(
                    "Se registraron {ok}; con problemas: {}",
                    errors.join("; ")
                ),
            )
        });
        st.result = None;
        registered = ok > 0;
    }
    registered
}
