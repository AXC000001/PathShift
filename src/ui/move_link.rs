//! Modo «Mover y enlazar»: simular (preflight), confirmar y ejecutar.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc};
use std::time::Duration;

use eframe::egui;

use super::create_link::{kind_selector, path_row, pick_folder};
use super::{GREEN, RED, YELLOW};
use crate::app::{lock, SharedJournal};
use crate::core::journal::Operation;
use crate::core::mover::{self, MoveError};
use crate::core::preflight::{self, with_suffix, Level, Plan, BACKUP_SUFFIX};
use crate::core::settings::Settings;
use crate::core::{count, human_bytes, LinkKind};

#[derive(Default)]
pub struct MoveState {
    source: String,
    dest: String,
    kind: LinkKind,
    simulation: Option<SimJob>,
    /// Última simulación y los datos con los que se hizo.
    result: Option<(Inputs, Plan)>,
    confirm: Option<Confirm>,
    run: Option<RunJob>,
    outcome: Vec<(egui::Color32, String)>,
    /// Última «Nueva ubicación» propuesta con la carpeta por defecto. Mientras
    /// el usuario no la cambie a mano, se actualiza al cambiar el origen.
    suggested: Option<String>,
}

impl MoveState {
    pub fn is_running(&self) -> bool {
        self.run.is_some()
    }

    pub fn set_kind(&mut self, kind: LinkKind) {
        if !self.is_running() {
            self.kind = kind;
        }
    }

    /// Rellena la nueva ubicación con la carpeta por defecto, sin pisar lo
    /// que haya escrito el usuario.
    fn suggest_dest(&mut self, cfg: &Settings) {
        let untouched = self.dest.trim().is_empty() || self.suggested.as_deref() == Some(self.dest.as_str());
        if !untouched {
            self.suggested = None;
            return;
        }
        let new = cfg
            .suggest_dest(Path::new(self.source.trim()))
            .map(|p| p.display().to_string());
        if new != self.suggested {
            self.dest = new.clone().unwrap_or_default();
            self.suggested = new;
        }
    }
}

#[derive(Clone, PartialEq)]
struct Inputs {
    source: String,
    dest: String,
    kind: LinkKind,
    /// Opciones del modo experto (si cambian, la simulación ya no vale).
    opts: preflight::Options,
}

/// Simulación corriendo en segundo plano (analizar carpetas grandes tarda).
struct SimJob {
    inputs: Inputs,
    rx: mpsc::Receiver<Plan>,
    progress: Arc<AtomicU64>,
}

/// Datos para la ventana de confirmación.
struct Confirm {
    inputs: Inputs,
    files: u64,
    bytes: u64,
    same_volume: bool,
    closed_app: bool,
}

/// Operación real en curso.
struct RunJob {
    rx: mpsc::Receiver<Result<Operation, MoveError>>,
    copied: Arc<AtomicU64>,
    total: u64,
    same_volume: bool,
}

