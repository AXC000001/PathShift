//! Pestaña «Gestionar»: operaciones hechas, estado del enlace, liberar espacio y deshacer.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc};
use std::time::Duration;

use eframe::egui;

use super::{GREEN, RED, YELLOW};
use crate::app::{lock, SharedJournal};
use crate::core::health::{self, Health};
use crate::core::journal::{Operation, Stage};
use crate::core::preflight::{with_suffix, BACKUP_SUFFIX};
use crate::core::settings::Settings;
use crate::core::{count, human_bytes, mover, volume};

#[derive(Default)]
pub struct ManagerState {
    confirm: Option<Confirm>,
    job: Option<Job>,
    message: Option<(egui::Color32, String)>,
    /// Estado de cada enlace (por id de operación), calculado en `refresh`.
    health: HashMap<u64, Health>,
    checked: bool,
    search: super::find_links::FindState,
}

impl ManagerState {
    pub fn is_busy(&self) -> bool {
        self.job.is_some()
    }

    /// Revisa todos los enlaces de operaciones completadas.
    pub fn refresh(&mut self, journal: &SharedJournal) {
        let Ok(j) = journal.try_lock() else { return };
        // Las unidades solo se consultan si hace falta buscar un disco perdido.
        let mut volumes = None;
        let mut map = HashMap::new();
        for op in j.ops().iter().filter(|o| o.stage == Stage::Done) {
            let mut h = health::check(op, &[]);
            let lost = matches!(
                h,
                Health::TargetMissing { .. } | Health::SourceMissing { .. }
            );
            if lost && h.repair_targets().is_empty() {
                h = health::check(op, volumes.get_or_insert_with(volume::mounted));
            }
            map.insert(op.id, h);
        }
        self.health = map;
        self.checked = true;
    }

    /// Cuántos enlaces tienen problemas (según la última revisión).
    pub fn problems(&self) -> usize {
        self.health.values().filter(|h| !h.is_ok()).count()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    ReleaseSpace,
    Undo,
    DiscardLeftovers,
    Repair,
}

struct Confirm {
    action: Action,
    op: Operation,
    checked: bool,
    /// Para `Repair`: nueva ruta de destino.
    target: Option<PathBuf>,
}

impl Confirm {
    fn new(action: Action, op: &Operation) -> Self {
        Self {
            action,
            op: op.clone(),
            checked: false,
            target: None,
        }
    }
}

struct Job {
    action: Action,
    rx: mpsc::Receiver<Result<String, String>>,
    copied: Arc<AtomicU64>,
    total: u64,
    permanent: bool,
}

pub fn show(ui: &mut egui::Ui, st: &mut ManagerState, journal: Option<&SharedJournal>, cfg: &Settings) {
    ui.horizontal(|ui| {
        ui.heading("Gestionar");
        ui.add_space(12.0);
        if ui
            .add_enabled(st.job.is_none(), egui::Button::new("🔄 Revisar enlaces"))
            .on_hover_text("Comprueba otra vez que cada enlace funciona.")
            .clicked()
        {
            st.checked = false;
        }
    });
    ui.weak(
        "Carpetas que moviste con PathShift y enlaces que registraste: estado del enlace, \
         reparar, liberar espacio o deshacer.",
    );
    ui.add_space(8.0);

    poll_job(st);
    let Some(journal) = journal else {
        ui.colored_label(RED, "No se pudo abrir el registro de operaciones.");
        return;
    };
    if !st.checked && st.job.is_none() {
        st.refresh(journal);
    }

    if let Some(job) = &st.job {
        show_progress(ui, job);
        return; // el journal está ocupado mientras tanto
    }
    if super::find_links::show(ui, &mut st.search, journal) {
        st.checked = false;
    }
    ui.add_space(8.0);
    if let Some((color, msg)) = &st.message {
        ui.colored_label(*color, msg);
        ui.add_space(8.0);
    }

    let ops: Vec<(Operation, bool)> = match journal.try_lock() {
        Ok(j) => j
            .ops()
            .iter()
            .rev()
            .map(|o| (o.clone(), mover::superseded(&j, o.id)))
            .collect(),
        Err(_) => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Hay otra operación en curso…");
            });
            ui.ctx().request_repaint_after(Duration::from_millis(250));
            return;
        }
    };
    if ops.is_empty() {
        ui.weak(
            "Todavía no hay nada. Usa «Crear enlace > Mover y enlazar», o busca enlaces \
             que ya tengas.",
        );
        return;
    }

    // Operaciones terminadas que ya no dejan nada en disco: se pueden quitar.
    let finished: Vec<u64> = ops
        .iter()
        .filter(|(op, _)| mover::can_forget(op))
        .map(|(op, _)| op.id)
        .collect();
    let mut forget = None;
    if !finished.is_empty() {
        let label = format!("🧹 Limpiar historial ({})", finished.len());
        if ui
            .button(label)
            .on_hover_text(
                "Quita de la lista las operaciones deshechas o revertidas que ya no dejan \
                 nada en disco. No toca tus archivos.",
            )
            .clicked()
        {
            forget = Some(Forget::All(finished));
        }
        ui.add_space(6.0);
    }

    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            for (op, superseded) in &ops {
                if let Some(f) = op_card(ui, st, op, *superseded, cfg.permanent_delete()) {
                    forget = Some(f);
                }
                ui.add_space(6.0);
            }
        });
    match forget {
        Some(Forget::Unregister(id)) => {
            st.message = Some(match mover::unregister(&mut lock(journal), id) {
                Ok(()) => (
                    GREEN,
                    "✅ Ya no se vigila ese enlace. El enlace y tus datos siguen igual.".to_owned(),
                ),
                Err(e) => (RED, format!("❌ {e}")),
            });
            st.checked = false;
        }
        Some(Forget::All(ids)) => {
            let mut j = lock(journal);
            let result = ids.iter().try_for_each(|id| mover::forget(&mut j, *id));
            st.message = Some(match result {
                Ok(()) => (
                    GREEN,
                    format!(
                        "✅ Historial limpio: se quitaron {}. Tus archivos no se tocaron.",
                        count(ids.len() as u64, "operación", "operaciones")
                    ),
                ),
                Err(e) => (RED, format!("❌ {e}")),
            });
        }
        Some(Forget::One(id)) => {
            st.message = Some(match mover::forget(&mut lock(journal), id) {
                Ok(()) => (GREEN, "✅ Quitada del historial. Tus archivos no se tocaron.".to_owned()),
                Err(e) => (RED, format!("❌ {e}")),
            });
        }
        None => {}
    }

    confirm_window(ui.ctx(), st, journal, cfg);
}

