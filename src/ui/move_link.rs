//! Modo «Mover y enlazar»: simular (preflight), confirmar y ejecutar.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicU8, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

use eframe::egui;
use egui_phosphor::regular as icon;

use super::create_link::{above_buttons, kind_selector, path_row_drop, pick_folder, symlink_hint};
use super::move_visual::{self, Change, DestPreview, Trip};
use super::shortcuts::Side;
use super::taskbar::Progress;
use super::{theme, green, red, yellow};
use crate::app::{lock, SharedJournal};
use crate::core::journal::{Operation, Stage};
use crate::core::mover::{self, MoveError};
use crate::core::preflight::{self, with_suffix, Level, Plan, SpaceForecast, BACKUP_SUFFIX};
use crate::core::settings::{MoveView, Settings};
use crate::core::volume::Disk;
use crate::core::i18n::t;
use crate::core::{count, detector, human_bytes, LinkKind};
use crate::tr;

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
    /// Carpeta elegida con un atajo de «Hacia»: sustituye a la de por defecto.
    chosen_root: Option<PathBuf>,
    /// Carpeta que se acaba de mover (mientras siga en el campo).
    moved: Option<String>,
    /// Destino que se enseña en la vista «Visual».
    preview: DestPreview,
}

impl MoveState {
    /// Recoge el resultado aunque se esté viendo otra página.
    pub fn poll(&mut self) {
        poll_run(self);
    }

    pub fn progress(&self) -> Option<Progress> {
        self.run.as_ref().map(|job| Progress::of(job.copied.load(Ordering::Relaxed), job.total))
    }

    pub fn is_running(&self) -> bool {
        self.run.is_some()
    }

    /// Al cambiar de idioma: quita mensajes y el plan ya escritos en el anterior.
    pub fn forget_texts(&mut self) {
        self.outcome.clear();
        if self.simulation.is_none() && self.run.is_none() && self.confirm.is_none() {
            self.result = None;
        }
    }

    /// Carpeta soltada sobre la ventana: pasa a ser la «Carpeta a mover».
    pub fn drop_source(&mut self, path: &Path) {
        if self.is_running() {
            return;
        }
        self.outcome.clear();
        if path.is_dir() {
            self.source = path.display().to_string();
        } else {
            self.outcome.push((
                yellow(),
                tr!(
                    "{} no es una carpeta. Suelta una carpeta para moverla.",
                    "{} is not a folder. Drop a folder to move it.",
                    path.display()
                ),
            ));
        }
    }

    /// `near`: dónde se abre «Examinar».
    fn pick_source(&mut self, near: &str) {
        if let Some(p) = pick_folder(t("Carpeta a mover", "Folder to move"), near) {
            self.source = p.display().to_string();
        }
    }

    /// Elige la carpeta padre y le añade el nombre de la carpeta a mover.
    fn pick_dest(&mut self) {
        let title = t("¿En qué carpeta guardar los datos?", "Which folder should hold the data?");
        if let Some(parent) = pick_folder(title, &self.dest) {
            let name = Path::new(preflight::clean_path(&self.source))
                .file_name()
                .map(PathBuf::from)
                .unwrap_or_default();
            self.dest = parent.join(name).display().to_string();
        }
    }

    /// Guardar dentro de `root`, con el nombre de lo que se mueva.
    fn save_in(&mut self, root: PathBuf) {
        let source = Path::new(preflight::clean_path(&self.source));
        self.dest = join_name(&root, source).display().to_string();
        self.suggested = Some(self.dest.clone());
        self.chosen_root = Some(root);
    }

    /// Atajo: en «Desde» se elige una carpeta de dentro; en «Hacia», se guarda ahí.
    pub fn use_shortcut(&mut self, side: Side, path: &Path) {
        if self.just_moved() {
            self.start_over();
        }
        match side {
            Side::From => self.pick_source(&path.display().to_string()),
            Side::To => self.save_in(path.to_path_buf()),
        }
    }

    pub fn forecast(&self) -> Option<&SpaceForecast> {
        self.result.as_ref().and_then(|(_, plan)| plan.space.as_ref())
    }