pub fn show(ui: &mut egui::Ui, st: &mut MoveState, journal: Option<&SharedJournal>, cfg: &Settings) {
    ui.weak(
        "Mueve una carpeta a otro disco y deja un enlace en su lugar, \
         para que las aplicaciones no noten el cambio.",
    );
    if cfg.one_click() {
        ui.colored_label(
            YELLOW,
            "⚡ Un clic: «Mover y enlazar» comprueba todo y mueve de una vez. «Simular» sigue \
             disponible si quieres ver el plan antes.",
        );
    } else {
        ui.weak("Primero pulsa «Simular»: revisa todo sin tocar nada y te muestra el plan.");
    }
    ui.add_space(12.0);

    let editable = st.run.is_none();
    ui.add_enabled_ui(editable, |ui| {
        if path_row(
            ui,
            "Carpeta a mover:",
            "Carpeta con datos que quieres sacar de este disco.",
            &mut st.source,
            r"C:\Users\X\AppData\Roaming\Discord",
        ) {
            if let Some(p) = pick_folder("Carpeta a mover", &st.source) {
                st.source = p.display().to_string();
            }
        }
        ui.add_space(6.0);
        if path_row(
            ui,
            "Nueva ubicación:",
            "Dónde quedarán los datos. No debe existir: se creará.\n\
             «Examinar» elige la carpeta padre y añade el nombre de la carpeta a mover.",
            &mut st.dest,
            r"D:\AppData\Discord",
        ) {
            if let Some(parent) = pick_folder("¿En qué carpeta guardar los datos?", &st.dest) {
                let name = Path::new(st.source.trim())
                    .file_name()
                    .map(PathBuf::from)
                    .unwrap_or_default();
                st.dest = parent.join(name).display().to_string();
            }
        }
        ui.add_space(12.0);
        kind_selector(ui, &mut st.kind, |_| true);
    });

    if editable {
        st.suggest_dest(cfg);
    }
    poll_simulation(st);
    poll_run(st);

    let inputs = Inputs {
        source: st.source.trim().to_owned(),
        dest: st.dest.trim().to_owned(),
        kind: st.kind,
        opts: cfg.preflight(),
    };
    // Si cambió algo, la simulación anterior ya no vale.
    if st.result.as_ref().is_some_and(|(i, _)| *i != inputs) {
        st.result = None;
    }

    ui.add_space(16.0);
    ui.horizontal(|ui| {
        let idle = st.simulation.is_none() && st.run.is_none();
        let ready = !inputs.source.is_empty() && !inputs.dest.is_empty() && idle;
        let simulate = egui::Button::new("🔍 Simular").min_size(egui::vec2(140.0, 34.0));
        if ui
            .add_enabled(ready, simulate)
            .on_hover_text("Revisa todo sin tocar nada y muestra qué se haría.")
            .clicked()
        {
            st.result = None;
            st.outcome.clear();
            st.simulation = Some(start_simulation(ui.ctx(), inputs.clone()));
        }

        let runnable = st
            .result
            .as_ref()
            .and_then(|(i, plan)| plan.spec.as_ref().map(|spec| (i, plan, spec)));
        // En «un clic» no hace falta simular antes: el motor comprueba todo igual
        // y, si algo bloquea, no toca nada y lo explica.
        let one_click = cfg.one_click() && ready;
        let can_run = idle && journal.is_some() && (runnable.is_some() || one_click);
        let run = egui::Button::new("📦 Mover y enlazar").min_size(egui::vec2(180.0, 34.0));
        let resp = ui
            .add_enabled(can_run, run)
            .on_disabled_hover_text(if journal.is_none() {
                "Desactivado: no se pudo abrir el registro de operaciones."
            } else {
                "Primero pulsa «Simular» y resuelve lo que salga en rojo."
            });
        if resp.clicked() {
            st.confirm = Some(match runnable {
                Some((i, plan, spec)) => {
                    let scan = plan.scan.as_ref();
                    Confirm {
                        inputs: i.clone(),
                        files: scan.map_or(0, |s| s.files),
                        bytes: scan.map_or(0, |s| s.bytes),
                        same_volume: spec.same_volume,
                        closed_app: false,
                    }
                }
                // Sin simulación: no se sabe el tamaño (la barra mostrará solo actividad).
                None => Confirm {
                    inputs: inputs.clone(),
                    files: 0,
                    bytes: 0,
                    same_volume: false,
                    closed_app: false,
                },
            });
        }
    });

    if let Some(job) = &st.simulation {
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(format!(
                "Analizando… {}",
                count(job.progress.load(Ordering::Relaxed), "archivo", "archivos")
            ));
        });
        ui.ctx().request_repaint_after(Duration::from_millis(100));
    }

    if let Some(job) = &st.run {
        ui.add_space(12.0);
        show_progress(ui, job);
    }

    for (color, msg) in &st.outcome {
        ui.add_space(8.0);
        ui.colored_label(*color, msg);
    }

    let mut use_free = None;
    if let Some((_, plan)) = &st.result {
        ui.add_space(12.0);
        use_free = show_plan(ui, plan, st.run.is_none());
    }
    // «Usar «X (2)»»: cambia la nueva ubicación y vuelve a simular con ella.
    if let Some(free) = use_free {
        st.dest = free.display().to_string();
        st.outcome.clear();
        let inputs = Inputs { dest: st.dest.clone(), ..inputs };
        st.result = None;
        st.simulation = Some(start_simulation(ui.ctx(), inputs));
    }

    if let Some(journal) = journal {
        confirm_window(ui.ctx(), st, journal, cfg.expert);
    }
}