/// Entradas que el usuario pidió sacar del registro.
enum Forget {
    /// «Dejar de vigilar» un enlace registrado.
    Unregister(u64),
    /// «Quitar del historial» una operación terminada.
    One(u64),
    /// «Limpiar historial».
    All(Vec<u64>),
}

/// Devuelve qué quitar del registro, si se pulsó alguno de esos botones.
fn op_card(
    ui: &mut egui::Ui,
    st: &mut ManagerState,
    op: &Operation,
    superseded: bool,
    permanent: bool,
) -> Option<Forget> {
    let mut forget = None;
    egui::Frame::group(ui.style()).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.strong(format!("{}  ->  {}", op.source.display(), op.dest.display()));
        if op.registered {
            ui.weak(format!("{} · registrado (no lo creó PathShift)", op.kind.name()));
        } else {
            ui.weak(format!(
                "{} · {} · {}",
                op.kind.name(),
                human_bytes(op.bytes),
                op.stage.label()
            ));
        }

        match op.stage {
            Stage::Done => {
                if done_card(ui, st, op, permanent) {
                    forget = Some(Forget::Unregister(op.id));
                }
            }
            Stage::Undone => {
                ui.colored_label(
                    GREEN,
                    format!("↩ Deshecha: los datos volvieron a {}.", op.source.display()),
                );
                let left = if superseded { Vec::new() } else { mover::leftovers(op) };
                if superseded {
                    ui.weak("Después volviste a mover esta carpeta: lo que quede se gestiona en esa operación.");
                } else if !left.is_empty() {
                    let list: Vec<String> = left.iter().map(|p| p.display().to_string()).collect();
                    ui.colored_label(
                        YELLOW,
                        format!("Quedan copias sobrantes ocupando espacio: {}", list.join(", ")),
                    );
                    let label = if permanent {
                        "🔥 Borrar sobrantes para siempre"
                    } else {
                        "🗑 Mandar sobrantes a la Papelera"
                    };
                    if ui.button(label).clicked() {
                        st.confirm = Some(Confirm::new(Action::DiscardLeftovers, op));
                    }
                }
            }
            Stage::RolledBack => {
                ui.weak("Se revirtió: no se movió nada.");
            }
            _ => {
                ui.colored_label(
                    YELLOW,
                    "⚠ Quedó a medias. Usa «Revertir» en el aviso de arriba.",
                );
            }
        }
        if mover::can_forget(op)
            && ui
                .small_button("🧹 Quitar del historial")
                .on_hover_text("Solo la quita de esta lista. No toca tus archivos.")
                .clicked()
        {
            forget = Some(Forget::One(op.id));
        }
    });
    forget
}