    /// ¿La carpeta del campo es la que se acaba de mover y sigue siendo un enlace?
    fn just_moved(&self) -> bool {
        let source = preflight::clean_path(&self.source);
        self.run.is_none() && self.moved.as_deref() == Some(source) && std::fs::read_link(source).is_ok()
    }

    /// «Mover otra carpeta»: deja la página como al abrir, en el mismo disco.
    fn start_over(&mut self) {
        self.source.clear();
        self.dest.clear();
        self.suggested = None;
        self.moved = None;
        self.outcome.clear();
        self.result = None;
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
            self.chosen_root = None;
            return;
        }
        let source = Path::new(preflight::clean_path(&self.source));
        let new = match &self.chosen_root {
            Some(root) => Some(join_name(root, source)),
            None => cfg.suggest_dest(source),
        };
        let new = new.map(|p| p.display().to_string());
        if new != self.suggested {
            self.dest = new.clone().unwrap_or_default();
            self.suggested = new;
        }
    }
}

/// `carpeta\nombre de source` (o solo la carpeta si aún no se eligió qué mover).
fn join_name(root: &Path, source: &Path) -> PathBuf {
    source.file_name().map_or_else(|| root.to_path_buf(), |name| root.join(name))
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

/// Cómo terminó: la operación y, si no se pudo quitar el respaldo, por qué.
type Finished = (Operation, Option<String>);

/// Paso que no es del motor de mover: quitar el respaldo.
const STEP_CLEANING: u8 = 5;

/// Operación real en curso.
struct RunJob {
    rx: mpsc::Receiver<Result<Finished, MoveError>>,
    copied: Arc<AtomicU64>,
    /// Paso actual (`step_of`).
    step: Arc<AtomicU8>,
    total: u64,
    same_volume: bool,
    /// Los respaldos se borran sin pasar por la Papelera.
    permanent: bool,
    started: Instant,
}

/// Pasos que se enseñan en la flecha, por número de `step_of`.
fn step_name(step: u8) -> &'static str {
    match step {
        1 => t("Copiando", "Copying"),
        2 => t("Comprobando", "Checking"),
        3 => t("Moviendo", "Moving"),
        4 => t("Enlazando", "Linking"),
        STEP_CLEANING => t("Limpiando", "Cleaning"),
        _ => t("Revisando", "Reviewing"),
    }
}

fn step_of(stage: Stage) -> u8 {
    match stage {
        Stage::Copying => 1,
        Stage::Verifying | Stage::RenamingCopy => 2,
        Stage::Moving => 3,
        Stage::SettingAside | Stage::Linking | Stage::VerifyingLink | Stage::Done => 4,
        _ => 0,
    }
}

impl RunJob {
    fn trip(&self) -> Trip {
        let step = self.step.load(Ordering::Relaxed);
        let copied = self.copied.load(Ordering::Relaxed);
        let part = (step == 1 && self.total > 0).then(|| (copied as f32 / self.total as f32).min(1.0));
        Trip::Going(step_name(step), part)
    }
}

pub fn show(
    ui: &mut egui::Ui,
    st: &mut MoveState,
    journal: Option<&SharedJournal>,
    cfg: &Settings,
    disks: &[Disk],
    view: MoveView,
) {
    let (inputs, action) = above_buttons(ui, |ui| page(ui, st, cfg, disks, view));
    ui.horizontal(|ui| {
        // A la derecha, los dos botones; a la izquierda, cómo va la revisión.
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if st.just_moved() {
                if ui.button(t("Mover otra carpeta", "Move another folder")).clicked() {
                    st.start_over();
                }
                return;
            }
            actions(ui, st, &inputs, journal, cfg);
            if let Some((_, plan)) = &st.result {
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| fine_checks(ui, plan));
            }
        });
    });

    // «Usar «X (2)»» cambia la nueva ubicación; las dos cosas vuelven a simular.
    if let Some(action) = action {
        if let PlanAction::UseName(free) = action {
            st.dest = free.display().to_string();
        }
        st.outcome.clear();
        let inputs = Inputs { dest: preflight::clean_path(&st.dest).to_owned(), ..inputs };
        st.result = None;
        st.simulation = Some(start_simulation(ui.ctx(), inputs));
    }

    if let Some(journal) = journal {
        confirm_window(ui.ctx(), st, journal, cfg.expert);
    }
}

