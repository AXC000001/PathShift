//! Modo «Mover y enlazar»: simular (preflight), confirmar y ejecutar.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicU8, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

use eframe::egui;
use egui_phosphor::regular as icon;

use super::create_link::{pick_folder, symlink_hint};
use super::guide::{self, Now};
use super::move_visual::{self, Change, DestPreview, Trip};
use super::shortcuts::Side;
use super::taskbar::Progress;
use super::{theme, green, red, yellow};

use crate::app::{lock, SharedJournal};
use crate::core::journal::{Operation, Stage};
use crate::core::mover::{self, MoveError};
use crate::core::preflight::{self, with_suffix, Level, Plan, SpaceForecast, BACKUP_SUFFIX};
use crate::core::settings::Settings;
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
    /// Lo que pasó al mover, o al soltar algo que no era una carpeta.
    notes: Vec<Note>,
    /// Última «Nueva ubicación» propuesta con la carpeta por defecto. Mientras
    /// el usuario no la cambie a mano, se actualiza al cambiar el origen.
    suggested: Option<String>,
    /// Carpeta elegida con un atajo de «Hacia»: sustituye a la de por defecto.
    chosen_root: Option<PathBuf>,
    /// Carpeta que se acaba de mover (mientras siga en el campo).
    moved: Option<String>,
    /// Lo último que se movió, [de, a]: la siguiente carpeta va a su lado, no dentro.
    last_trip: Option<[String; 2]>,
    /// Destino que se enseña en su recuadro.
    preview: DestPreview,
}

/// Cómo es una noticia: de eso sale su color y su icono.
#[derive(Clone, Copy, PartialEq)]
enum Tone {
    Good,
    Care,
    Bad,
}

struct Note {
    tone: Tone,
    title: String,
    detail: String,
}

impl Note {
    fn new(tone: Tone, title: impl Into<String>, detail: impl Into<String>) -> Self {
        Self { tone, title: title.into(), detail: detail.into() }
    }

    fn show(&self, ui: &mut egui::Ui) {
        let mark = match self.tone {
            Tone::Good => (green(), icon::CHECK_CIRCLE),
            Tone::Care => (yellow(), icon::WARNING),
            Tone::Bad => (red(), icon::WARNING_CIRCLE),
        };
        guide::line(ui, mark, &self.title, &self.detail);
    }
}

