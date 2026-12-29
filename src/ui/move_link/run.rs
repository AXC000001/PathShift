//! El movimiento en marcha: el hilo que copia, por dónde va y cómo acabó cada carpeta.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::Duration;

use eframe::egui;
use egui_phosphor::regular as icon;

use crate::tr;
use crate::app::SharedJournal;
use crate::core::human_bytes;
use crate::core::awake::Awake;
use crate::core::batch::{self, Event, Finished, Trip, Watch};
use crate::core::i18n::t;
use crate::core::journal::{Operation, Stage};
use crate::core::mover::MoveError;
use crate::core::preflight::{Step, StepKind};
use crate::ui::{guide, motion, theme, yellow};
use crate::ui::folder_list::Mark;
use crate::ui::move_visual::name_of;
use crate::ui::rate::Rate;
use super::check::Inputs;
use super::plan::step_list;

/// Una carpeta en marcha. `bytes`: lo que se va a copiar.
pub(super) struct Cargo {
    pub(super) trip: Trip,
    pub(super) bytes: u64,
    pub(super) same_volume: bool,
    /// Lo que se dijo que se haría. Vacío si se movió sin esperar a la revisión.
    pub(super) steps: Vec<Step>,
}

/// Paso que no es del motor de mover: quitar el respaldo.
const STEP_CLEANING: u8 = 5;

/// Todavía no empezó ningún `StepKind`: el motor está comprobando.
pub(super) const NOT_STARTED: u8 = u8::MAX;

/// Movimiento en curso, de una o de varias.
pub(super) struct RunJob {
    pub(super) inputs: Inputs,
    pub(super) rx: mpsc::Receiver<Event>,
    pub(super) watch: Arc<Watch>,
    /// Paso actual (`step_of`).
    pub(super) step: Arc<AtomicU8>,
    /// El `StepKind` en marcha, o el que falló.
    pub(super) kind: Arc<AtomicU8>,
    pub(super) cargo: Vec<Cargo>,
    /// La que se está moviendo.
    pub(super) at: usize,
    pub(super) ends: Vec<Option<Finished>>,
    pub(super) rate: RefCell<Rate>,
    /// Apagar la PC cuando acaben todas.
    pub(super) off: Cell<bool>,
    /// Se está preguntando si se cancela. La copia sigue mientras tanto.
    pub(super) asking: bool,
}

/// Pasos que se enseñan en la flecha, por número de `step_of`.
pub(super) fn step_name(step: u8) -> &'static str {
    match step {
        1 => t("Copiando", "Copying"),
        2 => t("Comprobando", "Checking"),
        3 => t("Moviendo", "Moving"),
        4 => t("Enlazando", "Linking"),
        STEP_CLEANING => t("Limpiando", "Cleaning"),
        _ => t("Revisando", "Reviewing"),
    }
}

fn step_of(stage: Option<Stage>) -> u8 {
    match stage {
        Some(Stage::Copying) => 1,
        Some(Stage::Verifying | Stage::RenamingCopy) => 2,
        Some(Stage::Moving) => 3,
        Some(Stage::SettingAside | Stage::Linking | Stage::VerifyingLink | Stage::Done) => 4,
        Some(_) => 0,
        None => STEP_CLEANING,
    }
}

impl RunJob {
    pub(super) fn start(ctx: &egui::Context, journal: SharedJournal, cargo: Vec<Cargo>, inputs: &Inputs, pending: Option<PathBuf>) -> Self {
        let (tx, rx) = mpsc::channel();
        let (watch, step, doing) = (Arc::new(Watch::default()), Arc::new(AtomicU8::new(0)), Arc::new(AtomicU8::new(NOT_STARTED)));
        let trips: Vec<Trip> = cargo.iter().map(|c| c.trip.clone()).collect();
        let sizes: Vec<u64> = cargo.iter().map(|c| c.bytes).collect();
        let (seen, now, ctx, kind, opts) = (watch.clone(), step.clone(), ctx.clone(), inputs.kind, inputs.opts);
        let now_kind = doing.clone();
        std::thread::spawn(move || {
            let _awake = Awake::new();
            // El motor avisa antes de cada paso; aquí solo se apunta para enseñarlo.
            let watch_step = |stage: Option<Stage>| {
                now.store(step_of(stage), Ordering::Relaxed);
                if let Some(kind) = stage.map_or(Some(StepKind::Original), StepKind::of) {
                    now_kind.store(kind as u8, Ordering::Relaxed);
                }
            };
            let event = |e| {
                if matches!(e, Event::Start(_)) {
                    now.store(0, Ordering::Relaxed);
                    now_kind.store(NOT_STARTED, Ordering::Relaxed);
                }
                let _ = tx.send(e);
                ctx.request_repaint();
            };
            batch::run(&trips, &sizes, kind, opts, &journal, &seen, pending.as_deref(), &watch_step, &event);
            drop(tx);
            ctx.request_repaint();
        });
        let ends = cargo.iter().map(|_| None).collect();
        Self { inputs: inputs.clone(), rx, watch, step, kind: doing, cargo, at: 0, ends, rate: RefCell::default(), off: Cell::default(), asking: false }
    }