/// Todo menos los botones: qué mover, adónde, tipo de enlace y estado.
fn page(
    ui: &mut egui::Ui,
    st: &mut MoveState,
    cfg: &Settings,
    disks: &[Disk],
    view: MoveView,
) -> (Inputs, Option<PlanAction>) {
    // Windows no deja arrastrar desde el Explorador (normal) a una ventana
    // abierta como administrador. No cambia mientras la app está abierta.
    static ELEVATED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if *ELEVATED.get_or_init(detector::is_admin) {
        theme::help(
            ui,
            t(
                "Abierto como administrador: Windows no deja arrastrar carpetas aquí; usa «Examinar».",
                "Running as administrator: Windows does not allow dragging folders here; use «Browse».",
            ),
        );
        ui.add_space(8.0);
    }

    let editable = st.run.is_none();
    match view {
        MoveView::Simple => {
            ui.add_enabled_ui(editable, |ui| {
                theme::card(ui, None, |ui| theme::form(ui, |ui| fields(ui, st, disks)));
                ui.add_space(theme::GAP);
                theme::card(ui, None, |ui| kind_selector(ui, &mut st.kind, |_| true));
            });
        }
        MoveView::Visual => {
            ui.add_enabled_ui(editable, |ui| {
                let scan = st.result.as_ref().and_then(|(_, plan)| plan.scan.as_ref());
                let trip = match &st.run {
                    Some(job) => job.trip(),
                    None if st.just_moved() => Trip::Done,
                    None => Trip::Idle,
                };
                let clicked = move_visual::show(ui, &mut st.source, &mut st.dest, &mut st.preview, scan, disks, trip);
                if clicked.browse_source {
                    st.pick_source(&st.source.clone());
                }
                if let Some(dir) = clicked.dropped_from {
                    st.use_shortcut(Side::From, &dir);
                }
                if let Some(dir) = clicked.dropped_to {
                    st.use_shortcut(Side::To, &dir);
                }
                if clicked.browse_dest {
                    st.pick_dest();
                }
                ui.add_space(theme::GAP);
                move_visual::kind_card(ui, &mut st.kind, |_| true);
                symlink_hint(ui, st.kind);
            });
        }
    }

    if editable {
        st.suggest_dest(cfg);
    }
    poll_simulation(st);
    poll_run(st);

    let inputs = Inputs {
        source: preflight::clean_path(&st.source).to_owned(),
        dest: preflight::clean_path(&st.dest).to_owned(),
        kind: st.kind,
        opts: cfg.preflight(),
    };
    // Si cambió algo, la simulación anterior ya no vale.
    if st.result.as_ref().is_some_and(|(i, _)| *i != inputs) {
        st.result = None;
    }

    ui.add_space(theme::GAP);
    let action = show_status(ui, st, cfg, view);
    (inputs, action)
}

/// Carpeta a mover y nueva ubicación.
fn fields(ui: &mut egui::Ui, st: &mut MoveState, disks: &[Disk]) {
    let bytes = st.result.as_ref().and_then(|(_, plan)| plan.scan.as_ref()).map(|s| s.bytes).filter(|_| !st.just_moved());
    let (browse, dropped) = path_row_drop(
        ui,
        Side::From,
        t("Carpeta", "Folder"),
        t("Carpeta con datos que quieres sacar de este disco.", "Folder with data you want to take off this drive."),
        &mut st.source,
        r"C:\Users\X\AppData\Roaming\Discord",
    );
    if browse {
        st.pick_source(&st.source.clone());
    }
    if let Some(dir) = dropped {
        st.use_shortcut(Side::From, &dir);
    }
    let same = move_visual::same_drive(&st.source, &st.dest);
    let change = bytes.filter(|_| !same);
    move_visual::space_row(ui, &st.source, disks, change.map(Change::Leaves), t("Elige la carpeta a mover", "Choose the folder to move"));
    let (browse, dropped) = path_row_drop(
        ui,
        Side::To,
        t("Guardar en", "Keep in"),
        t(
            "Dónde quedarán los datos.\n\
             Si pones una carpeta que ya existe, se añade el nombre de la carpeta a mover.",
            "Where the data will end up.\n\
             If you enter a folder that already exists, the name of the folder to move is added.",
        ),
        &mut st.dest,
        r"D:\AppData\Discord",
    );
    if browse {
        st.pick_dest();
    }
    if let Some(dir) = dropped {
        st.use_shortcut(Side::To, &dir);
    }
    if same {
        move_visual::space_note(ui, t("Mismo disco: es al instante y no libera espacio", "Same drive: it is instant and frees no space"));
    } else {
        move_visual::space_row(ui, &st.dest, disks, change.map(Change::Arrives), t("Elige dónde guardarla", "Choose where to keep it"));
    }
}