/// En qué momento está la página.
enum Phase<'a> {
    Moving(&'a RunJob),
    Simulating(&'a SimJob),
    /// Ya es un enlace.
    Moved,
    Planned(&'a Plan),
    Failed,
    Choosing,
}

impl MoveState {
    fn phase(&self) -> Phase<'_> {
        if let Some(job) = &self.run {
            Phase::Moving(job)
        } else if let Some(job) = &self.simulation {
            Phase::Simulating(job)
        } else if self.just_moved() {
            Phase::Moved
        } else if let Some((_, plan)) = &self.result {
            Phase::Planned(plan)
        } else if self.notes.iter().any(|n| n.tone == Tone::Bad) {
            Phase::Failed
        } else {
            Phase::Choosing
        }
    }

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
        self.notes.clear();
        if self.simulation.is_none() && self.run.is_none() && self.confirm.is_none() {
            self.result = None;
        }
    }

    /// Carpeta soltada sobre la ventana: pasa a ser la «Carpeta a mover».
    pub fn drop_source(&mut self, path: &Path) {
        if self.is_running() {
            return;
        }
        self.notes.clear();
        if path.is_dir() {
            self.source = path.display().to_string();
        } else {
            self.notes.push(Note::new(
                Tone::Care,
                tr!("{} no es una carpeta", "{} is not a folder", path.display()),
                t("Suelta una carpeta para moverla.", "Drop a folder to move it."),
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
            self.save_in(parent);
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

    /// Al cambiar de carpeta tras mover una: se sigue guardando en el mismo sitio, junto a
    /// la anterior. Si no, el destino viejo (que ya existe) se tomaría como sitio donde guardar.
    fn keep_place(&mut self) {
        let Some([source, dest]) = &self.last_trip else { return };
        if preflight::clean_path(&self.source) == source {
            return;
        }
        if self.dest == *dest && self.suggested.as_ref() != Some(dest) {
            self.chosen_root = Path::new(preflight::clean_path(dest)).parent().map(Path::to_path_buf);
            self.suggested = Some(dest.clone());
        }
        self.last_trip = None;
    }

    /// «Mover otra carpeta»: deja la página como al abrir, en el mismo sitio.
    fn start_over(&mut self) {
        self.source.clear();
        self.keep_place();
        self.dest.clear();
        self.suggested = None;
        self.moved = None;
        self.notes.clear();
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
        Trip::Going(step_name(self.step.load(Ordering::Relaxed)), self.part())
    }

    /// Cuánto lleva la copia (0.0 a 1.0), si se sabe.
    fn part(&self) -> Option<f32> {
        let copied = self.copied.load(Ordering::Relaxed);
        (self.step.load(Ordering::Relaxed) == 1 && self.total > 0).then(|| (copied as f32 / self.total as f32).min(1.0))
    }
}

/// Lo que se puede pulsar en el recuadro.
#[derive(Clone, Copy)]
enum Action {
    Simulate,
    Move,
    Another,
    SeeLinks,
}

/// `true`: se pidió ver «Mis enlaces».
pub fn show(ui: &mut egui::Ui, st: &mut MoveState, journal: Option<&SharedJournal>, cfg: &Settings, disks: &[Disk]) -> bool {
    let mut change = None;
    let (inputs, action) = guide::show(
        ui,
        st,
        |ui, st| choices(ui, st, cfg, disks),
        |st, inputs| now(st, inputs, journal.is_some(), cfg),
        |ui, st, inputs| change = body(ui, st, inputs, cfg, disks),
    );
    // «Usar «X (2)»» cambia la nueva ubicación y vuelve a simular.
    if let Some(free) = change {
        st.dest = free.display().to_string();
        let inputs = Inputs { dest: preflight::clean_path(&st.dest).to_owned(), ..inputs };
        simulate(ui.ctx(), st, inputs);
    } else {
        match action {
            Some(Action::Simulate) => {
                let inputs = resolve_dest(st, &inputs);
                simulate(ui.ctx(), st, inputs);
            }
            Some(Action::Move) => ask(st, &inputs),
            Some(Action::Another) => st.start_over(),
            Some(Action::SeeLinks) => return true,
            None => {}
        }
    }
    if let Some(journal) = journal {
        confirm_window(ui.ctx(), st, journal, cfg.expert);
    }
    false
}

/// Qué mover, adónde y con qué tipo de enlace.
fn choices(ui: &mut egui::Ui, st: &mut MoveState, cfg: &Settings, disks: &[Disk]) -> Inputs {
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

    if editable {
        st.keep_place();
        st.suggest_dest(cfg);
    }
    poll_simulation(st);
    poll_run(st);
    // Se eligió otra carpeta (o el enlace ya no está): lo contado era de la anterior.
    if st.run.is_none() && st.moved.is_some() && !st.just_moved() {
        st.moved = None;
        st.notes.clear();
    }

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
    inputs
}

/// Título, resumen y botones de cada momento.
fn now(st: &MoveState, inputs: &Inputs, journal: bool, cfg: &Settings) -> Now<Action> {
    let ready = !inputs.source.is_empty() && !inputs.dest.is_empty();
    let button = |text, action, primary, enabled, tip| guide::Button { text, action, primary, enabled, tip };
    let simulate = |text, primary| {
        let tip = t("Revisa todo sin tocar nada y muestra qué se haría.", "Checks everything without touching anything and shows what would be done.");
        button(text, Action::Simulate, primary, ready, tip)
    };
    let go = || {
        let tip = if journal { "" } else { t("Desactivado: no se pudo abrir el registro de operaciones.", "Disabled: the operations log could not be opened.") };
        button(t("Mover y enlazar", "Move and link"), Action::Move, true, ready && journal, tip)
    };
    let one_click = cfg.one_click();
    let again = t("Volver a simular", "Simulate again");
    let short = |a: &str, b: &str| (a.to_owned(), b.to_owned());
    match st.phase() {
        Phase::Moving(job) => {
            let part = job.part().map_or_else(String::new, |p| format!(" · {:.0} %", p * 100.0));
            let step = step_name(job.step.load(Ordering::Relaxed));
            Now { title: t("Moviendo", "Moving"), short: (format!("{step}{part}"), t("No cierres PathShift hasta que termine", "Do not close PathShift until it finishes").to_owned()), important: false, buttons: vec![] }
        }
        Phase::Simulating(_) => Now { title: t("Revisando…", "Checking…"), short: short(t("Revisando…", "Checking…"), t("No se toca nada", "Nothing is touched")), important: false, buttons: vec![] },
        Phase::Moved => Now {
            title: t("Listo", "Done"),
            short: st.notes.first().map_or_else(|| (moved_title(&inputs.source), String::new()), |n| (n.title.clone(), st.notes.get(1).map_or_else(String::new, |n| n.title.clone()))),
            important: st.notes.len() > 1,
            buttons: vec![
                button(t("Ver en Mis enlaces", "See it in My links"), Action::SeeLinks, false, true, ""),
                button(t("Mover otra carpeta", "Move another folder"), Action::Another, true, true, ""),
            ],
        },
        Phase::Planned(plan) if plan.can_execute() => {
            let same = plan.spec.as_ref().is_some_and(|s| s.same_volume);
            let detail = match &plan.space {
                _ if same => t("Mismo disco: al instante", "Same drive: instant").to_owned(),
                Some(s) => tr!("Cabe en {} y se puede deshacer", "It fits on {} and can be undone", s.dest_drive),
                None => t("Se puede deshacer", "It can be undone").to_owned(),
            };
            Now {
                title: t("Así quedará", "How it will be"),
                short: (t("Todo listo para mover", "Ready to move").to_owned(), detail),
                // El primer aviso (cerrar la aplicación) sale siempre: la franja no se abre por él.
                important: plan.checks.iter().filter(|c| c.level == Level::Warn).count() > 1,
                buttons: vec![simulate(again, false), go()],
            }
        }
        Phase::Planned(plan) => {
            let first = plan.checks.iter().find(|c| c.level == Level::Block).map_or("", |c| &c.msg);
            let (title, detail) = first_sentence(first);
            let mut buttons = vec![simulate(again, false)];
            // En «un clic» el motor vuelve a comprobar: puede que ya esté arreglado.
            buttons.extend(one_click.then(go));
            Now { title: t("Hay algo que resolver", "Something to fix"), short: short(title, detail), important: true, buttons }
        }
        Phase::Failed => {
            let note = st.notes.iter().find(|n| n.tone == Tone::Bad);
            let mut buttons = vec![simulate(again, !one_click)];
            buttons.extend(one_click.then(go));
            Now { title: t("No se pudo mover", "It could not be moved"), short: note.map_or_else(Default::default, |n| (n.title.clone(), n.detail.clone())), important: true, buttons }
        }
        Phase::Choosing => {
            let short = if inputs.source.is_empty() {
                short(t("Elige la carpeta de arriba", "Choose the folder above"), t("Paso 1 de 3", "Step 1 of 3"))
            } else if inputs.dest.is_empty() {
                short(t("Elige dónde guardarla", "Choose where to keep it"), t("Paso 2 de 3", "Step 2 of 3"))
            } else {
                short(last_step(one_click), t("Paso 3 de 3", "Step 3 of 3"))
            };
            let mut buttons = vec![simulate(t("Simular", "Simulate"), ready && !one_click)];
            buttons.extend(one_click.then(go));
            Now { title: t("Qué sigue", "What is next"), short, important: !st.notes.is_empty(), buttons }
        }
    }
}

fn last_step(one_click: bool) -> &'static str {
    if one_click { t("Pulsa «Mover y enlazar»", "Press «Move and link»") } else { t("Pulsa «Simular»", "Press «Simulate»") }
}

fn moved_title(source: &str) -> String {
    let name = Path::new(source).file_name().map_or_else(|| source.to_owned(), |n| n.to_string_lossy().into_owned());
    tr!("{name} ahora es un enlace", "{name} is now a link")
}

/// Lo que cuenta el recuadro. Devuelve el nombre libre, si se pidió usarlo.
fn body(ui: &mut egui::Ui, st: &MoveState, inputs: &Inputs, cfg: &Settings, disks: &[Disk]) -> Option<PathBuf> {
    for note in &st.notes {
        note.show(ui);
    }
    match st.phase() {
        Phase::Moving(job) => show_progress(ui, job, inputs.opts.no_backups),
        Phase::Simulating(job) => {
            ui.horizontal(|ui| {
                ui.add(egui::Spinner::new().size(theme::ICON));
                theme::status(ui, theme::colors().text, t("Midiendo la carpeta", "Measuring the folder"));
            });
            let seen = count(job.progress.load(Ordering::Relaxed), t("archivo", "file"), t("archivos", "files"));
            theme::help(ui, &tr!("{seen}. No se toca nada.", "{seen}. Nothing is touched."));
            ui.ctx().request_repaint_after(Duration::from_millis(100));
        }
        // Se cambió de idioma: los textos de entonces ya no están.
        Phase::Moved if st.notes.is_empty() => guide::line(ui, (green(), icon::CHECK_CIRCLE), &moved_title(&inputs.source), ""),
        Phase::Moved | Phase::Failed => {}
        Phase::Planned(plan) => return show_plan(ui, plan, inputs.opts, disks),
        Phase::Choosing => {
            if cfg.one_click() {
                guide::line(
                    ui,
                    (yellow(), icon::LIGHTNING),
                    t("Modo de un clic", "One-click mode"),
                    t("«Mover y enlazar» comprueba todo y mueve de una vez.", "«Move and link» checks everything and moves in one go."),
                );
            }
            let names = [t("Elige la carpeta", "Choose the folder"), t("Elige dónde guardarla", "Choose where to keep it"), last_step(cfg.one_click())];
            guide::steps(ui, names, [!inputs.source.is_empty(), !inputs.dest.is_empty()]);
            theme::help(
                ui,
                t(
                    "Simular revisa todo sin tocar nada. Al mover queda un enlace y tus programas no notan el cambio.",
                    "Simulating checks everything without touching anything. Moving leaves a link, so your programs do not notice.",
                ),
            );
        }
    }
    None
}

/// Pide confirmar el movimiento (en modo experto empieza ya).
fn ask(st: &mut MoveState, inputs: &Inputs) {
    let runnable = st.result.as_ref().and_then(|(i, plan)| plan.spec.as_ref().map(|spec| (i, plan, spec)));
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
        // «Un clic», sin simulación: no se sabe el tamaño (se verá solo actividad).
        None => Confirm {
            inputs: resolve_dest(st, inputs),
            files: 0,
            bytes: 0,
            same_volume: false,
            closed_app: false,
        },
    });
}

fn simulate(ctx: &egui::Context, st: &mut MoveState, inputs: Inputs) {
    st.result = None;
    st.notes.clear();
    st.simulation = Some(start_simulation(ctx, inputs));
}

/// Si la nueva ubicación es una carpeta que ya existe, usa «carpeta\nombre» y lo
/// deja escrito en el campo, para que se vea dónde irá.
fn resolve_dest(st: &mut MoveState, inputs: &Inputs) -> Inputs {
    let dest = preflight::dest_in_folder(Path::new(&inputs.source), Path::new(&inputs.dest));
    st.dest = dest.display().to_string();
    // Se escribió dónde guardar: vale también si luego se elige otra carpeta.
    if dest != Path::new(&inputs.dest) {
        st.chosen_root = Some(PathBuf::from(&inputs.dest));
        st.suggested = Some(st.dest.clone());
    }
    Inputs { dest: st.dest.clone(), ..inputs.clone() }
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
            st.notes.clear();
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
    st.notes = match result {
        Ok((op, not_released)) => {
            let source = preflight::clean_path(&st.source).to_owned();
            st.last_trip = Some([source.clone(), st.dest.clone()]);
            st.moved = Some(source);
            let mut notes = vec![Note::new(
                Tone::Good,
                moved_title(&op.source.display().to_string()),
                tr!(
                    "Sus archivos están en {}. Tus programas usan la ruta de siempre.",
                    "Its files are in {}. Your programs use the usual path.",
                    op.dest.display()
                ),
            )];
            let bak = with_suffix(&op.source, BACKUP_SUFFIX);
            if op.space_released {
                let detail = if permanent {
                    t("El original se borró. La única copia es la del destino.", "The original was deleted. The only copy is at the destination.")
                } else {
                    t(
                        "El original está en la Papelera. El espacio se recupera al vaciarla.",
                        "The original is in the Recycle Bin. You get the space back once you empty it.",
                    )
                };
                notes.push(Note::new(Tone::Care, t("Sin respaldo", "No backup"), detail));
            } else if let Some(e) = not_released {
                notes.push(Note::new(
                    Tone::Care,
                    t("No se pudo quitar el original", "The original could not be removed"),
                    tr!("{e}. Sigue en {}; usa «Liberar espacio» en Mis enlaces.", "{e}. It is still at {}; use «Free space» in My links.", bak.display()),
                ));
            } else if !op.same_volume {
                notes.push(Note::new(
                    Tone::Care,
                    t("Falta recuperar el espacio", "The space is not back yet"),
                    tr!(
                        "El original sigue en {}, por si quieres deshacer. Prueba tu programa y luego pulsa «Liberar espacio» en Mis enlaces.",
                        "The original is still at {}, in case you want to undo. Try your program and then press «Free space» in My links.",
                        bak.display()
                    ),
                ));
            }
            notes
        }
        Err(e) => {
            let text = e.to_string();
            let (title, detail) = first_sentence(&text);
            vec![Note::new(Tone::Bad, title, detail)]
        }
    };
}

fn show_progress(ui: &mut egui::Ui, job: &RunJob, no_backups: bool) {
    let step = job.step.load(Ordering::Relaxed);
    let (mut names, at) = if job.same_volume {
        (vec![t("Mover la carpeta", "Move the folder")], usize::from(step >= 4))
    } else {
        (vec![t("Copiar", "Copy"), t("Verificar la copia", "Verify the copy")], match step { 0 | 1 => 0, 2 | 3 => 1, _ => 2 })
    };
    names.push(t("Poner el enlace", "Place the link"));
    if no_backups && !job.same_volume {
        names.push(t("Quitar el original", "Remove the original"));
    }
    guide::tasks(ui, &names, if step == STEP_CLEANING { names.len() - 1 } else { at });
    let copied = job.copied.load(Ordering::Relaxed);
    if let Some(part) = job.part() {
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            theme::meter(ui, &[(part, theme::colors().accent_hover)]);
            theme::help(ui, &tr!("{:.0} % · {} de {}", "{:.0} % · {} of {}", part * 100.0, human_bytes(copied), human_bytes(job.total)));
            let rate = super::rate_text(copied, job.total, job.started.elapsed());
            theme::help(ui, rate.trim_start_matches(" · "));
        });
    } else if step == 1 && copied > 0 {
        theme::help(ui, &human_bytes(copied));
    }
    theme::status(ui, yellow(), t("No cierres PathShift hasta que termine.", "Do not close PathShift until it finishes."));
    ui.ctx().request_repaint_after(Duration::from_millis(100));
}