/// « «HDD»» si conocemos la etiqueta del disco de destino.
fn label_hint(op: &Operation) -> String {
    op.dest_volume
        .as_ref()
        .filter(|v| !v.label.is_empty())
        .map(|v| format!(" «{}»", v.label))
        .unwrap_or_default()
}

fn show_health(ui: &mut egui::Ui, op: &Operation, health: &Health) {
    let (src, dst) = (op.source.display(), op.dest.display());
    match health {
        Health::Ok => {
            ui.colored_label(GREEN, "✔ El enlace funciona.");
        }
        Health::TargetMissing {
            drive_present,
            found,
        } => {
            ui.colored_label(RED, format!("✖ No se encuentra {dst}."));
            if !found.is_empty() {
                ui.colored_label(
                    YELLOW,
                    format!(
                        "Encontré tus datos en otra unidad: parece que el disco{} cambió de letra.",
                        label_hint(op)
                    ),
                );
            } else if !drive_present {
                ui.colored_label(
                    YELLOW,
                    format!(
                        "La unidad {} no está conectada y no encuentro el disco{} con otra letra. \
                         Conéctalo y pulsa «Revisar enlaces». Mientras tanto no abras la \
                         aplicación que usa {src}: podría crear una carpeta nueva vacía.",
                        drive_of(&op.dest),
                        label_hint(op)
                    ),
                );
            } else {
                ui.colored_label(
                    YELLOW,
                    "La unidad está, pero la carpeta no: ¿se renombró, se movió o se borró?",
                );
            }
        }
        Health::SourceMissing { found } => {
            ui.colored_label(RED, format!("✖ El enlace de {src} desapareció."));
            if found.is_empty() {
                ui.colored_label(YELLOW, format!("Y tampoco encuentro tus datos en {dst}."));
            }
        }
        Health::SourceReplaced => {
            ui.colored_label(
                YELLOW,
                format!(
                    "⚠ En {src} ya no hay un enlace sino una carpeta normal (seguramente la \
                     aplicación creó una nueva al no encontrar sus datos). Tus datos siguen en \
                     {dst}. PathShift no toca esa carpeta; arreglar este caso llegará más adelante."
                ),
            );
        }
        Health::PointsElsewhere(t) => {
            ui.colored_label(
                YELLOW,
                format!(
                    "⚠ El enlace ahora apunta a {}, no a {dst}. Alguien lo cambió; PathShift no lo toca.",
                    t.display()
                ),
            );
        }
        Health::Other(e) => {
            ui.colored_label(RED, format!("✖ Problema con el enlace: {e}"));
        }
    }
}

/// Devuelve `true` si se pulsó «Dejar de vigilar» (solo enlaces registrados).
fn done_card(ui: &mut egui::Ui, st: &mut ManagerState, op: &Operation, permanent: bool) -> bool {
    let health = st
        .health
        .get(&op.id)
        .cloned()
        .unwrap_or_else(|| health::check(op, &[]));
    show_health(ui, op, &health);
    for target in health.repair_targets() {
        if ui
            .button(format!("🔧 Reparar: apuntar a {}", target.display()))
            .on_hover_text("Solo cambia el enlace. No mueve ni borra datos.")
            .clicked()
        {
            let mut c = Confirm::new(Action::Repair, op);
            c.target = Some(target.clone());
            st.confirm = Some(c);
        }
    }

    if op.registered {
        return ui
            .button("👁 Dejar de vigilar")
            .on_hover_text("Lo quita de esta lista. No toca el enlace ni tus datos.")
            .clicked();
    }

    let bak = with_suffix(&op.source, BACKUP_SUFFIX);
    let has_bak = !op.same_volume && bak.is_dir();
    if has_bak {
        ui.colored_label(
            YELLOW,
            format!(
                "El original sigue en {} ocupando unos {}.",
                bak.display(),
                human_bytes(op.bytes)
            ),
        );
    } else if !op.same_volume {
        ui.weak("Respaldo ya liberado.");
    }

    ui.horizontal(|ui| {
        let ok = health.is_ok();
        let (label, hover) = if permanent {
            ("🔥 Liberar espacio", "Borra para siempre el original apartado (.bak).")
        } else {
            ("🗑 Liberar espacio", "Manda el original apartado (.bak) a la Papelera.")
        };
        if has_bak
            && ui
                .add_enabled(ok, egui::Button::new(label))
                .on_hover_text(hover)
                .clicked()
        {
            st.confirm = Some(Confirm::new(Action::ReleaseSpace, op));
        }
        if ui
            .add_enabled(ok, egui::Button::new("↩ Deshacer"))
            .on_hover_text("Devuelve los datos a su sitio original y quita el enlace.")
            .on_disabled_hover_text("Primero hay que reparar el enlace.")
            .clicked()
        {
            st.confirm = Some(Confirm::new(Action::Undo, op));
        }
    });
    false
}