/// Botones «Mover y enlazar» (el principal) y «Simular», en un layout de derecha a izquierda.
fn actions(ui: &mut egui::Ui, st: &mut MoveState, inputs: &Inputs, journal: Option<&SharedJournal>, cfg: &Settings) {
    let idle = st.simulation.is_none() && st.run.is_none();
    let ready = !inputs.source.is_empty() && !inputs.dest.is_empty() && idle;
    let runnable = st
        .result
        .as_ref()
        .and_then(|(i, plan)| plan.spec.as_ref().map(|spec| (i, plan, spec)));
    // En «un clic» no hace falta simular antes: el motor comprueba todo igual
    // y, si algo bloquea, no toca nada y lo explica.
    let one_click = cfg.one_click() && ready;
    let can_run = idle && journal.is_some() && (runnable.is_some() || one_click);
    let resp = ui
        .add_enabled(can_run, theme::primary(t("Mover y enlazar", "Move and link")))
        .on_disabled_hover_text(if journal.is_none() {
            t("Desactivado: no se pudo abrir el registro de operaciones.", "Disabled: the operations log could not be opened.")
        } else {
            t("Primero pulsa «Simular» y resuelve lo que salga en rojo.", "First press «Simulate» and fix whatever shows up in red.")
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
                inputs: resolve_dest(&mut st.dest, inputs),
                files: 0,
                bytes: 0,
                same_volume: false,
                closed_app: false,
            },
        });
    }
    if ui
        .add_enabled(ready, egui::Button::new(t("Simular", "Simulate")))
        .on_hover_text(t("Revisa todo sin tocar nada y muestra qué se haría.", "Checks everything without touching anything and shows what would be done."))
        .clicked()
    {
        st.result = None;
        st.outcome.clear();
        st.simulation = Some(start_simulation(ui.ctx(), resolve_dest(&mut st.dest, inputs)));
    }
}