/// Cuándo se recupera el espacio del disco de origen: no es al terminar de mover.
fn freed_when(drive: &str, opts: preflight::Options) -> String {
    match (opts.no_backups, opts.permanent) {
        (true, true) => tr!("El espacio de {drive} se recupera al terminar.", "The space on {drive} comes back when it finishes."),
        (true, false) => tr!("El espacio de {drive} se recupera al vaciar la Papelera.", "The space on {drive} comes back once you empty the Recycle Bin."),
        (false, _) => tr!("El espacio de {drive} se recupera al quitar el respaldo («Liberar espacio»).", "The space on {drive} comes back once you remove the backup («Free space»)."),
    }
}

/// Resultado de la simulación: cómo quedará o los problemas. El resto, en «Ver detalles».
/// Devuelve el nombre libre, si se pidió usarlo.
fn show_plan(ui: &mut egui::Ui, plan: &Plan, opts: preflight::Options, disks: &[Disk]) -> Option<PathBuf> {
    let mut use_name = None;
    let of = |level: Level| plan.checks.iter().filter(move |c| c.level == level);
    let ready = plan.can_execute();
    let fine = (green(), icon::CHECK_CIRCLE);
    if ready {
        if plan.spec.as_ref().is_some_and(|s| s.same_volume) {
            guide::line(ui, fine, t("Mismo disco: al instante", "Same drive: instant"), t("No libera espacio.", "It frees no space."));
        } else if let Some(space) = &plan.space {
            guide::line(ui, fine, &tr!("Cabe en {}", "It fits on {}", space.dest_drive), "");
        }
        guide::line(ui, fine, t("Nada abierto dentro", "Nothing open inside"), "");
        guide::line(ui, fine, t("Se puede deshacer", "It can be undone"), "");
    } else {
        for c in of(Level::Block) {
            let (title, detail) = first_sentence(&c.msg);
            guide::line(ui, (red(), icon::WARNING_CIRCLE), title, detail);
        }
        if let Some(free) = plan.free_dest.as_ref().filter(|free| free_name(ui, free)) {
            use_name = Some(free.clone());
        }
        fine_checks(ui, plan);
    }
    for c in of(Level::Warn) {
        let (title, detail) = first_sentence(&c.msg);
        guide::line(ui, (yellow(), icon::WARNING), title, detail);
    }
    if let Some(space) = plan.space.as_ref().filter(|_| ready) {
        let freed = human_bytes(space.bytes);
        let from = match (opts.no_backups, opts.permanent) {
            (true, true) => tr!("{} recuperas {freed} al terminar", "{} you get {freed} back when it finishes", space.source_drive),
            (true, false) => tr!("{} recuperas {freed} al vaciar la Papelera", "{} you get {freed} back once you empty the Recycle Bin", space.source_drive),
            (false, _) => tr!("{} recuperas {freed} al liberar el respaldo", "{} you get {freed} back once you free the backup", space.source_drive),
        };
        let to = tr!("{} quedan {} libres", "{} {} left free", space.dest_drive, human_bytes(space.dest_after()));
        for (text, drive, change) in [(from, &space.source_drive, Change::Leaves(space.bytes)), (to, &space.dest_drive, Change::Arrives(space.bytes))] {
            ui.scope(|ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                theme::help(ui, &text);
                if let Some(d) = disks.iter().find(|d| d.letter == *drive) {
                    move_visual::space_meter(ui, d, Some(change));
                }
            });
        }
    }

    let open_id = egui::Id::new("plan_details");
    let mut open = ui.data(|d| d.get_temp::<bool>(open_id)).unwrap_or(false);
    let details = if open { t("Ocultar detalles", "Hide details") } else { t("Ver detalles", "Show details") };
    if ui.add(theme::quiet(details)).clicked() {
        open = !open;
        ui.data_mut(|d| d.insert_temp(open_id, open));
    }
    if open {
        plan_details(ui, plan, opts);
    }
    use_name
}