fn start_simulation(ctx: &egui::Context, inputs: Inputs) -> SimJob {
    let (tx, rx) = mpsc::channel();
    let progress = Arc::new(AtomicU64::new(0));
    let (counter, ctx, i) = (progress.clone(), ctx.clone(), inputs.clone());
    std::thread::spawn(move || {
        let plan =
            preflight::build_plan(Path::new(&i.source), Path::new(&i.dest), i.kind, i.opts, &counter);
        let _ = tx.send(plan);
        ctx.request_repaint();
    });
    SimJob {
        inputs,
        rx,
        progress,
    }
}

fn poll_simulation(st: &mut MoveState) {
    let Some(job) = &st.simulation else { return };
    match job.rx.try_recv() {
        Ok(plan) => {
            if let Some(job) = st.simulation.take() {
                st.result = Some((job.inputs, plan));
            }
        }
        Err(mpsc::TryRecvError::Empty) => {}
        Err(mpsc::TryRecvError::Disconnected) => st.simulation = None,
    }
}

/// Ventana «¿Seguro?» antes de mover de verdad (en modo experto se salta).
fn confirm_window(ctx: &egui::Context, st: &mut MoveState, journal: &SharedJournal, expert: bool) {
    let Some(confirm) = &mut st.confirm else {
        return;
    };
    let mut start = expert;
    let mut cancel = false;

    if !expert {
        egui::Window::new("¿Mover y enlazar?")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.set_width(560.0); // ancho fijo: con un máximo, la ventana "tiembla"
                egui::Grid::new("confirm_grid")
                    .num_columns(2)
                    .show(ui, |ui| {
                        ui.label("Carpeta a mover:");
                        ui.strong(&confirm.inputs.source);
                        ui.end_row();
                        ui.label("Nueva ubicación:");
                        ui.strong(&confirm.inputs.dest);
                        ui.end_row();
                        ui.label("Tipo de enlace:");
                        ui.strong(confirm.inputs.kind.name());
                        ui.end_row();
                    });
                ui.add_space(8.0);
                if confirm.same_volume {
                    ui.label("Mismo disco: se moverá al instante. No se libera espacio.");
                } else {
                    let bak = with_suffix(Path::new(&confirm.inputs.source), BACKUP_SUFFIX);
                    ui.label(format!(
                        "Se copiarán {} ({}). Después, el original se apartará en {} y \
                     seguirá ocupando espacio hasta que decidas liberarlo.",
                        count(confirm.files, "archivo", "archivos"),
                        human_bytes(confirm.bytes),
                        bak.display()
                    ));
                }
                ui.label("Si algo falla en medio, se revertirá todo automáticamente.");
                ui.add_space(8.0);
                ui.checkbox(
                    &mut confirm.closed_app,
                    "Cerré la aplicación que usa esta carpeta",
                );
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button("Cancelar").clicked() {
                        cancel = true;
                    }
                    let go = egui::Button::new("📦 Mover y enlazar");
                    if ui
                        .add_enabled(confirm.closed_app, go)
                        .on_disabled_hover_text("Marca la casilla primero.")
                        .clicked()
                    {
                        start = true;
                    }
                });
            });
    }

    if cancel {
        st.confirm = None;
    } else if start {
        if let Some(c) = st.confirm.take() {
            st.result = None;
            st.outcome.clear();
            st.run = Some(start_run(ctx, journal.clone(), &c));
        }
    }
}

fn start_run(ctx: &egui::Context, journal: SharedJournal, c: &Confirm) -> RunJob {
    let (tx, rx) = mpsc::channel();
    let copied = Arc::new(AtomicU64::new(0));
    let (counter, ctx, i) = (copied.clone(), ctx.clone(), c.inputs.clone());
    std::thread::spawn(move || {
        let result = mover::execute(
            Path::new(&i.source),
            Path::new(&i.dest),
            i.kind,
            i.opts,
            &mut lock(&journal),
            &counter,
            &mover::no_fault,
        );
        let _ = tx.send(result);
        ctx.request_repaint();
    });
    RunJob {
        rx,
        copied,
        total: c.bytes,
        same_volume: c.same_volume,
    }
}