/// Si la nueva ubicación es una carpeta que ya existe, usa «carpeta\nombre» y lo
/// deja escrito en el campo, para que se vea dónde irá.
fn resolve_dest(field: &mut String, inputs: &Inputs) -> Inputs {
    let dest = preflight::dest_in_folder(Path::new(&inputs.source), Path::new(&inputs.dest));
    *field = dest.display().to_string();
    Inputs { dest: field.clone(), ..inputs.clone() }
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
        egui::Window::new(t("¿Mover y enlazar?", "Move and link?"))
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.set_width(560.0); // ancho fijo: con un máximo, la ventana "tiembla"
                egui::Grid::new("confirm_grid")
                    .num_columns(2)
                    .show(ui, |ui| {
                        ui.label(t("Carpeta a mover:", "Folder to move:"));
                        ui.strong(&confirm.inputs.source);
                        ui.end_row();
                        ui.label(t("Nueva ubicación:", "New location:"));
                        ui.strong(&confirm.inputs.dest);
                        ui.end_row();
                        ui.label(t("Tipo de enlace:", "Link type:"));
                        ui.strong(confirm.inputs.kind.name());
                        ui.end_row();
                    });
                ui.add_space(8.0);
                if confirm.same_volume {
                    ui.label(t("Mismo disco: se moverá al instante. No se libera espacio.", "Same drive: it will move instantly. No space is freed."));
                } else {
                    let bak = with_suffix(Path::new(&confirm.inputs.source), BACKUP_SUFFIX);
                    ui.label(tr!(
                        "Se copiarán {} ({}). Después, el original se apartará en {} y \
                     seguirá ocupando espacio hasta que decidas liberarlo.",
                        "{} ({}) will be copied. Then the original will be set aside at {} and \
                     will keep using space until you decide to free it.",
                        count(confirm.files, t("archivo", "file"), t("archivos", "files")),
                        human_bytes(confirm.bytes),
                        bak.display()
                    ));
                }
                ui.label(t("Si algo falla en medio, se revertirá todo automáticamente.", "If something fails midway, everything will be rolled back automatically."));
                ui.add_space(8.0);
                ui.checkbox(
                    &mut confirm.closed_app,
                    t("Cerré la aplicación que usa esta carpeta", "I closed the application that uses this folder"),
                );
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button(t("Cancelar", "Cancel")).clicked() {
                        cancel = true;
                    }
                    let go = theme::primary(t("Mover y enlazar", "Move and link"));
                    if ui
                        .add_enabled(confirm.closed_app, go)
                        .on_disabled_hover_text(t("Marca la casilla primero.", "Tick the box first."))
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
    let step = Arc::new(AtomicU8::new(0));
    let (counter, now, ctx, i) = (copied.clone(), step.clone(), ctx.clone(), c.inputs.clone());
    std::thread::spawn(move || {
        // El motor avisa antes de cada paso; aquí solo se apunta para enseñarlo.
        let watch = |stage| {
            now.store(step_of(stage), Ordering::Relaxed);
            Ok(())
        };
        let result = mover::execute(
            Path::new(&i.source),
            Path::new(&i.dest),
            i.kind,
            i.opts,
            &mut lock(&journal),
            &counter,
            &watch,
        );
        let result = result.map(|mut op| {
            if op.same_volume || !i.opts.no_backups {
                return (op, None);
            }
            // Lo mismo que «Liberar espacio»: antes vuelve a comprobar que el enlace funciona.
            now.store(STEP_CLEANING, Ordering::Relaxed);
            let released = mover::release_space(&mut lock(&journal), op.id, i.opts.permanent);
            op.space_released = released.is_ok();
            (op, released.err().map(|e| e.to_string()))
        });
        let _ = tx.send(result);
        ctx.request_repaint();
    });
    RunJob {
        rx,
        copied,
        step,
        total: c.bytes,
        same_volume: c.same_volume,
        permanent: c.inputs.opts.permanent,
        started: Instant::now(),
    }
}

fn poll_run(st: &mut MoveState) {
    let Some(job) = &st.run else { return };
    let result = match job.rx.try_recv() {
        Ok(r) => r,
        Err(mpsc::TryRecvError::Empty) => return,
        Err(mpsc::TryRecvError::Disconnected) => Err(MoveError::Journal(std::io::Error::other(
            t("el proceso de copia se detuvo inesperadamente", "the copy process stopped unexpectedly"),
        ))),
    };
    let permanent = job.permanent;
    st.run = None;
    st.outcome = match result {
        Ok((op, not_released)) => {
            st.moved = Some(preflight::clean_path(&st.source).to_owned());
            let mut lines = vec![(
                green(),
                tr!(
                    "\u{E184} Hecho: {} ahora es un enlace a {}. Las aplicaciones seguirán funcionando igual.", "\u{E184} Done: {} is now a link to {}. Applications will keep working the same.",
                    op.source.display(),
                    op.dest.display()
                ),
            )];
            let bak = with_suffix(&op.source, BACKUP_SUFFIX);
            if op.space_released {
                lines.push((yellow(), if permanent {
                    t(
                        "Sin respaldo: el original se borró. La única copia es la del destino.",
                        "No backup: the original was deleted. The only copy is at the destination.",
                    )
                } else {
                    t(
                        "Sin respaldo: el original está en la Papelera. El espacio se recupera al vaciarla.",
                        "No backup: the original is in the Recycle Bin. You get the space back once you empty it.",
                    )
                }.to_owned()));
            } else if let Some(e) = not_released {
                lines.push((yellow(), tr!(
                    "No se pudo quitar el original ({e}). Sigue en {}; usa «Liberar espacio» en Mis enlaces.",
                    "The original could not be removed ({e}). It is still at {}; use «Free space» in My links.",
                    bak.display()
                )));
            } else if !op.same_volume {
                lines.push((
                    yellow(),
                    tr!(
                        "El original sigue en {} ocupando espacio, por si quieres deshacer. \
                         Cuando compruebes que todo va bien, usa «Liberar espacio» en Mis enlaces.",
                        "The original is still at {} using space, in case you want to undo. \
                         Once you have checked that everything works, use «Free space» in My links.",
                        bak.display()
                    ),
                ));
            }
            lines
        }
        Err(e) => vec![(red(), format!("\u{E4F8} {e}"))],
    };
}