/// Separa la primera frase (título) del resto (explicación).
fn first_sentence(msg: &str) -> (&str, &str) {
    match msg.split_once(". ") {
        Some((first, rest)) => (first, rest.trim()),
        None => (msg.trim_end_matches('.'), ""),
    }
}

/// «Las otras 4 comprobaciones están bien», si algo bloquea.
fn fine_checks(ui: &mut egui::Ui, plan: &Plan) {
    let fine = plan.checks.iter().filter(|c| c.level == Level::Ok).count();
    if fine == 0 {
        return;
    }
    let text = if fine == 1 {
        t("La otra comprobación está bien", "The other check is fine").to_owned()
    } else {
        tr!("Las otras {fine} comprobaciones están bien", "The other {fine} checks are fine")
    };
    guide::line(ui, (green(), icon::CHECK), &text, "");
}

/// Propone otro nombre cuando el destino está ocupado. `true` si se pulsó «Usar».
fn free_name(ui: &mut egui::Ui, free: &Path) -> bool {
    let name = free.file_name().map(|n| n.to_string_lossy()).unwrap_or_default();
    let button = egui::Button::new(tr!("Usar «{name}»", "Use «{name}»"))
        .fill(theme::colors().selected)
        .stroke(egui::Stroke::new(1.0_f32, theme::colors().accent))
        .wrap()
        .min_size(egui::vec2(ui.available_width(), theme::CONTROL_H));
    let used = ui
        .add(button)
        .on_hover_text(tr!(
            "{}\n\nCambia la nueva ubicación a este nombre (la carpeta se creará) y vuelve a simular. \
             No toca la carpeta que ya existe.",
            "{}\n\nChanges the new location to this name (the folder will be created) and simulates again. \
             The existing folder is not touched.",
            free.display()
        ))
        .clicked();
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

    /// La página en una ventana, para pulsar lo que se lee en ella.
    struct Bench {
        ctx: egui::Context,
        st: MoveState,
        journal: SharedJournal,
        size: egui::Vec2,
        texts: Vec<(String, egui::Pos2)>,
        see_links: bool,
    }

    impl Bench {
        fn frame(&mut self, events: Vec<egui::Event>) {
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, self.size);
            let out = self.ctx.clone().run(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    self.see_links |= show(ui, &mut self.st, Some(&self.journal), &Settings::default(), &[]);
                });
            });
            let seen = out.shapes.iter().filter_map(|s| match &s.shape {
                egui::Shape::Text(t) => Some((t.galley.text().to_owned(), t.visual_bounding_rect().center())),
                _ => None,
            });
            self.texts = seen.collect();
        }

        /// Espera a que se lea `text` y lo pulsa (si está dos veces, el de encima).
        fn press(&mut self, text: &str) {
            let limit = Instant::now() + Duration::from_secs(20);
            let at = loop {
                self.frame(vec![]);
                self.frame(vec![]);
                if let Some((_, at)) = self.texts.iter().rev().find(|(seen, _)| seen == text) {
                    break *at;
                }
                assert!(Instant::now() < limit, "no sale «{text}»: {:?}", self.texts);
                std::thread::sleep(Duration::from_millis(20));
            };
            let button = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
            self.frame(vec![egui::Event::PointerMoved(at)]);
            self.frame(vec![button(true)]);
            self.frame(vec![button(false)]);
        }
    }

    /// De principio a fin, a clics y con una carpeta de verdad: en ventana ancha y en estrecha.
    #[test]
    fn a_folder_is_moved_by_pressing_what_the_page_says() {
        for size in [egui::vec2(1000.0, 700.0), egui::vec2(700.0, 460.0)] {
            let tmp = crate::core::safe_fs::test_util::TempDir::new();
            let (source, dest) = (tmp.path().join("Origen"), tmp.path().join("Destino"));
            std::fs::create_dir(&source).unwrap();
            std::fs::write(source.join("dato.txt"), "hola").unwrap();
            let journal = crate::core::journal::Journal::open(tmp.path().join("journal.json")).unwrap();
            let st = MoveState { source: source.display().to_string(), dest: dest.display().to_string(), kind: LinkKind::Junction, ..Default::default() };
            let ctx = egui::Context::default();
            theme::apply(&ctx);
            let mut b = Bench { ctx, st, journal: Arc::new(std::sync::Mutex::new(journal)), size, texts: vec![], see_links: false };
            b.press("Simular");
            b.press("Mover y enlazar");
            assert!(std::fs::read_link(&source).is_err(), "antes pregunta");
            b.press("Cerré la aplicación que usa esta carpeta");
            b.press("Mover y enlazar");
            b.press("Ver en Mis enlaces");
            assert!(b.see_links && std::fs::read_link(&source).is_ok());
            assert_eq!(std::fs::read_to_string(dest.join("dato.txt")).unwrap(), "hola");
            // Se elige otra carpeta y se simula, pulsando antes «Mover otra carpeta» o no.
            if size.x > 800.0 {
                b.press("Mover otra carpeta");
                assert!(b.st.source.is_empty() && b.st.notes.is_empty());
            }
            let other = tmp.path().join("Segunda");
            std::fs::create_dir(&other).unwrap();
            b.st.source = other.display().to_string();
            b.press("Simular");
            assert_eq!(b.st.dest, tmp.path().join("Segunda").display().to_string(), "al lado, no dentro de la anterior");
            // Lo mismo si se escribe una carpeta que ya existe como sitio donde guardar.
            let place = tmp.path().join("Sitio");
            std::fs::create_dir(&place).unwrap();
            b.st.dest = place.display().to_string();
            b.press("Simular");
            assert_eq!(b.st.dest, place.join("Segunda").display().to_string());
            b.st.source = tmp.path().join("Tercera").display().to_string();
            b.frame(vec![]);
            assert_eq!(b.st.dest, place.join("Tercera").display().to_string());
        }
    }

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

    /// Pasó de verdad: la segunda carpeta se metía dentro de la primera.
    #[test]
    fn the_next_folder_goes_beside_the_last_one_not_inside() {
        let mut st = MoveState { source: r"C:\X\Uno".into(), dest: r"D:\Datos\Primera".into(), ..Default::default() };
        st.last_trip = Some([st.source.clone(), st.dest.clone()]);
        let cfg = Settings::default();
        let next = |st: &mut MoveState| {
            st.keep_place();
            st.suggest_dest(&cfg);
            st.dest.clone()
        };
        assert_eq!(next(&mut st), r"D:\Datos\Primera", "mientras no se cambie de carpeta, no se toca");
        st.source = r"C:\X\Dos".into();
        assert_eq!(next(&mut st), r"D:\Datos\Dos");
        st.source = r"C:\X\Tres".into();
        assert_eq!(next(&mut st), r"D:\Datos\Tres");
        // Con «Mover otra carpeta» también se recuerda el sitio.
        st.dest = r"E:\Otro\Tres".into();
        next(&mut st);
        st.last_trip = Some([st.source.clone(), st.dest.clone()]);
        st.start_over();
        assert_eq!(next(&mut st), r"E:\Otro");
        st.source = r"C:\X\Cuatro".into();
        assert_eq!(next(&mut st), r"E:\Otro\Cuatro");
        // Lo que se escribe a mano para la siguiente manda.
        st.last_trip = Some([st.source.clone(), st.dest.clone()]);
        (st.source, st.dest) = (r"C:\X\Cinco".into(), r"F:\Mio".into());
        assert_eq!(next(&mut st), r"F:\Mio");
    }

    #[test]
    fn first_sentence_splits_title_and_detail() {
        assert_eq!(first_sentence("Discord está abierto. Ciérralo. Y repite."), ("Discord está abierto", "Ciérralo. Y repite."));
        assert_eq!(first_sentence(r"El origen C:\a.b no existe."), (r"El origen C:\a.b no existe", ""));
    }
}