    /// Se puede cancelar: solo mientras se copia o se comprueba la copia.
    pub(super) fn can_cancel(&self) -> bool {
        matches!(self.step(), 1 | 2) && self.watch.cancel.open()
    }

    pub(super) fn cancelling(&self) -> bool {
        self.watch.cancel.asked()
    }

    /// La copia ya está bien: falta un momento.
    pub(super) fn nearly(&self) -> bool {
        !self.cargo[self.at].same_volume && (self.step() == 4 || self.step() == 2 && !self.can_cancel() && !self.cancelling())
    }

    pub(super) fn total(&self) -> u64 {
        self.cargo.iter().map(|c| c.bytes).sum()
    }

    /// Los pasos de la que se está moviendo y cuál va.
    pub(super) fn steps(&self) -> (&[Step], usize) {
        let steps = &self.cargo[self.at].steps;
        let kind = StepKind::ALL.get(usize::from(self.kind.load(Ordering::Relaxed))).copied().unwrap_or(StepKind::Folder);
        // Los que este movimiento no lleva se saltan.
        (steps, steps.iter().position(|s| s.kind >= kind).unwrap_or(steps.len()))
    }

    pub(super) fn step(&self) -> u8 {
        self.step.load(Ordering::Relaxed)
    }

    /// Cuánto lleva la copia de todas (0.0 a 1.0), si se sabe.
    pub(super) fn part(&self) -> Option<f32> {
        let total = self.total();
        let copying = self.step() == 1 || self.cargo.len() > 1;
        (copying && total > 0).then(|| (self.watch.copied.load(Ordering::Relaxed) as f32 / total as f32).min(1.0))
    }

    /// Cuánto lleva la carpeta en curso.
    pub(super) fn part_now(&self) -> Option<f32> {
        let bytes = self.cargo[self.at].bytes;
        let before: u64 = self.cargo[..self.at].iter().map(|c| c.bytes).sum();
        let copied = self.watch.copied.load(Ordering::Relaxed).saturating_sub(before);
        (self.step() == 1 && bytes > 0).then(|| (copied as f32 / bytes as f32).min(1.0))
    }

    pub(super) fn mark(&self, n: usize) -> Mark {
        match &self.ends[n] {
            Some(end) => end_mark(end),
            None if n == self.at => Mark::Going(step_name(self.step()), self.part_now()),
            None => Mark::Waiting,
        }
    }

    pub(super) fn stopping(&self) -> bool {
        self.watch.stop.load(Ordering::Relaxed)
    }
}

pub(super) fn end_mark(end: &Finished) -> Mark {
    match end {
        Ok(_) => Mark::Done(t("Movida", "Moved")),
        Err(MoveError::Cancelled) => Mark::Failed(t("Cancelada: sigue en su sitio", "Cancelled: still in its place").to_owned()),
        Err(e) => Mark::Failed(e.to_string()),
    }
}

/// Cómo acabó una lista: cada carpeta y, si le llegó el turno, qué pasó.
pub(super) struct Ended {
    pub(super) ends: Vec<(PathBuf, Option<Finished>)>,
    pub(super) permanent: bool,
}

impl Ended {
    pub(super) fn cancelled(&self) -> bool {
        self.ends.iter().any(|(_, end)| matches!(end, Some(Err(MoveError::Cancelled))))
    }

    pub(super) fn failures(&self) -> Vec<String> {
        self.ends.iter().filter_map(|(_, end)| end.as_ref()?.as_ref().err()).filter(|e| !matches!(e, MoveError::Cancelled)).map(ToString::to_string).collect()
    }

    pub(super) fn moved(&self, source: &Path) -> bool {
        self.ends.iter().any(|(s, end)| s == source && matches!(end, Some(Ok(_))))
    }

    pub(super) fn done(&self) -> impl Iterator<Item = &(Operation, Option<String>)> {
        self.ends.iter().filter_map(|(_, end)| end.as_ref()?.as_ref().ok())
    }
}

/// «2 de 5».
pub(super) fn progress_title(job: &RunJob) -> String {
    tr!("{} de {}", "{} of {}", job.at + 1, job.cargo.len())
}