fn show_progress(ui: &mut egui::Ui, job: &RunJob) {
    let copied = job.copied.load(Ordering::Relaxed);
    if job.same_volume || job.total == 0 {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(t("Moviendo…", "Moving…"));
        });
    } else if copied < job.total {
        let fraction = copied as f32 / job.total as f32;
        ui.add(theme::progress(
            fraction,
            tr!(
                    "Copiando… {} de {}{}", "Copying… {} of {}{}",
                    human_bytes(copied),
                    human_bytes(job.total),
                    super::rate_text(copied, job.total, job.started.elapsed())
            ),
        ));
    } else {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(t("Verificando y creando el enlace…", "Verifying and creating the link…"));
        });
    }
    ui.colored_label(yellow(), t("No cierres PathShift hasta que termine.", "Do not close PathShift until it finishes."));
    ui.ctx().request_repaint_after(Duration::from_millis(100));
}

/// Lo que se puede pulsar en el resultado de la simulación.
enum PlanAction {
    /// Usar el nombre libre propuesto.
    UseName(PathBuf),
    /// Simular otra vez con los mismos datos.
    Again,
}

/// Recuadro de estado, siempre en el mismo sitio: qué toca hacer, cómo va o qué salió.
fn show_status(ui: &mut egui::Ui, st: &MoveState, cfg: &Settings, view: MoveView) -> Option<PlanAction> {
    if let Some(job) = &st.run {
        theme::card(ui, None, |ui| show_progress(ui, job));
        return None;
    }
    if !st.outcome.is_empty() {
        theme::card(ui, None, |ui| {
            for (color, msg) in &st.outcome {
                theme::status(ui, *color, msg);
            }
        });
    }
    if let Some(job) = &st.simulation {
        theme::card(ui, None, |ui| {
            ui.horizontal(|ui| {
                ui.set_min_height(theme::CONTROL_H);
                ui.spinner();
                ui.label(tr!(
                    "Analizando… {}", "Analyzing… {}",
                    count(job.progress.load(Ordering::Relaxed), t("archivo", "file"), t("archivos", "files"))
                ));
            });
        });
        ui.ctx().request_repaint_after(Duration::from_millis(100));
    } else if let Some((inputs, plan)) = &st.result {
        let mut detail = match view {
            MoveView::Visual => tr!(
                "Así quedará: en {} queda un enlace y los archivos pasan a {}.",
                "How it will end up: a link stays at {} and the files go to {}.",
                inputs.source,
                inputs.dest
            ),
            MoveView::Simple => t("Los programas seguirán usando la ruta de siempre.", "Your programs will keep using the usual path.").to_owned(),
        };
        if let Some(space) = &plan.space {
            detail.push(' ');
            detail.push_str(&freed_when(&space.source_drive, inputs.opts));
        }
        return show_plan(ui, plan, &detail, inputs.opts);
    } else if st.outcome.is_empty() {
        let (color, glyph, title, detail) = if cfg.one_click() {
            (
                yellow(),
                icon::LIGHTNING,
                t("Modo de un clic", "One-click mode"),
                t("«Mover y enlazar» comprueba todo y mueve de una vez.", "«Move and link» checks everything and moves in one go."),
            )
        } else {
            (
                theme::colors().teal,
                icon::INFO,
                t("Primero pulsa «Simular»", "First press «Simulate»"),
                t(
                    "Revisa todo sin tocar nada. Al mover queda un enlace y tus programas no notan el cambio.",
                    "It checks everything without touching anything. Moving leaves a link, so your programs do not notice.",
                ),
            )
        };
        theme::card(ui, None, |ui| {
            theme::row(ui, "idle", (color, glyph), |_| {}, |ui| {
                theme::status(ui, theme::colors().text, title);
                theme::help(ui, detail);
            });
        });
    }
    None
}