fn drive_of(p: &Path) -> String {
    p.components()
        .next()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn confirm_window(ctx: &egui::Context, st: &mut ManagerState, journal: &SharedJournal, cfg: &Settings) {
    let permanent = cfg.permanent_delete();
    if cfg.expert {
        // Modo experto: sin ventana, se hace al momento.
        if let Some(c) = st.confirm.take() {
            st.message = None;
            st.job = Some(start_job(ctx, journal.clone(), &c, permanent));
        }
        return;
    }
    let Some(c) = &mut st.confirm else { return };
    let (title, checkbox, go_label) = match c.action {
        Action::ReleaseSpace => (
            "¿Liberar espacio?",
            "Comprobé que la aplicación funciona bien con los datos movidos",
            "🗑 Mandar a la Papelera",
        ),
        Action::Undo => (
            "¿Deshacer?",
            "Cerré la aplicación que usa esta carpeta",
            "↩ Deshacer",
        ),
        Action::DiscardLeftovers => (
            "¿Mandar sobrantes a la Papelera?",
            "Comprobé que la aplicación funciona bien tras deshacer",
            "🗑 Mandar a la Papelera",
        ),
        Action::Repair => (
            "¿Reparar el enlace?",
            "Cerré la aplicación que usa esta carpeta",
            "🔧 Reparar",
        ),
    };
    let (mut start, mut cancel) = (false, false);

    egui::Window::new(title)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            ui.set_width(560.0); // ancho fijo: con un máximo, la ventana "tiembla"
            let op = &c.op;
            match c.action {
                Action::ReleaseSpace => {
                    let bak = with_suffix(&op.source, BACKUP_SUFFIX);
                    ui.label(format!(
                        "Se enviará {} (unos {}) a la Papelera de reciclaje.",
                        bak.display(),
                        human_bytes(op.bytes)
                    ));
                    ui.colored_label(
                        YELLOW,
                        format!(
                            "Ojo: mientras esté en la Papelera sigue ocupando espacio en {}. \
                             Vacía la Papelera para liberarlo de verdad.",
                            drive_of(&op.source)
                        ),
                    );
                    ui.label(format!(
                        "Podrás seguir deshaciendo: los datos se copiarían de vuelta desde {}.",
                        op.dest.display()
                    ));
                }
                Action::Undo => {
                    if op.same_volume {
                        ui.label("Mismo disco: los datos volverán a su sitio al instante.");
                    } else {
                        ui.label(format!(
                            "Se copiarán los datos (unos {}) de {} de vuelta a {}, y se quitará el enlace.",
                            human_bytes(op.bytes),
                            op.dest.display(),
                            op.source.display()
                        ));
                        ui.label(
                            "Se copia desde el destino porque tiene lo más reciente \
                             (lo que la aplicación haya guardado después de mover).",
                        );
                        ui.label(
                            "Las copias que sobren no se borran: podrás mandarlas a la Papelera después.",
                        );
                    }
                    ui.label("Si algo falla, el enlace queda como está y no se pierde nada.");
                }
                Action::DiscardLeftovers => {
                    let list: Vec<String> = mover::leftovers(op)
                        .iter()
                        .map(|p| p.display().to_string())
                        .collect();
                    ui.label(format!("Se enviará a la Papelera: {}", list.join(", ")));
                    ui.label(format!(
                        "Tus datos están a salvo en {}.",
                        op.source.display()
                    ));
                }
                Action::Repair => {
                    let target = c.target.as_deref().unwrap_or(Path::new("?"));
                    ui.label(format!(
                        "Se quitará el enlace roto de {} y se creará uno nuevo que apunte a {}.",
                        op.source.display(),
                        target.display()
                    ));
                    ui.label("No se mueve ni se borra ningún dato: solo cambia el enlace.");
                }
            }
            ui.add_space(8.0);
            ui.checkbox(&mut c.checked, checkbox);
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                cancel = ui.button("Cancelar").clicked();
                start = ui
                    .add_enabled(c.checked, egui::Button::new(go_label))
                    .on_disabled_hover_text("Marca la casilla primero.")
                    .clicked();
            });
        });

    if cancel {
        st.confirm = None;
    } else if start {
        if let Some(c) = st.confirm.take() {
            st.message = None;
            st.job = Some(start_job(ctx, journal.clone(), &c, permanent));
        }
    }
}