fn poll_run(st: &mut MoveState) {
    let Some(job) = &st.run else { return };
    let result = match job.rx.try_recv() {
        Ok(r) => r,
        Err(mpsc::TryRecvError::Empty) => return,
        Err(mpsc::TryRecvError::Disconnected) => Err(MoveError::Journal(std::io::Error::other(
            "el proceso de copia se detuvo inesperadamente",
        ))),
    };
    st.run = None;
    st.outcome = match result {
        Ok(op) => {
            let mut lines = vec![(
                GREEN,
                format!(
                    "✅ Hecho: {} ahora es un enlace a {}. Las aplicaciones seguirán funcionando igual.",
                    op.source.display(),
                    op.dest.display()
                ),
            )];
            if !op.same_volume {
                let bak = with_suffix(&op.source, BACKUP_SUFFIX);
                lines.push((
                    YELLOW,
                    format!(
                        "El original sigue en {} ocupando espacio, por si quieres deshacer. \
                         Cuando compruebes que todo va bien, usa «Liberar espacio» en Gestionar.",
                        bak.display()
                    ),
                ));
            }
            lines
        }
        Err(e) => vec![(RED, format!("❌ {e}"))],
    };
}

fn show_progress(ui: &mut egui::Ui, job: &RunJob) {
    let copied = job.copied.load(Ordering::Relaxed);
    if job.same_volume || job.total == 0 {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label("Moviendo…");
        });
    } else if copied < job.total {
        let fraction = copied as f32 / job.total as f32;
        ui.add(
            egui::ProgressBar::new(fraction)
                .show_percentage()
                .text(format!(
                    "Copiando… {} de {}",
                    human_bytes(copied),
                    human_bytes(job.total)
                )),
        );
    } else {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label("Verificando y creando el enlace…");
        });
    }
    ui.colored_label(YELLOW, "No cierres PathShift hasta que termine.");
    ui.ctx().request_repaint_after(Duration::from_millis(100));
}

/// Muestra el plan. Devuelve el nombre libre propuesto si el usuario pulsa «Usar».
fn show_plan(ui: &mut egui::Ui, plan: &Plan, editable: bool) -> Option<PathBuf> {
    let mut chosen = None;
    egui::ScrollArea::vertical()
        .auto_shrink([false, true])
        .show(ui, |ui| {
            if let Some(s) = &plan.scan {
                ui.label(format!(
                    "📁 {} · {} · {}",
                    count(s.files, "archivo", "archivos"),
                    count(s.dirs, "carpeta", "carpetas"),
                    human_bytes(s.bytes)
                ));
                ui.add_space(6.0);
            }
            ui.strong("Comprobaciones");
            for c in &plan.checks {
                let (color, icon) = match c.level {
                    Level::Ok => (GREEN, "✔"),
                    Level::Warn => (YELLOW, "⚠"),
                    Level::Block => (RED, "✖"),
                };
                ui.colored_label(color, format!("{icon} {}", c.msg));
            }
            if let Some(free) = &plan.free_dest {
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label("💡 Puedes usar otro nombre libre:");
                    let label = format!("Usar «{}»", free.display());
                    let resp = ui
                        .add_enabled(editable, egui::Button::new(label))
                        .on_hover_text(
                            "Cambia la nueva ubicación a este nombre (la carpeta se creará) \
                             y vuelve a simular. No toca la carpeta que ya existe.",
                        );
                    if resp.clicked() {
                        chosen = Some(free.clone());
                    }
                });
            }
            ui.add_space(10.0);
            if plan.can_execute() {
                ui.colored_label(
                    GREEN,
                    "✅ Todo listo. Esto es lo que se hará al pulsar «Mover y enlazar»:",
                );
                for (i, step) in plan.steps.iter().enumerate() {
                    ui.label(format!("   {}. {step}", i + 1));
                }
            } else {
                ui.colored_label(
                    RED,
                    "❌ No se puede ejecutar: resuelve lo marcado en rojo y vuelve a simular.",
                );
            }
        });
    chosen
}