/// Cuándo se recupera el espacio del disco de origen: no es al terminar de mover.
fn freed_when(drive: &str, opts: preflight::Options) -> String {
    match (opts.no_backups, opts.permanent) {
        (true, true) => tr!("El espacio de {drive} se recupera al terminar.", "The space on {drive} comes back when it finishes."),
        (true, false) => tr!("El espacio de {drive} se recupera al vaciar la Papelera.", "The space on {drive} comes back once you empty the Recycle Bin."),
        (false, _) => tr!("El espacio de {drive} se recupera al quitar el respaldo («Liberar espacio»).", "The space on {drive} comes back once you remove the backup («Free space»)."),
    }
}

/// Resultado de la simulación: listo (verde, con `ready_detail`) o los problemas (borde rojo). El
/// resto, en «Ver detalles».
fn show_plan(ui: &mut egui::Ui, plan: &Plan, ready_detail: &str, opts: preflight::Options) -> Option<PlanAction> {
    let mut action = None;
    let of = |level: Level| plan.checks.iter().filter(move |c| c.level == level);
    let open_id = egui::Id::new("plan_details");
    let mut open = ui.data(|d| d.get_temp::<bool>(open_id)).unwrap_or(false);
    let details = if open { t("Ocultar detalles", "Hide details") } else { t("Ver detalles", "Show details") };
    let ready = plan.can_execute();

    theme::card_frame(if ready { theme::colors().border } else { red().gamma_multiply(0.6) }).show(ui, |ui| {
        ui.set_width(ui.available_width());
        if ready {
            theme::row(
                ui,
                "ready",
                (green(), icon::CHECK_CIRCLE),
                |ui| open ^= ui.add(theme::quiet(details)).clicked(),
                |ui| {
                    theme::status(ui, green(), t("Todo listo para mover", "Ready to move"));
                    theme::help(ui, ready_detail);
                },
            );
        } else {
            theme::row(
                ui,
                "blocked",
                (red(), icon::WARNING_CIRCLE),
                |ui| {
                    if ui.button(t("Volver a revisar", "Check again")).clicked() {
                        action = Some(PlanAction::Again);
                    }
                },
                |ui| {
                    for c in of(Level::Block) {
                        let (title, detail) = first_sentence(&c.msg);
                        theme::status(ui, red(), title);
                        if !detail.is_empty() {
                            theme::help(ui, detail);
                        }
                    }
                },
            );
            if let Some(free) = &plan.free_dest {
                if free_name(ui, free) {
                    action = Some(PlanAction::UseName(free.clone()));
                }
            }
        }
        for c in of(Level::Warn) {
            ui.add(egui::Label::new(egui::RichText::new(format!("{} {}", icon::WARNING, c.msg)).size(theme::SIZE_SMALL).color(yellow())).wrap());
        }
        if !ready {
            open ^= ui.add(theme::quiet(details)).clicked();
        }
        if open {
            ui.separator();
            plan_details(ui, plan, opts);
        }
    });
    ui.data_mut(|d| d.insert_temp(open_id, open));
    action
}

/// Separa la primera frase (título) del resto (explicación).
fn first_sentence(msg: &str) -> (&str, &str) {
    match msg.split_once(". ") {
        Some((first, rest)) => (first, rest.trim()),
        None => (msg.trim_end_matches('.'), ""),
    }
}

/// «Las otras 4 comprobaciones están bien», junto a los botones, si algo bloquea.
fn fine_checks(ui: &mut egui::Ui, plan: &Plan) {
    let fine = plan.checks.iter().filter(|c| c.level == Level::Ok).count();
    if plan.can_execute() || fine == 0 {
        return;
    }
    let text = if fine == 1 {
        t("La otra comprobación está bien", "The other check is fine").to_owned()
    } else {
        tr!("Las otras {fine} comprobaciones están bien", "The other {fine} checks are fine")
    };
    ui.add(egui::Label::new(egui::RichText::new(format!("{} {text}", icon::CHECK)).color(green())).truncate());
}