/// `permanent`: borrar respaldos para siempre en vez de a la Papelera (modo experto).
fn start_job(ctx: &egui::Context, journal: SharedJournal, c: &Confirm, permanent: bool) -> Job {
    let (tx, rx) = mpsc::channel();
    let copied = Arc::new(AtomicU64::new(0));
    let (counter, ctx, action, op) = (copied.clone(), ctx.clone(), c.action, c.op.clone());
    let target = c.target.clone().unwrap_or_default();
    std::thread::spawn(move || {
        let mut j = lock(&journal);
        let result = match action {
            Action::ReleaseSpace => mover::release_space(&mut j, op.id, permanent).map(|()| {
                if permanent {
                    format!(
                        "✅ Respaldo borrado para siempre: espacio liberado en {}.",
                        drive_of(&op.source)
                    )
                } else {
                    format!(
                        "✅ Respaldo enviado a la Papelera. Vacíala para liberar el espacio en {}.",
                        drive_of(&op.source)
                    )
                }
            }),
            Action::Undo => mover::undo(&mut j, op.id, &counter, &mover::no_fault).map(|()| {
                format!(
                    "✅ Deshecho: {} vuelve a ser una carpeta normal con tus datos.",
                    op.source.display()
                )
            }),
            Action::DiscardLeftovers => mover::discard_leftovers(&mut j, op.id, permanent).map(|()| {
                if permanent {
                    "✅ Sobrantes borrados para siempre.".to_owned()
                } else {
                    "✅ Sobrantes enviados a la Papelera.".to_owned()
                }
            }),
            Action::Repair => health::repair(&mut j, op.id, &target).map(|()| {
                format!(
                    "✅ Enlace reparado: {} ahora apunta a {}.",
                    op.source.display(),
                    target.display()
                )
            }),
        };
        let _ = tx.send(result.map_err(|e| e.to_string()));
        ctx.request_repaint();
    });
    Job {
        action: c.action,
        rx,
        copied,
        total: c.op.bytes,
        permanent,
    }
}

fn poll_job(st: &mut ManagerState) {
    let Some(job) = &st.job else { return };
    let result = match job.rx.try_recv() {
        Ok(r) => r,
        Err(mpsc::TryRecvError::Empty) => return,
        Err(mpsc::TryRecvError::Disconnected) => {
            Err("la operación se detuvo inesperadamente".to_owned())
        }
    };
    st.job = None;
    st.checked = false; // volver a revisar los enlaces
    st.message = Some(match result {
        Ok(msg) => (GREEN, msg),
        Err(e) => (RED, format!("❌ {e}. No se borró nada.")),
    });
}

fn show_progress(ui: &mut egui::Ui, job: &Job) {
    let copied = job.copied.load(Ordering::Relaxed);
    if job.action == Action::Undo && job.total > 0 && copied < job.total {
        ui.add(
            egui::ProgressBar::new(copied as f32 / job.total as f32)
                .show_percentage()
                .text(format!(
                    "Copiando de vuelta… {} de {}",
                    human_bytes(copied),
                    human_bytes(job.total)
                )),
        );
    } else {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(match job.action {
                Action::Undo => "Terminando de deshacer…",
                Action::Repair => "Reparando el enlace…",
                _ if job.permanent => "Borrando…",
                _ => "Enviando a la Papelera…",
            });
        });
    }
    ui.colored_label(YELLOW, "No cierres PathShift hasta que termine.");
    ui.ctx().request_repaint_after(Duration::from_millis(100));
}