pub(super) fn show_progress(ui: &mut egui::Ui, job: &RunJob) {
    motion::swap(ui, "cancelling", job.cancelling(), |ui| progress(ui, job));
}

pub(super) fn progress(ui: &mut egui::Ui, job: &RunJob) {
    let step = job.step();
    let now = &job.cargo[job.at];
    if job.cancelling() {
        ui.horizontal(|ui| {
            ui.add(egui::Spinner::new().size(theme::ICON));
            theme::status(ui, theme::colors().text, t("Borrando la copia a medias", "Deleting the unfinished copy"));
        });
        theme::help(ui, t("Tu carpeta original no se toca.", "Your original folder is not touched."));
        ui.ctx().request_repaint_after(Duration::from_millis(100));
        return;
    }
    theme::unfold_still(ui, "cancel?", job.asking && job.can_cancel(), |ui| {
        let rest = if job.at + 1 < job.cargo.len() {
            t("Se borra la copia a medias. Tu carpeta original no se toca, y las que faltan se quedan en su sitio.", "The unfinished copy is deleted. Your original folder is not touched, and the ones left stay in their place.")
        } else {
            t("Se borra la copia a medias. Tu carpeta original no se toca.", "The unfinished copy is deleted. Your original folder is not touched.")
        };
        theme::status(ui, theme::colors().text, rest);
    });
    if job.cargo.len() > 1 {
        guide::line(ui, (theme::colors().accent_hover, icon::FOLDER), &name_of(&now.trip.source).unwrap_or_default(), &progress_title(job));
    }
    show_part(ui, job);
    off_switch(ui, job);
    let (steps, doing) = job.steps();
    if !steps.is_empty() {
        ui.add_space(4.0);
        step_list(ui, ("moving", job.at), steps, Some((doing, false)));
        ui.ctx().request_repaint_after(Duration::from_millis(100));
        return;
    }
    let (mut names, at) = if now.same_volume {
        (vec![t("Mover la carpeta", "Move the folder")], usize::from(step >= 4))
    } else {
        (vec![t("Copiar", "Copy"), t("Verificar la copia", "Verify the copy")], match step { 0 | 1 => 0, 2 | 3 => 1, _ => 2 })
    };
    names.push(t("Poner el enlace", "Place the link"));
    if job.inputs.opts.no_backups && !now.same_volume {
        names.push(t("Quitar el original", "Remove the original"));
    }
    guide::tasks(ui, &names, if step == STEP_CLEANING { names.len() - 1 } else { at });
    ui.ctx().request_repaint_after(Duration::from_millis(100));
}

/// Cuánto lleva copiado y lo que falta.
fn show_part(ui: &mut egui::Ui, job: &RunJob) {
    let copied = job.watch.copied.load(Ordering::Relaxed);
    if let Some(part) = job.part() {
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            // La barra avanza seguida; la cifra es la de verdad.
            let bar = motion::flow(ui.ctx(), egui::Id::new("copy_bar"), part);
            theme::meter(ui, &[(bar, theme::colors().accent_hover)]);
            theme::help(ui, &tr!("{:.0} % · {} de {}", "{:.0} % · {} of {}", part * 100.0, human_bytes(copied), human_bytes(job.total())));
            let rate = job.rate.borrow_mut().text(copied, job.total());
            theme::help(ui, rate.trim_start_matches(" · "));
        });
    } else if job.step() == 1 && copied > 0 {
        theme::help(ui, &human_bytes(copied));
    }
    theme::status(ui, yellow(), t("No cierres PathShift hasta que termine.", "Do not close PathShift until it finishes."));
    let nearly = job.nearly();
    motion::swap(ui, "nearly", nearly, |ui| if nearly {
        theme::help(ui, t("Ya casi. Desde aquí se termina o se deshace solo.", "Almost there. From here it finishes or undoes itself."));
    });
}

/// Apagar la PC al terminar. Vale para esta copia: la próxima vez vuelve a estar quitado.
fn off_switch(ui: &mut egui::Ui, job: &RunJob) {
    // En el mismo disco es un instante.
    if job.cargo.iter().all(|c| c.same_volume) {
        return;
    }
    let name = t("Apagar la PC al terminar", "Turn off the PC when it finishes");
    ui.horizontal(|ui| {
        let on = job.off.get();
        let pressed = theme::switch(ui, on, theme::colors().teal, name).clicked();
        if ui.add(egui::Label::new(name).selectable(false).sense(egui::Sense::click())).clicked() || pressed {
            job.off.set(!on);
        }
    });
    let off = job.off.get();
    motion::swap(ui, "off", off, |ui| if off {
        theme::help(ui, t("Antes avisa un minuto. Si algo falla, se queda encendida.", "It warns you a minute before. If something fails, it stays on."));
    });
}