/// Propone otro nombre cuando el destino está ocupado. `true` si se pulsó «Usar».
fn free_name(ui: &mut egui::Ui, free: &Path) -> bool {
    ui.add_space(4.0);
    let used = ui
        .horizontal_wrapped(|ui| {
            ui.label(t("\u{E2DC} Puedes usar otro nombre libre:", "\u{E2DC} You can use another free name:"));
            ui.button(tr!("Usar «{}»", "Use «{}»", free.display()))
                .on_hover_text(t(
                    "Cambia la nueva ubicación a este nombre (la carpeta se creará) \
                     y vuelve a simular. No toca la carpeta que ya existe.",
                    "Changes the new location to this name (the folder will be created) \
                     and simulates again. The existing folder is not touched.",
                ))
                .clicked()
        })
        .inner;
    theme::help(
        ui,
        t(
            "El nombre no afecta a los programas: siguen usando la ruta de siempre, donde queda el enlace. \
             No se juntan las dos carpetas para que no se mezclen sus archivos y puedas deshacer.",
            "The name does not affect your programs: they keep using the usual path, where the link stays. \
             The two folders are not merged, so their files do not mix and you can undo.",
        ),
    );
    used
}

/// Todo lo medido y, si se puede mover, los pasos exactos.
fn plan_details(ui: &mut egui::Ui, plan: &Plan, opts: preflight::Options) {
    let weak = theme::colors().text_weak;
    if let Some(s) = &plan.scan {
        theme::status(ui, theme::colors().text, &format!(
            "\u{E24A} {} · {} · {}",
            count(s.files, t("archivo", "file"), t("archivos", "files")),
            count(s.dirs, t("carpeta", "folder"), t("carpetas", "folders")),
            human_bytes(s.bytes)
        ));
    }
    if let Some(sp) = &plan.space {
        theme::status(ui, theme::colors().text, &tr!(
            "\u{E2A0} {} {} libres  ->  {}. {}",
            "\u{E2A0} {} {} free  ->  {}. {}",
            sp.source_drive,
            human_bytes(sp.source_free),
            human_bytes(sp.source_after()),
            freed_when(&sp.source_drive, opts)
        ));
        theme::status(ui, theme::colors().text, &tr!(
            "\u{E2A0} {} {} libres  ->  {} después de mover",
            "\u{E2A0} {} {} free  ->  {} after moving",
            sp.dest_drive,
            human_bytes(sp.dest_free),
            human_bytes(sp.dest_after())
        ));
    }
    for c in plan.checks.iter().filter(|c| c.level == Level::Ok) {
        theme::status(ui, green(), &format!("\u{E182} {}", c.msg));
    }
    if !plan.steps.is_empty() {
        ui.add_space(8.0);
        ui.strong(t("Lo que se hará al pulsar «Mover y enlazar»:", "What will happen when you press «Move and link»:"));
        for (i, step) in plan.steps.iter().enumerate() {
            theme::status(ui, weak, &format!("{}. {step}", i + 1));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chosen_folder_is_kept_for_the_next_source() {
        let source = r"C:\Users\X\AppData\Roaming\Discord";
        let mut st = MoveState { source: source.to_owned(), ..Default::default() };
        st.use_shortcut(Side::To, Path::new(r"E:\AppData"));
        assert_eq!(st.dest, r"E:\AppData\Discord");
        // Al elegir otra carpeta sigue en ese sitio; si se escribe a mano, manda lo escrito.
        st.source = r"C:\Users\X\AppData\Local\Otra".into();
        st.suggest_dest(&Settings::default());
        assert_eq!(st.dest, r"E:\AppData\Otra");
        st.dest = r"F:\Mio".into();
        st.suggest_dest(&Settings::default());
        assert_eq!((st.dest.as_str(), st.chosen_root.is_none()), (r"F:\Mio", true));
    }

    #[test]
    fn first_sentence_splits_title_and_detail() {
        assert_eq!(first_sentence("Discord está abierto. Ciérralo. Y repite."), ("Discord está abierto", "Ciérralo. Y repite."));
        assert_eq!(first_sentence(r"El origen C:\a.b no existe."), (r"El origen C:\a.b no existe", ""));
    }
}
