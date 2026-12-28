//! Página «Mover carpeta»: qué mover y adónde, la revisión (preflight) que se hace sola, la
//! pregunta y el movimiento. Con dos o más carpetas, «Desde» pasa a ser una lista.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

use eframe::egui;
use egui_phosphor::regular as icon;

use super::manager::Freeing;
use super::create_link::{not_folders, pick_folder, pick_folders, symlink_hint};
use super::folder_list::{self, Aims, ListUi, Mark, Places, Row};
use super::guide::{self, Now};
use super::rate::Rate;
use super::move_visual::{self, free_on, name_of, Change, DestPreview, Head};
use super::shortcuts::{drop_on, Side};
use super::taskbar::Progress;
use super::unblock::{Unblock, Want};
use super::{green, help, motion, red, theme, yellow};

use crate::app::SharedJournal;
use crate::core::awake::Awake;
use crate::core::batch::{self, Event, Finished, Item, Known, Master, Trip, Watch};
use crate::core::i18n::t;
use crate::core::journal::{Operation, Stage};
use crate::core::mover::MoveError;
use crate::core::preflight::{self, same_path, with_suffix, Level, Plan, SpaceForecast, Step, StepKind, BACKUP_SUFFIX};
use crate::core::settings::{Settings, Shortcut};
use crate::core::volume::{self, Disk};
use crate::core::{count, detector, human_bytes, LinkKind};
use crate::tr;

/// Se revisa cuando se deja de cambiar cosas durante este rato.
const PAUSE: Duration = Duration::from_millis(600);

#[derive(Default)]
pub struct MoveState {
    /// Lo último acabó bien y se pidió apagar la PC (`take_off_due`).
    off_due: bool,
    /// Con una sola carpeta: qué y adónde.
    source: String,
    dest: String,
    /// Con dos o más: la lista y dónde van las que no tienen otro sitio.
    list: Vec<Item>,
    place: String,
    list_ui: ListUi,
    aims: Aims,
    /// Lo que ya está movido.
    known: Known,
    /// Lo que mide cada carpeta, de la última revisión.
    sizes: HashMap<PathBuf, u64>,
    kind: LinkKind,
    /// Lo que se va a revisar en cuanto se deje de cambiar.
    waiting: Option<(Inputs, Instant)>,
    checking: Option<CheckJob>,
    result: Option<Checked>,
    /// Se está preguntando si se mueve.
    asking: bool,
    run: Option<RunJob>,
    /// Cómo acabó cada una de la lista.
    ended: Option<Ended>,
    /// Lo que pasó al mover una, o al soltar algo que no era una carpeta.
    notes: Vec<Note>,
    /// Con esto falló: no se vuelve a revisar solo, para que se lea por qué.
    failed: Option<Inputs>,
    /// No falló: se canceló.
    cancelled: bool,
    /// Los pasos del que falló y en cuál se paró.
    stopped: Option<(Vec<Step>, usize)>,
    /// Última «Nueva ubicación» propuesta con la carpeta por defecto. Mientras
    /// el usuario no la cambie a mano, se actualiza al cambiar el origen.
    suggested: Option<String>,
    /// Carpeta elegida con un atajo de «Hacia»: sustituye a la de por defecto.
    chosen_root: Option<PathBuf>,
    /// Carpeta que se acaba de mover (mientras siga en el campo).
    moved: Option<String>,
    /// Esa operación: su respaldo se puede liberar desde aquí.
    moved_op: Option<Operation>,
    /// Lo último que se movió: la siguiente carpeta va a su lado, no dentro.
    last_trip: Option<LastTrip>,
    /// Cerrar lo que estorba o abrir como administrador.
    unblock: Unblock,
    /// Destino que se enseña en su recuadro.
    preview: DestPreview,
    /// Dónde se apunta lo que falta por mover.
    pending: Option<PathBuf>,
    /// Lo que hay viene de una lista que se quedó a medias al cerrarse PathShift.
    restored: bool,
    /// Los últimos sitios donde se guardó algo: salen como atajos hasta cerrar PathShift.
    temp: Vec<Shortcut>,
    /// Cómo va lo que se pidió liberar en «Listo».
    freeing: Option<Freeing>,
}

/// Cuántos sitios se recuerdan como atajos temporales.
const TEMP: usize = 4;

/// Dónde se eligió guardar: una maestra está dentro de ese sitio.
fn base(trip: &Trip) -> Option<&Path> {
    trip.dest.parent().and_then(|p| if trip.master { p.parent() } else { Some(p) })
}

/// Lo escrito en los dos campos y la carpeta donde quedó.
struct LastTrip {
    source: String,
    dest: String,
    root: PathBuf,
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
    /// Deja de contarse cuando esta carpeta ya no está.
    about: Option<PathBuf>,
}

impl Note {
    fn new(tone: Tone, title: impl Into<String>, detail: impl Into<String>) -> Self {
        Self { tone, title: title.into(), detail: detail.into(), about: None }
    }

    fn show(&self, ui: &mut egui::Ui) {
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

/// En qué momento está la página.
enum Phase<'a> {
    Moving(&'a RunJob),
    /// `None`: a punto de empezar.
    Checking(Option<&'a CheckJob>),
    Asking(&'a Checked),
    /// Ya es un enlace.
    Moved,
    /// Terminó la lista.
    Ended(&'a Ended),
    Planned(&'a Checked),
    Failed,
    Choosing,
}

impl MoveState {
    /// Hay una lista (dos carpetas o más).
    pub fn many(&self) -> bool {
        !self.list.is_empty()
    }

    fn phase(&self) -> Phase<'_> {
        if let Some(job) = &self.run {
            Phase::Moving(job)
        } else if let Some(ended) = &self.ended {
            Phase::Ended(ended)
        } else if self.just_moved() {
            Phase::Moved
        } else if self.checking.is_some() || self.waiting.is_some() {
            Phase::Checking(self.checking.as_ref())
        } else if let Some(checked) = &self.result {
            if self.asking { Phase::Asking(checked) } else { Phase::Planned(checked) }
        } else if self.failed.is_some() {
            Phase::Failed
        } else {
            Phase::Choosing
        }
    }

    /// Recoge el resultado aunque se esté viendo otra página.
    pub fn poll(&mut self) {
        self.poll_run();
    }

    /// Acabó bien y se pidió apagar la PC. Se dice una vez.
    pub fn take_off_due(&mut self) -> bool {
        std::mem::take(&mut self.off_due)
    }

    pub fn progress(&self) -> Option<Progress> {
        self.run.as_ref().map(|job| Progress::of(job.watch.copied.load(Ordering::Relaxed), job.total()))
    }

    pub fn is_running(&self) -> bool {
        self.run.is_some()
    }

    /// Al cambiar de idioma: quita mensajes y el plan ya escritos en el anterior (se vuelve
    /// a revisar solo).
    pub fn forget_texts(&mut self) {
        self.notes.clear();
        self.result = None;
        self.checking = None;
        self.asking = false;
        self.stopped = None;
    }

    /// Deja apuntado lo elegido para la ventana que se va a abrir, o lo quita.
    fn hand_over(&self, inputs: &Inputs, all: bool) -> std::io::Result<()> {
        let missing = || std::io::Error::other(t("no hay carpeta de datos", "there is no data folder"));
        let file = self.pending.as_deref().ok_or_else(missing)?;
        batch::hand_over(file, inputs.kind, if all { &inputs.trips } else { &[] })
    }

    /// Dónde apuntar lo que falta por mover. Si la última vez se quedó algo, se recupera.
    pub fn remember_in(&mut self, file: Option<PathBuf>) {
        self.pending = file;
        if self.is_running() || self.many() || !self.source.is_empty() {
            return;
        }
        let Some(batch::Left { kind, trips, handed }) = self.pending.as_deref().and_then(batch::take_pending) else { return };
        self.kind = kind;
        self.restored = !handed;
        if let [one] = &trips[..] {
            (self.source, self.dest) = (one.source.display().to_string(), one.dest.display().to_string());
            return;
        }
        let place = base(&trips[0]).map(Path::to_path_buf).unwrap_or_default();
        self.place = place.display().to_string();
        for trip in &trips {
            let folder = base(trip).filter(|p| *p != place).map(Path::to_path_buf);
            let mut item = Item { name: name_of(&trip.dest), ..Item::new(&trip.source) };
            match trip.dest.parent().filter(|_| trip.master) {
                None => item.folder = folder,
                Some(home) => {
                    let same = |m: &&Master| m.path(&place) == home;
                    let old = batch::masters(&self.list).into_iter().find(same).cloned();
                    item.master = Some(old.unwrap_or_else(|| Master { folder, ..batch::existing_master(&self.list, home) }));
                }
            }
            self.list.push(item);
        }
    }

    /// La carpeta maestra que se ve en ese punto, para soltar algo dentro.
    pub fn master_at(&self, at: egui::Pos2) -> Option<(egui::Rect, String)> {
        self.list_ui.zone(at).filter(|_| self.many()).map(|(rect, m)| (*rect, m.name.clone()))
    }

    /// Carpetas soltadas desde el Explorador: encima de una maestra, van dentro.
    pub fn drop_sources(&mut self, paths: &[PathBuf], at: Option<egui::Pos2>) {
        let id = at.filter(|_| self.many()).and_then(|at| self.list_ui.zone(at)).map(|z| z.1.id);
        self.add_sources(paths);
        // Con sus datos de ahora: los de la zona llevan el nombre ya resuelto.
        let master = batch::masters(&self.list).into_iter().find(|m| Some(m.id) == id).cloned();
        if let Some(master) = master {
            let dirs: Vec<PathBuf> = paths.iter().filter(|p| p.is_dir()).cloned().collect();
            folder_list::add_to_master(&mut self.list, &dirs, &master);
            self.list_ui.open_master(master.id);
        }
    }

    /// Añade carpetas a lo que se va a mover. Con dos o más se forma la lista.
    pub fn add_sources(&mut self, paths: &[PathBuf]) {
        if self.is_running() {
            return;
        }
        self.next_round();
        self.notes.clear();
        let (dirs, other): (Vec<_>, Vec<_>) = paths.iter().partition(|p| p.is_dir());
        if let Some(title) = not_folders(&other) {
            self.notes.push(Note::new(Tone::Care, title, t("PathShift mueve carpetas enteras, no archivos sueltos.", "PathShift moves whole folders, not loose files.")));
        }
        if self.many() {
            for dir in dirs {
                batch::add(&mut self.list, dir);
            }
            return;
        }
        let mut all = Vec::new();
        let typed = PathBuf::from(preflight::clean_path(&self.source));
        if typed.is_dir() {
            batch::add(&mut all, &typed);
        }
        for dir in dirs {
            batch::add(&mut all, dir);
        }
        match &all[..] {
            [] => {}
            [one] => self.source = one.source.display().to_string(),
            _ => self.make_list(all),
        }
    }

    /// De una carpeta a varias: se guardan donde iba la primera, que conserva su nombre.
    fn make_list(&mut self, mut all: Vec<Item>) {
        let source = PathBuf::from(preflight::clean_path(&self.source));
        let dest = preflight::clean_path(&self.dest);
        let root = if source.file_name().is_none() || dest.is_empty() {
            self.chosen_root.clone().or_else(|| (!dest.is_empty()).then(|| dest.into()))
        } else {
            let dest = preflight::dest_in_folder(&source, Path::new(dest));
            if let Some(first) = all.first_mut().filter(|f| f.source == source) {
                first.name = name_of(&dest).filter(|n| *n != first.label());
            }
            dest.parent().map(Path::to_path_buf)
        };
        // La primera ya iba a una maestra: las demás, a su lado y no dentro.
        let root = match root {
            Some(home) if self.known.is_master(&home) => {
                if let Some(first) = all.first_mut().filter(|f| f.source == source) {
                    first.master = Some(Master { folder: None, ..batch::existing_master(&[], &home) });
                }
                home.parent().map(Path::to_path_buf)
            }
            root => root,
        };
        self.place = root.map_or_else(String::new, |r| r.display().to_string());
        self.list = all;
        self.source.clear();
        self.dest.clear();
        self.suggested = None;
    }

    /// Si en la lista solo queda una, vuelve la página de una carpeta, con el sitio de esa.
    fn settle(&mut self) {
        match &self.list[..] {
            [] => self.start_over(),
            [one] => {
                let own = one.master.as_ref().map_or(&one.folder, |m| &m.folder);
                let root = own.clone().or_else(|| (!self.place.trim().is_empty()).then(|| preflight::clean_path(&self.place).into()));
                self.source = one.source.display().to_string();
                self.dest.clear();
                self.suggested = None;
                if let Some(root) = root {
                    let dest = batch::targets(&self.list, &root).remove(0);
                    self.dest = dest.display().to_string();
                    // Con otro nombre es como si se hubiera escrito a mano.
                    self.suggested = (dest == join_name(&root, &one.source)).then(|| self.dest.clone());
                    self.chosen_root = Some(root);
                }
                self.list.clear();
                self.list_ui = ListUi::default();
            }
            _ => {}
        }
    }

    /// Tras mover, lo siguiente empieza sin lo que ya se movió.
    fn next_round(&mut self) {
        if let Some(ended) = self.ended.take() {
            // Lo que falte va a las mismas maestras.
            let targets = self.aims.update(&self.list, preflight::clean_path(&self.place)).to_vec();
            batch::fix_masters(&mut self.list, &targets);
            self.list.retain(|i| !ended.moved(&i.source));
            self.result = None;
            self.settle();
        } else if self.just_moved() {
            self.start_over();
        }
    }

    /// Elige en el buscador de Windows, donde se pueden marcar varias. `near`: dónde se abre.
    fn pick_more(&mut self, near: &str) {
        let picked = pick_folders(t("Carpetas a mover (puedes marcar varias)", "Folders to move (you can select several)"), near);
        self.add_sources(&picked);
    }

    /// «Examinar» en «Desde»: cambia la carpeta en vez de añadir.
    fn pick_source(&mut self) {
        let picked = pick_folders(t("Carpeta a mover (puedes marcar varias)", "Folder to move (you can select several)"), &self.source);
        match &picked[..] {
            [] => {}
            [one] => self.source = one.display().to_string(),
            _ => {
                self.source.clear();
                self.add_sources(&picked);
            }
        }
    }

    /// Elige la carpeta donde guardar; con una sola, le añade su nombre.
    fn pick_dest(&mut self) {
        let title = t("¿En qué carpeta guardar los datos?", "Which folder should hold the data?");
        let near = if self.many() { &self.place } else { &self.dest };
        if let Some(parent) = pick_folder(title, near) {
            self.remember_place(&parent);
            self.save_in(parent);
        }
    }

    /// Lo deja como atajo temporal. El más antiguo cede su sitio.
    fn remember_place(&mut self, place: &Path) {
        if place.is_absolute() && !self.temp.iter().any(|s| same_path(&s.path, place)) {
            self.temp.push(Shortcut::new(place.to_path_buf()));
            let extra = self.temp.len().saturating_sub(TEMP);
            self.temp.drain(..extra);
        }
    }

    /// Solo cuenta mientras se ve lo que se movió. Devuelve si es así.
    pub fn set_freeing(&mut self, freeing: Option<Freeing>) -> bool {
        let shown = matches!(self.phase(), Phase::Moved | Phase::Ended(_));
        self.freeing = freeing.filter(|_| shown);
        shown
    }

    /// Los atajos temporales, sin los que ya están entre los del usuario.
    pub fn temp_shortcuts(&mut self, own: &[Shortcut]) -> Vec<Shortcut> {
        self.temp.retain(|s| !own.iter().any(|o| same_path(&o.path, &s.path)));
        self.temp.clone()
    }

    pub fn set_temp_shortcuts(&mut self, temp: Vec<Shortcut>) {
        self.temp = temp;
    }

    /// Guardar dentro de `root`, con el nombre de lo que se mueva.
    fn save_in(&mut self, root: PathBuf) {
        if self.many() {
            self.place = root.display().to_string();
            return;
        }
        let source = Path::new(preflight::clean_path(&self.source));
        self.dest = join_name(&root, source).display().to_string();
        self.suggested = Some(self.dest.clone());
        self.chosen_root = Some(root);
    }

    /// Atajo: en «Desde» se eligen carpetas de dentro; en «Hacia», se guarda ahí.
    pub fn use_shortcut(&mut self, side: Side, path: &Path) {
        match side {
            Side::From => self.pick_more(&path.display().to_string()),
            Side::To => {
                self.next_round();
                self.save_in(path.to_path_buf());
            }
        }
    }

    /// Lo que cambiará el espacio de los discos, por carpeta.
    pub fn forecast(&self) -> Vec<SpaceForecast> {
        let plans = self.result.iter().flat_map(|c| &c.plans);
        plans.filter(|p| !self.many() || p.can_execute()).filter_map(|p| p.space.clone()).collect()
    }

    /// ¿La carpeta del campo es la que se acaba de mover y sigue siendo un enlace?
    fn just_moved(&self) -> bool {
        let source = preflight::clean_path(&self.source);
        self.run.is_none() && self.moved.as_deref() == Some(source) && std::fs::read_link(source).is_ok()
    }

    /// Al cambiar de carpeta tras mover una: se sigue guardando en el mismo sitio, junto a
    /// la anterior. Si no, el destino viejo (que ya existe) se tomaría como sitio donde guardar.
    fn keep_place(&mut self) {
        if self.last_trip.as_ref().is_none_or(|l| preflight::clean_path(&self.source) == l.source) {
            return;
        }
        if let Some(last) = self.last_trip.take().filter(|l| l.dest == self.dest) {
            self.chosen_root = Some(last.root);
            self.suggested = Some(last.dest);
        }
    }

    /// «Mover otra carpeta»: deja la página como al abrir, en el mismo sitio.
    fn start_over(&mut self) {
        let place = preflight::clean_path(&self.place);
        if !place.is_empty() {
            self.chosen_root = Some(place.into());
        }
        self.place.clear();
        self.list.clear();
        self.list_ui = ListUi::default();
        self.ended = None;
        self.source.clear();
        self.keep_place();
        self.dest.clear();
        self.suggested = None;
        self.moved = None;
        self.failed = None;
        self.restored = false;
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
        if self.many() {
            return;
        }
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

    /// Qué se movería ahora mismo. Vacío si falta elegir algo.
    fn inputs(&mut self, cfg: &Settings) -> Inputs {
        let trips = if self.many() {
            let place = preflight::clean_path(&self.place);
            let nowhere = place.is_empty() && self.list.iter().any(|i| i.master.as_ref().map_or(&i.folder, |m| &m.folder).is_none());
            let targets = self.aims.update(&self.list, place);
            let known = &self.known;
            let trips = self.list.iter().zip(targets).map(|(i, dest)| {
                let master = i.master.is_some() || dest.parent().is_some_and(|p| known.is_master(p));
                Trip { source: i.source.clone(), dest: dest.clone(), master }
            });
            if nowhere { Vec::new() } else { trips.collect() }
        } else {
            let (source, dest) = (preflight::clean_path(&self.source), preflight::clean_path(&self.dest));
            if source.is_empty() || dest.is_empty() {
                Vec::new()
            } else {
                let dest = self.preview.update(source, dest).to_path_buf();
                let master = dest.parent().is_some_and(|p| self.known.is_master(p));
                vec![Trip { source: source.into(), dest, master }]
            }
        };
        Inputs { trips, kind: self.kind, opts: cfg.preflight(), data: self.known.data.clone() }
    }

    /// Revisa solo, un momento después de cada cambio. Lo que cambie anula lo revisado.
    fn keep_checked(&mut self, ctx: &egui::Context, inputs: &Inputs) {
        if self.result.as_ref().is_some_and(|c| c.inputs != *inputs) {
            self.result = None;
        }
        if self.checking.as_ref().is_some_and(|c| c.inputs != *inputs) {
            self.checking = None;
        }
        if self.failed.as_ref().is_some_and(|i| i != inputs) {
            self.failed = None;
            self.notes.clear();
        }
        if self.result.is_none() && self.checking.is_none() {
            self.unblock.forget();
        }
        self.asking &= self.result.is_some();
        // Se cerró lo que estorbaba: se revisa otra vez.
        if let Some(checked) = self.result.as_ref().filter(|_| !self.asking && self.run.is_none()) {
            if self.unblock.cleared(ctx, &checked.plans) {
                self.check_now(ctx, inputs);
            }
        }
        let settled = self.run.is_some() || self.ended.is_some() || self.result.is_some() || self.checking.is_some() || self.failed.is_some();
        if settled || inputs.trips.is_empty() || self.just_moved() {
            self.waiting = None;
            return;
        }
        match &self.waiting {
            Some((i, since)) if i == inputs => {
                let left = PAUSE.saturating_sub(since.elapsed());
                if left.is_zero() {
                    self.check_now(ctx, inputs);
                } else {
                    ctx.request_repaint_after(left);
                }
            }
            _ => {
                self.waiting = Some((inputs.clone(), Instant::now()));
                ctx.request_repaint_after(PAUSE);
            }
        }
    }

    fn check_now(&mut self, ctx: &egui::Context, inputs: &Inputs) {
        self.waiting = None;
        self.result = None;
        self.failed = None;
        self.asking = false;
        self.checking = Some(CheckJob::start(ctx, inputs.clone()));
    }

    /// «Volver a revisar»: mira otra vez también qué nombres están libres.
    pub fn check_again(&mut self) {
        self.notes.clear();
        self.failed = None;
        self.result = None;
        self.aims = Aims::default();
        self.preview = DestPreview::default();
    }

    fn poll_check(&mut self) {
        let Some(job) = &self.checking else { return };
        match job.rx.try_recv() {
            Ok(checked) => {
                self.checking = None;
                for (trip, plan) in checked.trips.iter().zip(&checked.plans) {
                    if let Some(scan) = &plan.scan {
                        self.sizes.insert(trip.source.clone(), scan.bytes);
                    }
                }
                self.result = Some(checked);
            }
            Err(mpsc::TryRecvError::Empty) => {}
            Err(mpsc::TryRecvError::Disconnected) => self.checking = None,
        }
    }

    /// Mueve lo que esté listo. En «un clic» no espera a la revisión: el motor la repite.
    fn start(&mut self, ctx: &egui::Context, journal: &SharedJournal, inputs: &Inputs) {
        let mut cargo = Vec::new();
        if let Some(checked) = &self.result {
            for (trip, plan) in checked.trips.iter().zip(&checked.plans) {
                if let Some(spec) = plan.spec.as_ref().filter(|_| plan.can_execute()) {
                    let bytes = plan.scan.as_ref().map_or(0, |s| s.bytes);
                    cargo.push(Cargo { trip: trip.clone(), bytes: if spec.same_volume { 0 } else { bytes }, same_volume: spec.same_volume, steps: plan.steps.clone() });
                }
            }
        }
        if cargo.is_empty() && !self.many() {
            cargo.extend(resolved(&inputs.trips).into_iter().map(|trip| Cargo { trip, bytes: 0, same_volume: false, steps: Vec::new() }));
        }
        if cargo.is_empty() {
            return;
        }
        for place in cargo.iter().filter_map(|c| base(&c.trip)) {
            self.remember_place(place);
        }
        (self.checking, self.waiting, self.result) = (None, None, None);
        self.asking = false;
        self.restored = false;
        self.notes.clear();
        self.run = Some(RunJob::start(ctx, journal.clone(), cargo, inputs, self.pending.clone()));
    }

    fn poll_run(&mut self) {
        let Some(job) = &mut self.run else { return };
        loop {
            match job.rx.try_recv() {
                Ok(Event::Start(n)) => job.at = n,
                Ok(Event::Done(n, end)) => job.ends[n] = Some(end),
                Err(mpsc::TryRecvError::Empty) => return,
                Err(mpsc::TryRecvError::Disconnected) => break,
            }
        }
        let Some(mut job) = self.run.take() else { return };
        job.ends[job.at].get_or_insert_with(|| {
            Err(MoveError::Journal(std::io::Error::other(t("el proceso de copia se detuvo inesperadamente", "the copy process stopped unexpectedly"))))
        });
        let stopped = job.steps();
        let stopped = Some((stopped.0.to_vec(), stopped.1)).filter(|(steps, at)| *at < steps.len() && job.kind.load(Ordering::Relaxed) != NOT_STARTED);
        // Si algo falló o se canceló, se queda encendida: hay algo que leer.
        self.off_due = job.off.get() && job.ends.iter().all(|e| matches!(e, Some(Ok(_))));
        let ends: Vec<_> = job.cargo.into_iter().map(|c| c.trip.source).zip(job.ends).collect();
        if self.many() {
            self.ended = Some(Ended { ends, permanent: job.inputs.opts.permanent });
            return;
        }
        match ends.into_iter().next().and_then(|e| e.1) {
            Some(Ok((op, not_released))) => {
                let source = preflight::clean_path(&self.source).to_owned();
                // La siguiente va al lado, también si esta se guardó en una maestra.
                let root = op.master().unwrap_or(&op.dest).parent().map(Path::to_path_buf).unwrap_or_default();
                self.last_trip = Some(LastTrip { source: source.clone(), dest: self.dest.clone(), root });
                self.moved = Some(source);
                self.moved_op = Some(op.clone());
                self.notes = moved_notes(&op, not_released, job.inputs.opts.permanent);
            }
            Some(Err(MoveError::Cancelled)) => {
                let detail = tr!("{} sigue en su sitio. Se borró la copia a medias.", "{} is still in its place. The unfinished copy was deleted.", name_of(Path::new(preflight::clean_path(&self.source))).unwrap_or_default());
                self.notes = vec![Note::new(Tone::Good, t("No se movió nada", "Nothing was moved"), detail)];
                self.failed = Some(job.inputs);
                (self.cancelled, self.stopped) = (true, None);
            }
            Some(Err(e)) => {
                self.cancelled = false;
                let text = e.to_string();
                let (title, detail) = first_sentence(&text);
                self.notes = vec![Note::new(Tone::Bad, title, detail)];
                self.failed = Some(job.inputs);
                self.stopped = stopped;
            }
            None => {}
        }
    }

    /// Lo que enseña la fila de cada carpeta.
    fn rows(&self) -> Vec<Row> {
        let mark = |n: usize, source: &Path| {
            if let Some(job) = &self.run {
                return job.cargo.iter().position(|c| c.trip.source == source).map_or(Mark::Ready, |k| job.mark(k));
            }
            if let Some(ended) = &self.ended {
                return match ended.ends.iter().find(|e| e.0 == source).and_then(|e| e.1.as_ref()) {
                    Some(end) => end_mark(end),
                    None => Mark::Failed(t("Se quedó en su sitio", "It stayed where it was").to_owned()),
                };
            }
            let plan = self.result.as_ref().and_then(|c| c.plans.get(n));
            let why = plan.and_then(|p| p.checks.iter().find(|c| c.level == Level::Block));
            why.map_or(Mark::Ready, |c| Mark::Bad(first_sentence(&c.msg).0.to_owned()))
        };
        self.list.iter().enumerate().map(|(n, i)| Row { size: self.sizes.get(&i.source).copied(), mark: mark(n, &i.source) }).collect()
    }
}

/// Lo que se cuenta tras mover una.
fn moved_notes(op: &Operation, not_released: Option<String>, permanent: bool) -> Vec<Note> {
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
        t("El original se borró. La única copia es la del destino.", "The original was deleted. The only copy is at the destination.")
    } else {
        t(
            "El original está en la Papelera. El espacio se recupera al vaciarla.",
            "The original is in the Recycle Bin. You get the space back once you empty it.",
        )
    };
    Note::new(Tone::Care, t("Sin respaldo", "No backup"), detail)
}

/// ¿Sigue el original apartado, ocupando espacio?
fn has_backup(op: &Operation) -> bool {
    !op.same_volume && !op.space_released && with_suffix(&op.source, BACKUP_SUFFIX).is_dir()
}

/// «Liberar 1.2 GB». Después, el avance y cómo quedó, sin salir de la página.
fn free_button(ui: &mut egui::Ui, ops: &[&Operation], freeing: Option<&Freeing>) -> Option<Wish> {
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

/// `carpeta\nombre de source` (o solo la carpeta si aún no se eligió qué mover).
fn join_name(root: &Path, source: &Path) -> PathBuf {
    source.file_name().map_or_else(|| root.to_path_buf(), |name| root.join(name))
}

#[derive(Clone, PartialEq)]
struct Inputs {
    trips: Vec<Trip>,
    kind: LinkKind,
    /// Opciones del modo experto (si cambian, la revisión ya no vale).
    opts: preflight::Options,
    /// Datos de otros enlaces, para no guardar nada dentro.
    data: Vec<PathBuf>,
}

/// Con las rutas de red ya preguntadas: si allí ya hay una carpeta, se guarda dentro. (Las
/// que tienen letra se miran antes, al enseñarlas.)
fn resolved(trips: &[Trip]) -> Vec<Trip> {
    let resolve = |trip: &Trip| match volume::drive_root(&trip.dest) {
        Some(_) => trip.clone(),
        None => Trip { dest: preflight::dest_in_folder(&trip.source, &trip.dest), ..trip.clone() },
    };
    trips.iter().map(resolve).collect()
}

/// Lo revisado y con qué datos.
struct Checked {
    inputs: Inputs,
    trips: Vec<Trip>,
    /// Uno por carpeta, en el mismo orden.
    plans: Vec<Plan>,
}

impl Checked {
    /// Carpetas que se pueden mover.
    fn ready(&self) -> impl Iterator<Item = (&Trip, &Plan)> {
        self.trips.iter().zip(&self.plans).filter(|(_, p)| p.can_execute())
    }

    fn blocked(&self) -> impl Iterator<Item = (&Trip, &Plan)> {
        self.trips.iter().zip(&self.plans).filter(|(_, p)| !p.can_execute())
    }
}

/// Revisión corriendo en segundo plano (analizar carpetas grandes tarda). Al soltarla, para.
struct CheckJob {
    inputs: Inputs,
    rx: mpsc::Receiver<Checked>,
    progress: Arc<AtomicU64>,
    stop: Arc<AtomicBool>,
}

impl CheckJob {
    fn start(ctx: &egui::Context, inputs: Inputs) -> Self {
        let (tx, rx) = mpsc::channel();
        let (progress, stop) = (Arc::new(AtomicU64::new(0)), Arc::new(AtomicBool::new(false)));
        let (counter, halt, ctx, i) = (progress.clone(), stop.clone(), ctx.clone(), inputs.clone());
        std::thread::spawn(move || {
            let trips = resolved(&i.trips);
            let plans = batch::check(&trips, &i.data, i.kind, i.opts, &counter, &halt);
            let _ = tx.send(Checked { inputs: i, trips, plans });
            ctx.request_repaint();
        });
        Self { inputs, rx, progress, stop }
    }
}

impl Drop for CheckJob {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// Una carpeta en marcha. `bytes`: lo que se va a copiar.
struct Cargo {
    trip: Trip,
    bytes: u64,
    same_volume: bool,
    /// Lo que se dijo que se haría. Vacío si se movió sin esperar a la revisión.
    steps: Vec<Step>,
}

/// Paso que no es del motor de mover: quitar el respaldo.
const STEP_CLEANING: u8 = 5;

/// Todavía no empezó ningún `StepKind`: el motor está comprobando.
const NOT_STARTED: u8 = u8::MAX;

/// Movimiento en curso, de una o de varias.
struct RunJob {
    inputs: Inputs,
    rx: mpsc::Receiver<Event>,
    watch: Arc<Watch>,
    /// Paso actual (`step_of`).
    step: Arc<AtomicU8>,
    /// El `StepKind` en marcha, o el que falló.
    kind: Arc<AtomicU8>,
    cargo: Vec<Cargo>,
    /// La que se está moviendo.
    at: usize,
    ends: Vec<Option<Finished>>,
    rate: RefCell<Rate>,
    /// Apagar la PC cuando acaben todas.
    off: Cell<bool>,
    /// Se está preguntando si se cancela. La copia sigue mientras tanto.
    asking: bool,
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
    fn start(ctx: &egui::Context, journal: SharedJournal, cargo: Vec<Cargo>, inputs: &Inputs, pending: Option<PathBuf>) -> Self {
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
    fn can_cancel(&self) -> bool {
        matches!(self.step(), 1 | 2) && self.watch.cancel.open()
    }

    fn cancelling(&self) -> bool {
        self.watch.cancel.asked()
    }

    /// La copia ya está bien: falta un momento.
    fn nearly(&self) -> bool {
        !self.cargo[self.at].same_volume && (self.step() == 4 || self.step() == 2 && !self.can_cancel() && !self.cancelling())
    }

    fn total(&self) -> u64 {
        self.cargo.iter().map(|c| c.bytes).sum()
    }

    /// Los pasos de la que se está moviendo y cuál va.
    fn steps(&self) -> (&[Step], usize) {
        let steps = &self.cargo[self.at].steps;
        let kind = StepKind::ALL.get(usize::from(self.kind.load(Ordering::Relaxed))).copied().unwrap_or(StepKind::Folder);
        // Los que este movimiento no lleva se saltan.
        (steps, steps.iter().position(|s| s.kind >= kind).unwrap_or(steps.len()))
    }

    fn step(&self) -> u8 {
        self.step.load(Ordering::Relaxed)
    }

    /// Cuánto lleva la copia de todas (0.0 a 1.0), si se sabe.
    fn part(&self) -> Option<f32> {
        let total = self.total();
        let copying = self.step() == 1 || self.cargo.len() > 1;
        (copying && total > 0).then(|| (self.watch.copied.load(Ordering::Relaxed) as f32 / total as f32).min(1.0))
    }

    /// Cuánto lleva la carpeta en curso.
    fn part_now(&self) -> Option<f32> {
        let bytes = self.cargo[self.at].bytes;
        let before: u64 = self.cargo[..self.at].iter().map(|c| c.bytes).sum();
        let copied = self.watch.copied.load(Ordering::Relaxed).saturating_sub(before);
        (self.step() == 1 && bytes > 0).then(|| (copied as f32 / bytes as f32).min(1.0))
    }

    fn mark(&self, n: usize) -> Mark {
        match &self.ends[n] {
            Some(end) => end_mark(end),
            None if n == self.at => Mark::Going(step_name(self.step()), self.part_now()),
            None => Mark::Waiting,
        }
    }

    fn stopping(&self) -> bool {
        self.watch.stop.load(Ordering::Relaxed)
    }
}

fn end_mark(end: &Finished) -> Mark {
    match end {
        Ok(_) => Mark::Done(t("Movida", "Moved")),
        Err(MoveError::Cancelled) => Mark::Failed(t("Cancelada: sigue en su sitio", "Cancelled: still in its place").to_owned()),
        Err(e) => Mark::Failed(e.to_string()),
    }
}

/// Cómo acabó una lista: cada carpeta y, si le llegó el turno, qué pasó.
struct Ended {
    ends: Vec<(PathBuf, Option<Finished>)>,
    permanent: bool,
}

impl Ended {
    fn cancelled(&self) -> bool {
        self.ends.iter().any(|(_, end)| matches!(end, Some(Err(MoveError::Cancelled))))
    }

    fn failures(&self) -> Vec<String> {
        self.ends.iter().filter_map(|(_, end)| end.as_ref()?.as_ref().err()).filter(|e| !matches!(e, MoveError::Cancelled)).map(ToString::to_string).collect()
    }

    fn moved(&self, source: &Path) -> bool {
        self.ends.iter().any(|(s, end)| s == source && matches!(end, Some(Ok(_))))
    }

    fn done(&self) -> impl Iterator<Item = &(Operation, Option<String>)> {
        self.ends.iter().filter_map(|(_, end)| end.as_ref()?.as_ref().ok())
    }
}

/// Lo que se puede pulsar en el recuadro.
#[derive(Clone, Copy)]
enum Action {
    CheckAgain,
    Move,
    /// Responder a la pregunta.
    Yes,
    No,
    Stop,
    /// Preguntar si se cancela la copia, seguir con ella o cancelarla.
    AskCancel,
    KeepCopying,
    Cancel,
    Another,
    Retry,
    SeeLinks,
}

/// Lo que se puede pulsar dentro de lo que cuenta el recuadro.
enum Wish {
    /// Guardar con este otro nombre.
    Dest(PathBuf),
    Unblock(Want),
    /// Liberar los respaldos de estas operaciones.
    Free(Vec<u64>),
}

/// Lo que se le pide a «Mis enlaces».
pub enum ToLinks {
    /// Ir a verlos.
    See,
    /// Preguntar, sin salir de aquí, si se liberan estas operaciones.
    Free(Vec<u64>),
}

/// Devuelve si se pidió algo de «Mis enlaces».
pub fn show(ui: &mut egui::Ui, st: &mut MoveState, journal: Option<&SharedJournal>, cfg: &Settings, disks: &[Disk]) -> Option<ToLinks> {
    st.notes.retain(|n| n.about.as_ref().is_none_or(|p| p.is_dir()));
    if let Some(j) = journal.filter(|_| !st.is_running()).and_then(|j| j.try_lock().ok()) {
        st.known = Known::of(&j);
    }
    let mut change = None;
    let (inputs, action) = guide::show(
        ui,
        st,
        |ui, st| choices(ui, st, cfg, disks),
        |st, inputs| now(st, inputs, journal.is_some(), cfg),
        |ui, st, inputs| change = body(ui, st, inputs, cfg, disks),
    );
    match st.unblock.answer() {
        Some(true) => super::tray::quit(ui.ctx()),
        // La lista ya no la va a recoger nadie.
        Some(false) => _ = st.hand_over(&inputs, false),
        None => {}
    }
    match change {
        // «Usar «X (2)»» cambia la nueva ubicación; se vuelve a revisar solo.
        Some(Wish::Dest(free)) => {
            st.dest = free.display().to_string();
            return None;
        }
        Some(Wish::Unblock(want)) => {
            let mut unblock = std::mem::take(&mut st.unblock);
            unblock.act(ui.ctx(), want, || st.hand_over(&inputs, true));
            st.unblock = unblock;
            return None;
        }
        Some(Wish::Free(ids)) => return Some(ToLinks::Free(ids)),
        None if st.unblock.waiting() => return None,
        None => {}
    }
    match (action, journal) {
        (Some(Action::CheckAgain), _) => st.check_again(),
        (Some(Action::Move), Some(journal)) if cfg.expert => st.start(ui.ctx(), journal, &inputs),
        (Some(Action::Move), _) => st.asking = true,
        (Some(Action::Yes), Some(journal)) => st.start(ui.ctx(), journal, &inputs),
        (Some(Action::No), _) => st.asking = false,
        (Some(Action::Stop), _) => {
            if let Some(job) = &st.run {
                job.watch.stop.store(true, Ordering::Relaxed);
            }
        }
        (Some(a @ (Action::AskCancel | Action::KeepCopying | Action::Cancel)), _) => {
            if let Some(job) = &mut st.run {
                job.asking = matches!(a, Action::AskCancel);
                if matches!(a, Action::Cancel) {
                    // Si justo ahora ya no se puede, termina bien y lo dice.
                    job.watch.cancel.ask();
                }
            }
        }
        (Some(Action::Another), _) => st.start_over(),
        (Some(Action::Retry), _) => st.next_round(),
        (Some(Action::SeeLinks), _) => return Some(ToLinks::See),
        (Some(Action::Yes), None) | (None, _) => {}
    }
    None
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
                "Abierto como administrador: Windows no deja arrastrar carpetas aquí; usa «Agregar».",
                "Running as administrator: Windows does not allow dragging folders here; use «Add».",
            ),
        );
        ui.add_space(8.0);
    }

    st.poll_check();
    st.poll_run();
    let editable = st.run.is_none();
    ui.add_enabled_ui(editable, |ui| {
        if st.many() {
            list_boxes(ui, st, cfg, disks);
        } else {
            one_box(ui, st, disks);
        }
        ui.add_space(theme::GAP);
        move_visual::kind_card(ui, &mut st.kind, |_| true);
        symlink_hint(ui, st.kind);
    });

    if editable {
        st.keep_place();
        st.suggest_dest(cfg);
    }
    // Se eligió otra carpeta (o el enlace ya no está): lo contado era de la anterior.
    if st.run.is_none() && st.moved.is_some() && !st.just_moved() {
        st.moved = None;
        st.notes.clear();
    }
    let inputs = st.inputs(cfg);
    st.keep_checked(ui.ctx(), &inputs);
    inputs
}

fn arrow(st: &MoveState) -> move_visual::Trip {
    match &st.run {
        Some(job) => move_visual::Trip::Going(step_name(job.step()), job.part()),
        None if st.just_moved() || st.ended.as_ref().is_some_and(|e| e.done().count() == e.ends.len()) => move_visual::Trip::Done,
        None => move_visual::Trip::Idle,
    }
}

/// Los dos recuadros con una sola carpeta.
fn one_box(ui: &mut egui::Ui, st: &mut MoveState, disks: &[Disk]) {
    let trip = arrow(st);
    let scan = st.result.as_ref().and_then(|c| c.plans.first()?.scan.as_ref());
    let clicked = move_visual::show(ui, &mut st.source, &mut st.dest, &mut st.preview, scan, disks, trip);
    if clicked.browse_source {
        st.pick_source();
    }
    if clicked.add {
        st.pick_more(&st.source.clone());
    }
    if clicked.browse_dest {
        st.pick_dest();
    }
    drop_shortcuts(st, clicked.dropped_from, clicked.dropped_to);
}

fn drop_shortcuts(st: &mut MoveState, from: Option<PathBuf>, to: Option<PathBuf>) {
    for (side, dir) in [(Side::From, from), (Side::To, to)] {
        if let Some(dir) = dir {
            st.use_shortcut(side, &dir);
        }
    }
}

/// Los dos recuadros con una lista.
fn list_boxes(ui: &mut egui::Ui, st: &mut MoveState, cfg: &Settings, disks: &[Disk]) {
    let trip = arrow(st);
    let place = PathBuf::from(preflight::clean_path(&st.place));
    let targets = st.aims.update(&st.list, preflight::clean_path(&st.place)).to_vec();
    let rows = st.rows();
    // Al terminar la lista queda para leerla; al agregar o reintentar se sigue con lo que falte.
    let editable = st.run.is_none() && st.ended.is_none();
    let known: Vec<u64> = rows.iter().filter_map(|r| r.size).collect();
    // A la que no se puede mover quizá ni se le mira el tamaño: no hay nada más que esperar.
    let measured = known.len() == rows.len() || (st.result.is_some() && !known.is_empty());
    let total = if measured {
        tr!("{} en total", "{} in total", human_bytes(known.iter().sum()))
    } else {
        t("Midiendo…", "Measuring…").to_owned()
    };
    let places = Places { shortcuts: &cfg.shortcuts_to, temp: &st.temp, disks, grid: cfg.interface.shortcuts_grid, common: &place, space: true, known: Some(&st.known) };
    let free_from = {
        let from = st.list.first().map(|i| preflight::drive_label(&i.source));
        let same = st.list.iter().all(|i| Some(preflight::drive_label(&i.source)) == from);
        // Si es también el de destino, ya lo dice «Hacia».
        let same = same && from.as_deref() != Some(&preflight::drive_label(&place));
        st.list.first().filter(|_| same).map_or_else(String::new, |i| free_on(disks, &i.source))
    };
    let own = |list: &[Item]| list.iter().map(|i| i.folder.clone()).collect::<Vec<_>>();
    let before = own(&st.list);
    let (mut add, mut browse) = (false, false);
    let (list, list_ui, typed) = (&mut st.list, &mut st.list_ui, &mut st.place);
    let (top, bottom) = move_visual::pair(
        ui,
        trip,
        |ui| {
            let name = Some(count(list.len() as u64, t("carpeta", "folder"), t("carpetas", "folders")));
            add = Head { role: t("Desde", "From"), side: &free_from, glyph: icon::FOLDERS, name, empty: "", detail: &total, add: true }.show(ui);
            motion::swap(ui, "from", 2, |ui| folder_list::show(ui, list_ui, list, &targets, &rows, &places, editable));
        },
        |ui| {
            let name = name_of(&place).or_else(|| (!place.as_os_str().is_empty()).then(|| place.display().to_string()));
            let detail = t("Pulsa una carpeta de la lista para mandarla a otro sitio", "Press a folder on the list to send it somewhere else");
            Head { role: t("Hacia", "To"), side: &free_on(disks, &place), glyph: icon::FOLDER_PLUS, name, empty: t("Elige dónde guardarlas", "Choose where to keep them"), detail, add: false }.show(ui);
            browse = move_visual::path_field(ui, typed, r"D:\AppData");
        },
    );
    // El sitio que se acaba de elegir para una de ellas.
    for place in own(&st.list).into_iter().flatten().filter(|p| !before.iter().flatten().any(|b| b == p)) {
        st.remember_place(&place);
    }
    if add {
        let near = st.list.last().map_or_else(String::new, |i| i.source.display().to_string());
        st.pick_more(&near);
    }
    if browse {
        st.pick_dest();
    }
    let (from, to) = (drop_on(ui, top, Side::From), drop_on(ui, bottom, Side::To));
    drop_shortcuts(st, from, to);
    if st.many() && st.list.len() < 2 {
        st.settle();
    }
}

/// Título, resumen y botones de cada momento.
fn now(st: &MoveState, inputs: &Inputs, journal: bool, cfg: &Settings) -> Now<Action> {
    let many = st.many();
    let ready = !inputs.trips.is_empty();
    let button = |text: String, action, primary, enabled, tip| guide::Button { text: text.into(), action, primary, enabled, tip };
    let again = |primary| {
        let tip = t("Mira todo otra vez, sin tocar nada.", "Looks at everything again, without touching anything.");
        button(t("Volver a revisar", "Check again").to_owned(), Action::CheckAgain, primary, ready, tip)
    };
    let go_text = if many { t("Mover carpetas", "Move folders") } else { t("Mover carpeta", "Move folder") };
    let go = |text: String, checked: bool| {
        let tip = match (journal, checked) {
            (false, _) => t("Desactivado: no se pudo abrir el registro de operaciones.", "Disabled: the operations log could not be opened."),
            (_, false) => t("Se activa cuando termine de revisar.", "It turns on once the check is done."),
            _ => "",
        };
        button(text, Action::Move, true, ready && journal && checked, tip)
    };
    let one_click = cfg.one_click() && !many;
    let short = |a: &str, b: &str| (a.to_owned(), b.to_owned());
    let see = || button(t("Ver en Mis enlaces", "See it in My links").to_owned(), Action::SeeLinks, false, true, "");
    match st.phase() {
        Phase::Moving(job) => {
            let part = job.part().map_or_else(String::new, |p| format!(" · {:.0} %", p * 100.0));
            let step = step_name(job.step());
            let first = if job.cargo.len() > 1 { format!("{}{part}", progress_title(job)) } else { format!("{step}{part}") };
            if job.asking && job.can_cancel() {
                return Now {
                    title: t("¿Cancelar?", "Cancel?"),
                    short: short(t("¿Cancelar?", "Cancel?"), t("Se borra la copia a medias", "The unfinished copy is deleted")),
                    important: true,
                    buttons: vec![
                        button(t("Cancelar", "Cancel").to_owned(), Action::Cancel, false, true, ""),
                        button(t("Seguir copiando", "Keep copying").to_owned(), Action::KeepCopying, true, true, ""),
                    ],
                };
            }
            if job.cancelling() {
                let gone = t("Se borra la copia a medias", "The unfinished copy is being deleted");
                return Now { title: t("Cancelando…", "Cancelling…"), short: short(t("Cancelando…", "Cancelling…"), gone), important: false, buttons: vec![] };
            }
            let left = job.at + 1 < job.cargo.len();
            let stop = if job.stopping() { t("Parará al terminar esta", "It will stop after this one") } else { t("Parar después de esta", "Stop after this one") };
            let buttons = left.then(|| button(stop.to_owned(), Action::Stop, false, !job.stopping(), t("La que está en marcha se termina; las demás se quedan en su sitio.", "The current one finishes; the others stay where they are.")));
            let cancel = job.can_cancel().then(|| button(t("Cancelar", "Cancel").to_owned(), Action::AskCancel, false, true, t("Pregunta antes. La copia sigue mientras tanto.", "It asks first. The copy goes on meanwhile.")));
            Now { title: t("Moviendo", "Moving"), short: (first, t("No cierres PathShift hasta que termine", "Do not close PathShift until it finishes").to_owned()), important: false, buttons: buttons.into_iter().chain(cancel).collect() }
        }
        Phase::Checking(_) => Now {
            title: t("Revisando…", "Checking…"),
            short: short(t("Revisando…", "Checking…"), t("No se toca nada", "Nothing is touched")),
            important: false,
            buttons: vec![go(go_text.to_owned(), one_click)],
        },
        Phase::Asking(checked) => Now {
            title: if many { t("¿Movemos las carpetas?", "Move the folders?") } else { t("¿Movemos la carpeta?", "Move the folder?") },
            short: (checked.ready().map(|(trip, _)| name_of(&trip.source).unwrap_or_default()).collect::<Vec<_>>().join(", "), String::new()),
            important: true,
            buttons: vec![
                button(t("Volver", "Go back").to_owned(), Action::No, false, true, ""),
                button(t("Sí, mover", "Yes, move").to_owned(), Action::Yes, true, journal, ""),
            ],
        },
        Phase::Moved => Now {
            title: t("Listo", "Done"),
            short: st.notes.first().map_or_else(|| (moved_title(Path::new(&st.source)), String::new()), |n| (n.title.clone(), st.notes.get(1).map_or_else(String::new, |n| n.title.clone()))),
            important: st.notes.len() > 1,
            buttons: vec![see(), button(t("Mover otra carpeta", "Move another folder").to_owned(), Action::Another, true, true, "")],
        },
        Phase::Ended(ended) => {
            let left = st.list.iter().filter(|i| !ended.moved(&i.source)).count();
            let notes = ended_notes(ended, left);
            let last = if left > 0 {
                let tip = t("Quita de la lista las que ya se movieron y vuelve a revisar las demás.", "Takes the moved ones off the list and checks the others again.");
                button(t("Seguir con las que faltan", "Continue with the rest").to_owned(), Action::Retry, true, true, tip)
            } else {
                button(t("Mover otras carpetas", "Move other folders").to_owned(), Action::Another, true, true, "")
            };
            Now {
                title: if ended.cancelled() { t("Cancelado", "Cancelled") } else if left > 0 { t("Terminó, con avisos", "Finished, with notices") } else { t("Listo", "Done") },
                short: (notes[0].title.clone(), notes.get(1).map_or_else(String::new, |n| n.title.clone())),
                important: notes.len() > 1,
                buttons: vec![see(), last],
            }
        }
        Phase::Planned(checked) if many => {
            let (ok, bad) = (checked.ready().count(), checked.blocked().count());
            let list = if ok == 1 { t("1 lista", "1 ready").to_owned() } else { tr!("{ok} listas", "{ok} ready") };
            let detail = if bad > 0 { tr!("{bad} con algo que resolver", "{bad} with something to fix") } else { t("Se mueven una por una", "They move one by one").to_owned() };
            let text = match (ok, bad) {
                (_, 0) => go_text.to_owned(),
                (0 | 1, _) => t("Mover la que está lista", "Move the one that is ready").to_owned(),
                _ => tr!("Mover las {ok} listas", "Move the {ok} ready"),
            };
            let title = if bad > 0 { t("Hay algo que resolver", "Something to fix") } else { t("Todo listo", "All ready") };
            let mut buttons = vec![go(text, ok > 0)];
            if bad > 0 {
                buttons.insert(0, again(false));
            }
            Now { title, short: (list, detail), important: bad > 0, buttons }
        }
        Phase::Planned(checked) => {
            let plan = &checked.plans[0];
            if !plan.can_execute() {
                let first = plan.checks.iter().find(|c| c.level == Level::Block).map_or("", |c| &c.msg);
                let (title, detail) = first_sentence(first);
                // En «un clic» el motor vuelve a comprobar: puede que ya esté arreglado.
                let mut buttons = vec![again(!one_click)];
                buttons.extend(one_click.then(|| go(go_text.to_owned(), true)));
                return Now { title: t("Hay algo que resolver", "Something to fix"), short: short(title, detail), important: true, buttons };
            }
            let detail = match &plan.space {
                _ if plan.spec.as_ref().is_some_and(|s| s.same_volume) => t("Mismo disco: al instante", "Same drive: instant").to_owned(),
                Some(s) => tr!("Cabe en {} y se puede deshacer", "It fits on {} and can be undone", s.dest_drive),
                None => t("Se puede deshacer", "It can be undone").to_owned(),
            };
            Now {
                title: t("Así quedará", "How it will be"),
                short: (t("Todo listo para mover", "Ready to move").to_owned(), detail),
                // El primer aviso (cerrar la aplicación) sale siempre: la franja no se abre por él.
                important: plan.checks.iter().filter(|c| c.level == Level::Warn).count() > 1,
                buttons: vec![go(go_text.to_owned(), true)],
            }
        }
        Phase::Failed => {
            let note = st.notes.first();
            Now {
                title: if st.cancelled { t("Cancelado", "Cancelled") } else { t("No se pudo mover", "It could not be moved") },
                short: note.map_or_else(Default::default, |n| (n.title.clone(), n.detail.clone())),
                important: true,
                buttons: vec![again(true)],
            }
        }
        Phase::Choosing => {
            let short = if many || !st.source.trim().is_empty() {
                short(t("Elige dónde guardarla", "Choose where to keep it"), t("Paso 2 de 3", "Step 2 of 3"))
            } else {
                short(t("Elige la carpeta de arriba", "Choose the folder above"), t("Paso 1 de 3", "Step 1 of 3"))
            };
            Now { title: t("Qué sigue", "What is next"), short, important: st.restored || !st.notes.is_empty(), buttons: vec![go(go_text.to_owned(), false)] }
        }
    }
}

fn moved_title(source: &Path) -> String {
    let name = name_of(source).unwrap_or_else(|| source.display().to_string());
    tr!("{name} ahora es un enlace", "{name} is now a link")
}

/// «2 de 5».
fn progress_title(job: &RunJob) -> String {
    tr!("{} de {}", "{} of {}", job.at + 1, job.cargo.len())
}

/// Lo que cuenta el recuadro. Devuelve lo que se pulsó dentro.
fn body(ui: &mut egui::Ui, st: &MoveState, inputs: &Inputs, cfg: &Settings, disks: &[Disk]) -> Option<Wish> {
    theme::unfold_still(ui, "restored", st.restored && !st.asking, |ui| {
        guide::line(
            ui,
            (yellow(), icon::CLOCK_COUNTER_CLOCKWISE),
            t("Faltaba esto por mover", "This was left to move"),
            t("PathShift se cerró antes de terminar. No se mueve nada hasta que pulses el botón.", "PathShift closed before finishing. Nothing moves until you press the button."),
        );
    });
    for note in &st.notes {
        note.show(ui);
    }
    if let Some(dest) = offer_master(ui, st, inputs) {
        return Some(Wish::Dest(dest));
    }
    match st.phase() {
        Phase::Moving(job) => show_progress(ui, job),
        Phase::Checking(job) => {
            ui.horizontal(|ui| {
                ui.add(egui::Spinner::new().size(theme::ICON));
                theme::status(ui, theme::colors().text, t("Permisos, espacio y programas abiertos", "Permissions, space and open programs"));
            });
            let seen = count(job.map_or(0, |j| j.progress.load(Ordering::Relaxed)), t("archivo", "file"), t("archivos", "files"));
            theme::help(ui, &tr!("{seen}. No se toca nada.", "{seen}. Nothing is touched."));
            ui.ctx().request_repaint_after(Duration::from_millis(100));
        }
        Phase::Asking(checked) => show_question(ui, checked),
        // Se cambió de idioma: los textos de entonces ya no están.
        Phase::Moved => {
            if st.notes.is_empty() {
                guide::line(ui, (green(), icon::CHECK_CIRCLE), &moved_title(Path::new(&st.source)), "");
            }
            return free_button(ui, &st.moved_op.iter().collect::<Vec<_>>(), st.freeing.as_ref());
        }
        Phase::Failed => {
            if let Some((steps, at)) = &st.stopped {
                part(ui, t("Dónde se paró", "Where it stopped"));
                step_list(ui, "stopped", steps, Some((*at, true)));
            }
        }
        Phase::Ended(ended) => {
            let left = st.list.iter().filter(|i| !ended.moved(&i.source)).count();
            for note in ended_notes(ended, left) {
                note.show(ui);
            }
            help::why_all(ui, ended.failures().iter().map(String::as_str));
            return free_button(ui, &ended.done().map(|(op, _)| op).collect::<Vec<_>>(), st.freeing.as_ref());
        }
        Phase::Planned(checked) if st.many() => return show_plans(ui, checked, disks, &st.unblock, cfg.expert).map(Wish::Unblock),
        Phase::Planned(checked) => return show_plan(ui, &checked.plans[0], inputs.opts, disks, &st.unblock, cfg.expert),
        Phase::Choosing => {
            if cfg.one_click() {
                guide::line(
                    ui,
                    (yellow(), icon::LIGHTNING),
                    t("Modo de un clic", "One-click mode"),
                    t("«Mover carpeta» no espera a la revisión: comprueba todo al empezar.", "«Move folder» does not wait for the check: it checks everything when it starts."),
                );
            }
            let names = [t("Elige la carpeta", "Choose the folder"), t("Elige dónde guardarla", "Choose where to keep it"), t("Pulsa «Mover carpeta»", "Press «Move folder»")];
            let chosen = st.many() || !st.source.trim().is_empty();
            guide::steps(ui, names, [chosen, chosen && !inputs.trips.is_empty()]);
            theme::help(
                ui,
                t(
                    "PathShift revisa todo solo y no mueve nada sin tu clic. Al mover queda un enlace y tus programas no notan el cambio.",
                    "PathShift checks everything by itself and moves nothing without your click. Moving leaves a link, so your programs do not notice.",
                ),
            );
        }
    }
    None
}

/// Con una sola carpeta: si ya hay una maestra con su nombre, ofrece guardarla ahí.
fn offer_master(ui: &mut egui::Ui, st: &MoveState, inputs: &Inputs) -> Option<PathBuf> {
    let source = Path::new(preflight::clean_path(&st.source));
    if st.many() || !matches!(st.phase(), Phase::Choosing | Phase::Checking(_) | Phase::Planned(_)) || inputs.trips.first().is_some_and(|t| t.master) {
        return None;
    }
    let root = Path::new(preflight::clean_path(&st.dest)).parent().unwrap_or(Path::new(""));
    let home = st.known.master_for(&name_of(source)?, root)?;
    guide::line(
        ui,
        (theme::colors().accent_hover, icon::FOLDERS),
        &tr!("Ya hay una carpeta maestra «{}»", "There is already a master folder «{}»", name_of(home).unwrap_or_default()),
        t("Puede ir ahí, junto a las que se llaman igual.", "It can go there, next to the ones with the same name."),
    );
    if !ui.add(theme::suggested(t("Meter ahí", "Put in there"))).clicked() {
        return None;
    }
    let item = Item { master: Some(batch::existing_master(&[], home)), ..Item::new(source) };
    batch::targets(&[item], Path::new("")).pop()
}

/// Una vez para todas: qué se mueve y adónde.
fn show_question(ui: &mut egui::Ui, checked: &Checked) {
    for (trip, _) in checked.ready() {
        guide::line(ui, (theme::colors().teal, icon::FOLDER), &name_of(&trip.source).unwrap_or_default(), &tr!("A {}", "To {}", trip.dest.display()));
    }
    let copied = checked.ready().any(|(_, p)| p.spec.as_ref().is_some_and(|s| !s.same_volume));
    let keeps = if !copied {
        t("Es el mismo disco: se mueve al instante y no libera espacio.", "It is the same drive: it moves instantly and frees no space.")
    } else if checked.inputs.opts.no_backups {
        t("Al terminar se quita el original (modo experto).", "The original is removed at the end (expert mode).")
    } else {
        t("El original se queda de respaldo y ocupa espacio hasta que lo liberes.", "The original stays as a backup and takes space until you free it.")
    };
    theme::help(ui, keeps);
    theme::help(ui, t("Cierra antes los programas que la usen. Si algo falla, vuelve a su sitio.", "First close the programs that use it. If something fails, it goes back to its place."));
}

/// Cómo quedará una lista: lo que falla, lo que está listo y los discos.
fn show_plans(ui: &mut egui::Ui, checked: &Checked, disks: &[Disk], unblock: &Unblock, expert: bool) -> Option<Want> {
    for (trip, plan) in checked.blocked() {
        let why = plan.checks.iter().find(|c| c.level == Level::Block).map_or("", |c| &c.msg);
        guide::line(ui, (red(), icon::WARNING_CIRCLE), &name_of(&trip.source).unwrap_or_default(), why);
        ui.push_id(&trip.source, |ui| help::why(ui, why));
    }
    let mut want = unblock.show(ui, checked.blocked().map(|(_, p)| p), expert);
    let ready: Vec<_> = checked.ready().collect();
    if ready.is_empty() {
        return want;
    }
    let title = if ready.len() == 1 { t("1 lista", "1 ready").to_owned() } else { tr!("{} listas", "{} ready", ready.len()) };
    guide::line(ui, (green(), icon::CHECK_CIRCLE), &title, t("Se mueven una por una y cada una se puede deshacer.", "They move one by one and each can be undone."));
    let mut seen: Vec<&str> = Vec::new();
    for c in ready.iter().flat_map(|(_, p)| &p.checks).filter(|c| c.level == Level::Warn) {
        let several = ready.len() > 1 && c.msg == preflight::close_first(false);
        let msg = if several { preflight::close_first(true) } else { &c.msg };
        if !seen.contains(&msg) {
            seen.push(msg);
            let (title, detail) = first_sentence(msg);
            guide::line(ui, (yellow(), icon::WARNING), title, detail);
            help::why(ui, msg);
        }
    }
    want = unblock.show(ui, ready.iter().map(|(_, p)| *p), expert).or(want);
    for d in disks {
        let arrives: u64 = ready.iter().filter_map(|(_, p)| p.space.as_ref()).filter(|s| s.dest_drive == d.letter).map(|s| s.bytes).sum();
        if arrives > 0 {
            ui.scope(|ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                let change = Change::Arrives(arrives);
                theme::help(ui, &tr!("{} quedan {} libres", "{} {} left free", d.letter, human_bytes(change.after(d))));
                move_visual::space_meter(ui, d, Some(change));
            });
        }
    }
    want
}

/// Lo que se cuenta al terminar una lista. El primero es el principal.
fn ended_notes(ended: &Ended, left: usize) -> Vec<Note> {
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

fn show_progress(ui: &mut egui::Ui, job: &RunJob) {
    motion::swap(ui, "cancelling", job.cancelling(), |ui| progress(ui, job));
}

fn progress(ui: &mut egui::Ui, job: &RunJob) {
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

/// Cuándo se recupera el espacio del disco de origen: no es al terminar de mover.
fn freed_when(opts: preflight::Options) -> &'static str {
    match (opts.no_backups, opts.permanent) {
        (true, true) => t("Al terminar", "When it finishes"),
        (true, false) => t("Al vaciar la Papelera", "Once you empty the Recycle Bin"),
        (false, _) => t("Al liberar el respaldo", "Once you free the backup"),
    }
}

/// Resultado de la revisión: cómo quedará o los problemas. El resto, en «Ver detalles».
/// Devuelve lo que se pulsó.
fn show_plan(ui: &mut egui::Ui, plan: &Plan, opts: preflight::Options, disks: &[Disk], unblock: &Unblock, expert: bool) -> Option<Wish> {
    let mut wish = None;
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
            help::why(ui, &c.msg);
        }
        if let Some(free) = plan.free_dest.as_ref().filter(|free| free_name(ui, free)) {
            wish = Some(Wish::Dest(free.clone()));
        }
        wish = unblock.show(ui, [plan], expert).map(Wish::Unblock).or(wish);
        fine_checks(ui, plan);
    }
    for c in of(Level::Warn) {
        let (title, detail) = first_sentence(&c.msg);
        guide::line(ui, (yellow(), icon::WARNING), title, detail);
        help::why(ui, &c.msg);
    }
    if ready {
        wish = unblock.show(ui, [plan], expert).map(Wish::Unblock).or(wish);
    }
    details_fold(ui, plan, opts, disks);
    wish
}

/// Separa la primera frase (título) del resto (explicación). Un «(p. ej. …)» no la corta por la mitad:
/// pasa entero a la explicación.
fn first_sentence(msg: &str) -> (&str, &str) {
    let example = [" (p. ej. ", " (e.g. "].iter().filter_map(|e| msg.find(e)).min();
    match msg.split_once(". ") {
        Some((first, _)) if example.is_some_and(|at| at < first.len()) => {
            let (title, rest) = msg.split_at(example.unwrap_or_default());
            (title, rest.trim())
        }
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
    let button = theme::button(tr!("Usar «{name}»", "Use «{name}»"))
        .fill(theme::colors().selected)
        .stroke(egui::Stroke::new(1.0_f32, theme::colors().accent))
        .wrap()
        .min_size(egui::vec2(ui.available_width(), theme::CONTROL_H));
    let used = ui
        .add(button)
        .on_hover_text(tr!(
            "{}\n\nCambia la nueva ubicación a este nombre (la carpeta se creará) y vuelve a revisar. \
             No toca la carpeta que ya existe.",
            "{}\n\nChanges the new location to this name (the folder will be created) and checks again. \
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

/// «Ver detalles»: una fila que se abre en el mismo recuadro (elegido por el usuario con una demo).
fn details_fold(ui: &mut egui::Ui, plan: &Plan, opts: preflight::Options, disks: &[Disk]) {
    let id = egui::Id::new("plan_details");
    let open = ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
    let c = theme::colors();
    let fine = plan.checks.iter().filter(|c| c.level == Level::Ok).count() as u64;
    let mut about = count(fine, t("comprobación", "check"), t("comprobaciones", "checks"));
    if !plan.steps.is_empty() {
        about = format!("{about}, {}", count(plan.steps.len() as u64, t("paso", "step"), t("pasos", "steps")));
    }
    let name = t("Ver detalles", "Show details");
    ui.add_space(4.0);
    let head = |ui: &mut egui::Ui| {
        let frame = egui::Frame::none().fill(c.control).stroke(egui::Stroke::new(1.0_f32, c.border)).rounding(theme::RADIUS).inner_margin(egui::Margin::symmetric(0.0, 8.0));
        frame.show(ui, |ui| theme::fold_row(ui, id, Some(open), name, (c.accent_hover, icon::LIST_CHECKS), |_| {}, |ui| {
            theme::slide(ui, name);
            theme::slide(ui, egui::RichText::new(&about).size(theme::SIZE_SMALL).color(c.text_weak));
        })).inner
    };
    if theme::pinned(ui, id, open, 1.0, head, |ui| plan_details(ui, plan, opts, disks)) {
        ui.data_mut(|d| d.insert_temp(id, !open));
    }
}

/// Título de cada parte de los detalles.
fn part(ui: &mut egui::Ui, name: &str) {
    ui.add_space(8.0);
    ui.label(egui::RichText::new(name).font(theme::strong_font(theme::SIZE_SMALL)).color(theme::colors().text));
}

/// Todo lo medido y, si se puede mover, los pasos.
fn plan_details(ui: &mut egui::Ui, plan: &Plan, opts: preflight::Options, disks: &[Disk]) {
    if let Some(s) = &plan.scan {
        part(ui, t("La carpeta", "The folder"));
        let size = human_bytes(s.bytes);
        let numbers = [
            (s.files.to_string(), if s.files == 1 { t("archivo", "file") } else { t("archivos", "files") }),
            (s.dirs.to_string(), if s.dirs == 1 { t("carpeta", "folder") } else { t("carpetas", "folders") }),
            (size, t("tamaño", "size")),
        ];
        tiles(ui, &numbers);
    }
    if let Some(s) = &plan.space {
        part(ui, t("Espacio libre", "Free space"));
        disk_change(ui, disks, &s.source_drive, (s.source_free, s.source_after()), Change::Leaves(s.bytes), freed_when(opts));
        disk_change(ui, disks, &s.dest_drive, (s.dest_free, s.dest_after()), Change::Arrives(s.bytes), t("Al terminar de mover", "Once it is moved"));
    }
    if !plan.steps.is_empty() {
        part(ui, t("Qué hará PathShift", "What PathShift will do"));
        step_list(ui, "plan", &plan.steps, None);
    }
    let fine: Vec<_> = plan.checks.iter().filter(|c| c.level == Level::Ok).collect();
    if !fine.is_empty() {
        part(ui, t("Comprobado", "Checked"));
        for c in fine {
            ui.horizontal_top(|ui| {
                ui.label(egui::RichText::new(icon::CHECK).size(theme::SIZE_SMALL).color(green()));
                theme::help(ui, &c.msg);
            });
        }
    }
}

/// Cifras en casillas iguales: el número y qué es.
fn tiles(ui: &mut egui::Ui, numbers: &[(String, &str)]) {
    const GAP: f32 = 6.0;
    let c = theme::colors();
    let n = numbers.len() as f32;
    let (row, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 56.0), egui::Sense::hover());
    let width = (row.width() - GAP * (n - 1.0)) / n;
    for (i, (number, name)) in numbers.iter().enumerate() {
        let at = egui::Rect::from_min_size(row.min + egui::vec2(i as f32 * (width + GAP), 0.0), egui::vec2(width, row.height()));
        let p = ui.painter().with_clip_rect(at.intersect(ui.clip_rect()));
        p.rect_filled(at, theme::RADIUS, c.control);
        p.text(at.center() - egui::vec2(0.0, 10.0), egui::Align2::CENTER_CENTER, number, theme::strong_font(theme::SIZE_BODY), c.text);
        p.text(at.center() + egui::vec2(0.0, 12.0), egui::Align2::CENTER_CENTER, name, egui::FontId::proportional(theme::SIZE_SMALL), c.text_weak);
    }
}

/// «C:  43.2 GB a 44.4 GB», su barra y cuándo pasa.
fn disk_change(ui: &mut egui::Ui, disks: &[Disk], drive: &str, (now, after): (u64, u64), change: Change, when: &str) {
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 4.0;
        ui.horizontal(|ui| {
            ui.label(drive);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(tr!("{} a {}", "{} to {}", human_bytes(now), human_bytes(after)));
            });
        });
        if let Some(d) = disks.iter().find(|d| d.letter == drive) {
            move_visual::space_meter(ui, d, Some(change));
        }
        theme::help(ui, when);
    });
}

/// Cómo va un paso.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Pace {
    /// Solo se cuenta lo que se hará.
    Told,
    Later,
    Now,
    Done,
    Failed,
}

/// Los pasos, que entran uno tras otro. `going`: cuál va, y si es el que falló.
fn step_list(ui: &mut egui::Ui, id: impl std::hash::Hash, steps: &[Step], going: Option<(usize, bool)>) {
    let id = egui::Id::new(("steps", id));
    let cascade = motion::cascade(ui.ctx(), id);
    for (i, step) in steps.iter().enumerate() {
        let pace = match going {
            None => Pace::Told,
            Some((at, _)) if i < at => Pace::Done,
            Some((at, _)) if i > at => Pace::Later,
            Some((_, true)) => Pace::Failed,
            Some(_) => Pace::Now,
        };
        cascade.item(ui, i, |ui| step_line(ui, id.with(i), i, step, pace, i + 1 == steps.len()));
    }
}

/// Un paso con su número, unido al siguiente por una línea. Hecho, el número pasa a palomita y la
/// línea se llena.
fn step_line(ui: &mut egui::Ui, id: egui::Id, i: usize, step: &Step, pace: Pace, last: bool) {
    const DOT: f32 = 22.0;
    let c = theme::colors();
    let done = pace == Pace::Done;
    let filled = theme::ease(ui, id.with("done"), done, 0.25);
    let lit = theme::ease(ui, id.with("now"), pace == Pace::Now, 0.2);
    // Sin rebote en lo que falla.
    let grown = motion::spring(ui.ctx(), id.with("pop"), if done { 1.0 } else { 0.0 }, 0.3);
    let line = ui.horizontal_top(|ui| {
        let (dot, _) = ui.allocate_exact_size(egui::Vec2::splat(DOT), egui::Sense::hover());
        let p = ui.painter();
        let small = egui::FontId::proportional(theme::SIZE_SMALL);
        let (fill, text) = match pace {
            Pace::Failed => (c.error, c.surface),
            Pace::Later => (c.control, c.text_weak),
            _ => (theme::mix(c.selected, c.accent, lit), theme::mix(c.text, egui::Color32::WHITE, lit)),
        };
        p.circle_filled(dot.center(), DOT / 2.0, fill);
        if pace == Pace::Failed {
            p.text(dot.center(), egui::Align2::CENTER_CENTER, icon::X, small, text);
        } else if done {
            let size = grown.max(0.3);
            p.circle_filled(dot.center(), DOT / 2.0 * size, c.ok);
            p.text(dot.center(), egui::Align2::CENTER_CENTER, icon::CHECK, egui::FontId::proportional(theme::SIZE_SMALL), c.surface);
        } else {
            p.text(dot.center(), egui::Align2::CENTER_CENTER, i + 1, small, text);
        }
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let title = match pace {
                Pace::Later => c.text_weak,
                Pace::Failed => c.error,
                _ => c.text,
            };
            theme::status(ui, title, &step.title);
            theme::slide(ui, egui::RichText::new(&step.detail).size(theme::SIZE_SMALL).color(c.text_weak));
        });
        dot
    });
    if !last {
        let (x, top) = (line.inner.center().x, line.inner.bottom() + 2.0);
        let bottom = line.response.rect.bottom() + ui.spacing().item_spacing.y - 2.0;
        ui.painter().vline(x, top..=bottom, egui::Stroke::new(1.0_f32, c.border));
        if filled > 0.0 {
            ui.painter().vline(x, top..=egui::lerp(top..=bottom, filled), egui::Stroke::new(2.0_f32, c.ok));
        }
    }
    // El que va, siempre a la vista: solo al llegarle el turno.
    let seen = ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
    let now = matches!(pace, Pace::Now | Pace::Failed);
    if now && !seen {
        line.response.scroll_to_me(None);
    }
    ui.data_mut(|d| d.insert_temp(id, now));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::journal::Journal;
    use crate::core::safe_fs::test_util::TempDir;

    /// La página en una ventana, para pulsar lo que se lee en ella.
    struct Bench {
        ctx: egui::Context,
        st: MoveState,
        journal: SharedJournal,
        size: egui::Vec2,
        texts: Vec<(String, egui::Pos2)>,
        see_links: bool,
        /// Lo que se pidió liberar.
        to_free: Vec<u64>,
        cfg: Settings,
    }

    impl Bench {
        fn new(tmp: &TempDir, size: egui::Vec2, st: MoveState) -> Self {
            let ctx = egui::Context::default();
            theme::apply(&ctx);
            let journal = Journal::open(tmp.path().join("journal.json")).unwrap();
            let st = MoveState { kind: LinkKind::Junction, ..st };
            Self { ctx, st, journal: Arc::new(std::sync::Mutex::new(journal)), size, texts: vec![], see_links: false, to_free: vec![], cfg: Settings::default() }
        }

        fn frame(&mut self, events: Vec<egui::Event>) {
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, self.size);
            let out = self.ctx.clone().run(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    match show(ui, &mut self.st, Some(&self.journal), &self.cfg, &[]) {
                        Some(ToLinks::See) => self.see_links = true,
                        Some(ToLinks::Free(ids)) => self.to_free = ids,
                        None => {}
                    }
                });
            });
            let seen = out.shapes.iter().filter_map(|s| match &s.shape {
                egui::Shape::Text(t) => Some((t.galley.text().to_owned(), t.visual_bounding_rect().center())),
                _ => None,
            });
            self.texts = seen.collect();
        }

        fn reads(&self, text: &str) -> bool {
            self.texts.iter().any(|(seen, _)| seen.contains(text))
        }

        /// Hasta que nada se mueve.
        fn rest(&mut self) {
            (0..25).for_each(|_| self.frame(vec![]));
        }

        /// Espera a que se cumpla algo.
        fn wait(&mut self, what: &str, ok: impl Fn(&Self) -> bool) {
            let limit = Instant::now() + Duration::from_secs(20);
            loop {
                self.frame(vec![]);
                self.frame(vec![]);
                if ok(self) {
                    return;
                }
                assert!(Instant::now() < limit, "no llega «{what}»: {:?}", self.texts);
                std::thread::sleep(Duration::from_millis(20));
            }
        }

        /// Espera a que termine de revisar.
        fn checked(&mut self) {
            self.wait("revisado", |b| matches!(b.st.phase(), Phase::Planned(_)));
            // El texto nuevo tarda un poco en verse.
            self.rest();
        }

        /// Espera a que se lea `text` y lo pulsa (si está dos veces, el de encima).
        fn press(&mut self, text: &str) {
            self.wait(text, |b| b.texts.iter().any(|(seen, _)| seen == text));
            // Como cualquiera: cuando el botón deja de moverse.
            let place = |b: &Self| b.texts.iter().rev().find(|(seen, _)| seen == text).map(|t| t.1);
            let mut at = place(self);
            for _ in 0..60 {
                self.frame(vec![]);
                let last = std::mem::replace(&mut at, place(self));
                if at.is_some() && at == last {
                    break;
                }
            }
            self.click(at.unwrap());
        }

        fn click(&mut self, at: egui::Pos2) {
            let button = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
            self.frame(vec![egui::Event::PointerMoved(at)]);
            self.frame(vec![button(true)]);
            self.frame(vec![button(false)]);
        }
    }

    fn folder(tmp: &TempDir, name: &str) -> PathBuf {
        let dir = tmp.path().join(name);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("dato.txt"), "hola").unwrap();
        dir
    }

    fn is_link(path: &Path) -> bool {
        std::fs::read_link(path).is_ok()
    }

    const WIDE: egui::Vec2 = egui::vec2(1000.0, 700.0);

    /// De principio a fin, a clics y con una carpeta de verdad: en ventana ancha y en estrecha.
    #[test]
    fn a_folder_is_moved_by_pressing_what_the_page_says() {
        for size in [WIDE, egui::vec2(700.0, 460.0)] {
            let tmp = TempDir::new();
            let (source, dest) = (folder(&tmp, "Origen"), tmp.path().join("Destino"));
            let mut b = Bench::new(&tmp, size, MoveState { source: source.display().to_string(), dest: dest.display().to_string(), ..Default::default() });
            b.checked();
            b.press("Mover carpeta");
            assert!(!is_link(&source), "antes pregunta");
            b.press("Volver");
            b.press("Mover carpeta");
            b.press("Sí, mover");
            b.press("Ver en Mis enlaces");
            assert!(b.see_links && is_link(&source));
            assert_eq!(std::fs::read_to_string(dest.join("dato.txt")).unwrap(), "hola");
            // Se elige otra carpeta, pulsando antes «Mover otra carpeta» o no.
            if size.x > 800.0 {
                b.press("Mover otra carpeta");
                assert!(b.st.source.is_empty() && b.st.notes.is_empty());
            }
            let other = folder(&tmp, "Segunda");
            b.st.source = other.display().to_string();
            b.checked();
            assert_eq!(b.st.dest, tmp.path().join("Segunda").display().to_string(), "al lado, no dentro de la anterior");
            // Lo mismo si se escribe una carpeta que ya existe como sitio donde guardar.
            let place = tmp.path().join("Sitio");
            std::fs::create_dir(&place).unwrap();
            b.st.dest = place.display().to_string();
            b.checked();
            assert_eq!(b.st.result.as_ref().unwrap().trips[0].dest, place.join("Segunda"));
            b.press("Mover carpeta");
            b.press("Sí, mover");
            b.wait("movida", |b| matches!(b.st.phase(), Phase::Moved));
            b.st.source = tmp.path().join("Tercera").display().to_string();
            b.frame(vec![]);
            assert_eq!(b.st.dest, place.join("Tercera").display().to_string());
        }
    }

    /// Donde se guardó algo queda como atajo temporal, hasta que pasa a ser uno del usuario.
    #[test]
    fn used_places_become_temporary_shortcuts() {
        let tmp = TempDir::new();
        let (source, place) = (folder(&tmp, "Origen"), tmp.path().join("Sitio"));
        let mut b = Bench::new(&tmp, WIDE, MoveState { source: source.display().to_string(), dest: place.join("Origen").display().to_string(), ..Default::default() });
        b.checked();
        assert!(b.st.temp_shortcuts(&[]).is_empty(), "todavía no se usó");
        b.press("Mover carpeta");
        b.press("Sí, mover");
        b.wait("movida", |b| matches!(b.st.phase(), Phase::Moved));
        assert_eq!(b.st.temp_shortcuts(&[]), [Shortcut::new(place.clone())]);
        // Los últimos, sin repetir.
        for n in ["a", "b", "A", "c"] {
            b.st.remember_place(&tmp.path().join(n));
        }
        let names = |l: Vec<Shortcut>| l.into_iter().map(|s| s.name).collect::<Vec<_>>();
        assert_eq!(names(b.st.temp_shortcuts(&[])), ["Sitio", "a", "b", "c"]);
        b.st.remember_place(&tmp.path().join("d"));
        assert_eq!(names(b.st.temp_shortcuts(&[Shortcut::new(tmp.path().join("B"))])), ["a", "c", "d"]);
    }

    /// Los archivos sueltos se avisan y las carpetas entran igual.
    #[test]
    fn loose_files_are_named() {
        let tmp = TempDir::new();
        let dirs = [folder(&tmp, "Una"), folder(&tmp, "Otra")];
        let file = dirs[0].join("dato.txt");
        let mut st = MoveState::default();
        st.add_sources(&[dirs[0].clone(), file.clone(), dirs[1].clone(), dirs[0].clone(), file]);
        assert_eq!(st.list.len(), 2);
        assert!(st.notes[0].title.starts_with("dato.txt y 1 más"), "{}", st.notes[0].title);
    }

    /// En «Listo» se ofrece liberar mientras el respaldo siga ahí.
    #[test]
    fn the_backup_can_be_freed_from_the_done_screen() {
        let tmp = TempDir::new();
        let source = folder(&tmp, "Origen");
        let mut b = Bench::new(&tmp, WIDE, MoveState { source: source.display().to_string(), dest: tmp.path().join("Destino").display().to_string(), ..Default::default() });
        b.checked();
        b.press("Mover carpeta");
        b.press("Sí, mover");
        b.wait("movida", |b| matches!(b.st.phase(), Phase::Moved));
        assert!(!b.reads("Liberar"), "en el mismo disco no hay respaldo");
        // Como si viniera de otro disco.
        let bak = with_suffix(&source, BACKUP_SUFFIX);
        std::fs::create_dir(&bak).unwrap();
        let op = Operation { same_volume: false, bytes: 1 << 30, ..b.st.moved_op.clone().unwrap() };
        b.st.notes = moved_notes(&op, None, false);
        b.st.moved_op = Some(op);
        b.press("Liberar 1.0 GB");
        assert!(!b.see_links && b.to_free.len() == 1 && b.reads("Falta recuperar"), "no se va de la página");
        assert!(b.st.set_freeing(Some(Freeing::Working)));
        b.rest();
        assert!(b.reads("Liberando espacio") && !b.reads("Liberar 1.0 GB"));
        crate::core::safe_fs::test_util::remove_empty(&bak);
        b.st.set_freeing(Some(Freeing::Done(green(), "Espacio liberado. Ya está.".into())));
        b.rest();
        assert!(b.reads("Espacio liberado"));
        assert!(!b.reads("Liberar") && !b.reads("Falta recuperar"));
    }

    /// Un programa abierto dentro: se cierra desde aquí y la página se da cuenta sola.
    #[test]
    fn a_program_in_the_way_is_closed_from_the_page() {
        for many in [false, true] {
            let tmp = TempDir::new();
            let (source, place) = (folder(&tmp, "Origen"), tmp.path().join("Sitio"));
            let mut child = crate::core::program::test_util::run_inside(&source, "estorba.exe");
            let mut b = Bench::new(&tmp, WIDE, MoveState::default());
            b.st.use_shortcut(Side::To, &place);
            b.st.add_sources(&[source]);
            if many {
                b.st.add_sources(&[folder(&tmp, "Libre")]);
            }
            b.checked();
            assert!(b.reads("Hay algo que resolver"));
            // El nombre lo pone Windows, en su idioma.
            b.wait("botón", |b| b.texts.iter().any(|(seen, _)| seen.starts_with("Cerrar ")));
            let button = b.texts.iter().find(|(seen, _)| seen.starts_with("Cerrar ")).unwrap().0.clone();
            b.press(&button);
            b.wait("sin ventana", |b| b.reads("no tiene ninguna ventana"));
            // Con niñera también: sin ventana no hay otra forma.
            b.press("Forzar cierre");
            assert!(child.try_wait().unwrap().is_none(), "antes pregunta");
            b.press("No, dejarlo");
            b.press(&button);
            b.press("Forzar cierre");
            b.press("Cerrar de golpe");
            child.wait().unwrap();
            b.wait("revisado solo", |b| matches!(b.st.phase(), Phase::Planned(c) if c.plans.iter().all(Plan::can_execute)));
            assert!(!b.reads("estorba.exe"));
        }
    }

    /// Al abrirse como administrador, la ventana nueva sigue con lo elegido.
    #[test]
    fn the_new_window_gets_what_was_chosen() {
        let tmp = TempDir::new();
        let file = tmp.path().join("pending.json");
        let sources = [folder(&tmp, "Una"), folder(&tmp, "Otra")];
        let mut st = MoveState { pending: Some(file.clone()), kind: LinkKind::Junction, ..Default::default() };
        st.use_shortcut(Side::To, &tmp.path().join("Sitio"));
        st.add_sources(&sources);
        let inputs = st.inputs(&Settings::default());
        st.hand_over(&inputs, true).unwrap();
        let mut new = MoveState::default();
        new.remember_in(Some(file.clone()));
        assert!(!new.restored && new.inputs(&Settings::default()).trips == inputs.trips);
        // Si el usuario dijo que no, no queda nada apuntado.
        st.hand_over(&inputs, true).unwrap();
        st.hand_over(&inputs, false).unwrap();
        let mut new = MoveState::default();
        new.remember_in(Some(file));
        assert!(!new.many());
    }

    /// Varias, con una que no puede ir: las demás se mueven y luego se sigue con la que falta.
    #[test]
    fn several_folders_are_moved_in_one_go() {
        for size in [WIDE, egui::vec2(700.0, 460.0)] {
            let tmp = TempDir::new();
            let sources = [r"a\Google", r"b\Google", "Discord", "Abierta"].map(|n| folder(&tmp, n));
            let mut b = Bench::new(&tmp, size, MoveState::default());
            let place = tmp.path().join("Sitio");
            b.st.add_sources(&sources[..1]);
            assert!(!b.st.many() && b.st.source == sources[0].display().to_string());
            b.st.use_shortcut(Side::To, &place);
            b.st.add_sources(&sources);
            assert_eq!(b.st.list.len(), 4, "la que ya estaba no se repite");
            assert_eq!(b.st.place, place.display().to_string());
            let held = std::fs::File::open(sources[3].join("dato.txt")).unwrap();
            b.press("Mover las 3 listas");
            assert!(b.reads("dato.txt") || size.x < 800.0, "dice qué la tiene abierta: {:?}", b.texts);
            b.press("Sí, mover");
            b.wait("fin", |b| b.st.ended.is_some());
            assert!(sources[..3].iter().all(|s| is_link(s)) && !is_link(&sources[3]));
            for name in ["Google a", "Google b", "Discord"] {
                assert!(place.join(name).join("dato.txt").exists(), "{name}");
            }
            drop(held);
            // Solo queda una: vuelve la página de siempre, con su sitio.
            b.press("Seguir con las que faltan");
            assert!(!b.st.many());
            assert_eq!(b.st.dest, place.join("Abierta").display().to_string());
            b.checked();
            b.press("Mover carpeta");
            b.press("Sí, mover");
            b.wait("movida", |b| matches!(b.st.phase(), Phase::Moved));
            assert!(is_link(&sources[3]));
            // Lo siguiente empieza de cero, en el mismo sitio.
            b.st.add_sources(&[folder(&tmp, "Otra")]);
            b.frame(vec![]);
            assert_eq!((b.st.many(), b.st.dest.clone()), (false, place.join("Otra").display().to_string()));
        }
    }

    #[test]
    fn each_folder_can_have_its_own_place_and_name() {
        let tmp = TempDir::new();
        let (one, two) = (folder(&tmp, "Uno"), folder(&tmp, "Dos"));
        let mut b = Bench::new(&tmp, egui::vec2(1000.0, 900.0), MoveState::default());
        b.cfg.shortcuts_to = vec![crate::core::settings::Shortcut::new(tmp.path().join("Otro sitio"))];
        b.st.add_sources(&[one.clone(), two.clone()]);
        b.frame(vec![]);
        assert!(b.st.inputs(&b.cfg.clone()).trips.is_empty(), "falta decir dónde");
        b.st.save_in(tmp.path().join("Sitio"));
        b.checked();
        for grid in [false, true] {
            b.cfg.interface.shortcuts_grid = grid;
            b.st.list[1].folder = None;
            // Se pulsa la fila en cualquier parte, también en su flecha (la última es la de abajo);
            // al terminar de abrirse, el sitio.
            b.press(if grid { icon::CARET_DOWN } else { "Dos" });
            b.wait("abierta", |b| b.reads("Nombre ahí"));
            (0..20).for_each(|_| b.frame(vec![]));
            b.press("Otro sitio");
            assert_eq!(b.st.list[1].folder, Some(tmp.path().join("Otro sitio")), "cuadrícula: {grid}");
            b.wait("cerrada: un clic aplica y cierra", |b| !b.reads("Nombre ahí"));
        }
        b.st.list[1].name = Some("Chat".into());
        b.checked();
        let dests: Vec<_> = b.st.result.as_ref().unwrap().trips.iter().map(|t| t.dest.clone()).collect();
        assert_eq!(dests, [tmp.path().join(r"Sitio\Uno"), tmp.path().join(r"Otro sitio\Chat")]);
        // Al quitar la primera, la que queda conserva su sitio y su nombre.
        b.st.list.remove(0);
        b.st.settle();
        b.frame(vec![]);
        assert_eq!((b.st.source.clone(), b.st.dest.clone()), (two.display().to_string(), tmp.path().join(r"Otro sitio\Chat").display().to_string()));
    }

    /// Dos que se llaman igual, juntas en una maestra; la que falla va luego a la misma, y otra
    /// más adelante también se ofrece.
    #[test]
    fn folders_with_the_same_name_can_share_a_master_folder() {
        let tmp = TempDir::new();
        let sources = [r"a\Google", r"b\Google", "Discord"].map(|n| folder(&tmp, n));
        let place = tmp.path().join("Sitio");
        let mut b = Bench::new(&tmp, egui::vec2(1000.0, 1000.0), MoveState::default());
        b.st.add_sources(&sources);
        b.st.save_in(place.clone());
        b.press("Juntar");
        b.checked();
        let dests = |b: &Bench| b.st.result.as_ref().unwrap().trips.iter().map(|t| (t.dest.strip_prefix(&place).unwrap().display().to_string(), t.master)).collect::<Vec<_>>();
        let row = |d: &str, m| (d.to_owned(), m);
        assert_eq!(dests(&b), [row(r"Google\Google a", true), row(r"Google\Google b", true), row("Discord", false)]);
        assert!(b.reads("2 carpetas dentro") && !b.reads("Suelta, con"), "una línea, sin abrir");
        // «+ Agregar» de la maestra ofrece antes las sueltas de la lista.
        b.press(&format!("{}  Agregar", icon::PLUS));
        b.wait("abierto", |b| b.reads("Elegir otra carpeta…"));
        (0..20).for_each(|_| b.frame(vec![]));
        // La primera es la que se ofrece; la otra, su fila.
        let at = b.texts.iter().find(|(s, _)| s == "Discord").unwrap().1;
        b.click(at);
        b.checked();
        assert_eq!(dests(&b)[2], row(r"Google\Discord", true));
        let held = std::fs::File::open(sources[1].join("dato.txt")).unwrap();
        b.st.check_again();
        b.press("Mover las 2 listas");
        b.press("Sí, mover");
        b.wait("fin", |b| b.st.ended.is_some());
        drop(held);
        b.press("Seguir con las que faltan");
        assert_eq!(b.st.dest, place.join(r"Google\Google b").display().to_string(), "a la misma, aunque ya exista");
        b.checked();
        b.press("Mover carpeta");
        b.press("Sí, mover");
        b.wait("movida", |b| matches!(b.st.phase(), Phase::Moved));
        assert!(b.journal.lock().unwrap().ops().iter().all(|o| o.master() == Some(&place.join("Google"))));
        // Otra carpeta va al lado, no dentro; si se llama igual, se ofrece.
        b.st.add_sources(&[folder(&tmp, r"c\Google")]);
        b.frame(vec![]);
        assert_ne!(b.st.dest, place.join(r"Google\Google c").display().to_string(), "nunca sola");
        b.press("Meter ahí");
        assert_eq!(b.st.dest, place.join(r"Google\Google c").display().to_string());
        b.checked();
        assert!(b.st.result.as_ref().unwrap().trips[0].master && !b.reads("Meter ahí"));
        // Al añadir otra, esa sigue en la maestra y la nueva no.
        b.st.add_sources(&[folder(&tmp, "Fotos")]);
        b.checked();
        assert_eq!(dests(&b), [row(r"Google\Google c", true), row("Fotos", false)]);
    }

    #[test]
    fn a_folder_dropped_on_a_master_goes_inside() {
        let tmp = TempDir::new();
        let sources = [r"a\Google", r"b\Google"].map(|n| folder(&tmp, n));
        let mut b = Bench::new(&tmp, egui::vec2(1000.0, 900.0), MoveState::default());
        b.st.save_in(tmp.path().join("Sitio"));
        b.st.add_sources(&sources);
        b.press("Juntar");
        b.wait("maestra", |b| b.reads("2 carpetas dentro"));
        b.rest();
        let at = b.texts.iter().find(|(s, _)| s == "2 carpetas dentro").unwrap().1;
        assert_eq!(b.st.master_at(at).unwrap().1, "Google");
        b.st.drop_sources(&[folder(&tmp, "Drive")], Some(at));
        b.st.drop_sources(&[folder(&tmp, "Suelta")], None);
        b.frame(vec![]);
        let inside: Vec<bool> = b.st.list.iter().map(|i| i.master.is_some()).collect();
        assert_eq!(inside, [true, true, true, false]);
        // Se cambia el nombre y se deshace la maestra.
        b.wait("abierta", |b| b.reads("Dejarlas sueltas"));
        (0..20).for_each(|_| b.frame(vec![]));
        b.press("Dejarlas sueltas");
        b.frame(vec![]);
        assert!(b.st.list.iter().all(|i| i.master.is_none()) && !b.reads("se llaman «Google»"), "no insiste: {:?}", b.texts);
    }

    #[test]
    fn what_was_left_comes_back_as_it_was() {
        let tmp = TempDir::new();
        let (one, two) = (folder(&tmp, "Uno"), folder(&tmp, "Dos"));
        let file = tmp.path().join(batch::PENDING);
        let trip = |source: &Path, dest: &str| Trip { source: source.to_path_buf(), dest: tmp.path().join(dest), master: false };
        let write = |trips: &[Trip]| {
            let text = serde_json::json!({ "kind": LinkKind::Junction, "trips": trips });
            std::fs::write(&file, text.to_string()).unwrap();
        };
        let three = folder(&tmp, "Tres");
        let trips = [trip(&one, r"Sitio\Uno"), trip(&two, r"Otro\Chat"), Trip { master: true, ..trip(&three, r"Sitio\Juntas\Tres") }];
        write(&trips);
        let mut b = Bench::new(&tmp, WIDE, MoveState::default());
        b.st.remember_in(Some(file.clone()));
        b.checked();
        assert_eq!(b.st.result.as_ref().unwrap().trips, trips);
        assert!(b.reads("Faltaba esto por mover") && !is_link(&one), "no se mueve sin permiso");
        write(&trips[1..2]);
        let mut b = Bench::new(&tmp, WIDE, MoveState::default());
        b.st.remember_in(Some(file));
        b.checked();
        assert_eq!(b.st.result.as_ref().unwrap().trips, trips[1..2]);
    }

    /// Tras un fallo se queda explicado; no se vuelve a revisar hasta que se cambie o se pida.
    #[test]
    fn a_failure_stays_on_screen() {
        let tmp = TempDir::new();
        let source = folder(&tmp, "Origen");
        let dest = tmp.path().join("Destino");
        let mut b = Bench::new(&tmp, WIDE, MoveState { source: source.display().to_string(), dest: dest.display().to_string(), ..Default::default() });
        b.checked();
        b.press("Mover carpeta");
        let held = std::fs::File::open(source.join("dato.txt")).unwrap();
        b.press("Sí, mover");
        b.wait("fallo", |b| matches!(b.st.phase(), Phase::Failed));
        std::thread::sleep(PAUSE);
        b.frame(vec![]);
        b.frame(vec![]);
        assert!(matches!(b.st.phase(), Phase::Failed) && b.st.notes.len() == 1 && !is_link(&source));
        drop(held);
        b.press("Volver a revisar");
        b.checked();
        assert!(b.st.notes.is_empty());
    }

    #[test]
    fn progress_counts_the_folder_and_the_whole_list() {
        let cargo = [100, 0, 300].map(|bytes| Cargo { trip: Trip { source: r"C:\X".into(), dest: r"D:\X".into(), master: false }, bytes, same_volume: bytes == 0, steps: vec![] });
        let watch = Arc::new(Watch::default());
        watch.copied.store(250, Ordering::Relaxed);
        let inputs = Inputs { trips: vec![], kind: LinkKind::Junction, opts: Default::default(), data: vec![] };
        let job = RunJob { inputs, rx: mpsc::channel().1, watch, step: Arc::new(AtomicU8::new(1)), kind: Arc::new(AtomicU8::new(NOT_STARTED)), cargo: cargo.into(), at: 2, ends: vec![None, None, None], rate: RefCell::default(), off: Cell::default(), asking: false };
        assert_eq!((job.part(), job.part_now()), (Some(0.625), Some(0.5)));
        // Al comprobar la copia sigue el total, pero no lo de esa carpeta.
        job.step.store(2, Ordering::Relaxed);
        assert_eq!((job.part(), job.part_now()), (Some(0.625), None));
    }

    #[test]
    fn cancelling_is_offered_only_while_it_copies() {
        let cargo = [100, 200].map(|bytes| Cargo { trip: Trip { source: r"C:\X".into(), dest: r"D:\X".into(), master: false }, bytes, same_volume: false, steps: vec![] });
        let inputs = Inputs { trips: vec![], kind: LinkKind::Junction, opts: Default::default(), data: vec![] };
        let job = RunJob { inputs: inputs.clone(), rx: mpsc::channel().1, watch: Arc::default(), step: Arc::default(), kind: Arc::default(), cargo: cargo.into(), at: 0, ends: vec![None, None], rate: RefCell::default(), off: Cell::default(), asking: false };
        let mut st = MoveState { run: Some(job), ..Default::default() };
        let texts = |st: &MoveState| {
            let now = now(st, &inputs, true, &Settings::default());
            (now.title, now.buttons.iter().map(|b| b.text.to_string()).collect::<Vec<_>>())
        };
        let step = |st: &MoveState, n: u8| st.run.as_ref().unwrap().step.store(n, Ordering::Relaxed);
        assert_eq!(texts(&st).1, ["Parar después de esta"], "revisando aún no hay copia");
        for n in [1, 2] {
            step(&st, n);
            assert_eq!(texts(&st).1, ["Parar después de esta", "Cancelar"]);
        }
        st.run.as_mut().unwrap().asking = true;
        assert_eq!(texts(&st), ("¿Cancelar?", vec!["Cancelar".to_owned(), "Seguir copiando".to_owned()]));
        // La copia acabó mientras se pensaba: ya no se pregunta.
        st.run.as_ref().unwrap().watch.cancel.close().unwrap();
        assert_eq!(texts(&st), ("Moviendo", vec!["Parar después de esta".to_owned()]));
        assert!(st.run.as_ref().unwrap().nearly());
        let job = st.run.as_ref().unwrap();
        job.watch.cancel.reset();
        assert!(job.watch.cancel.ask());
        assert_eq!(texts(&st), ("Cancelando…", vec![]));
    }

    #[test]
    fn a_cancelled_one_says_that_nothing_moved() {
        let (tx, rx) = mpsc::channel();
        let trip = Trip { source: r"C:\Datos\X".into(), dest: r"D:\X".into(), master: false };
        let inputs = Inputs { trips: vec![trip.clone()], kind: LinkKind::Junction, opts: Default::default(), data: vec![] };
        let cargo = vec![Cargo { trip, bytes: 1, same_volume: false, steps: vec![] }];
        let job = RunJob { inputs: inputs.clone(), rx, watch: Arc::default(), step: Arc::default(), kind: Arc::default(), cargo, at: 0, ends: vec![None], rate: RefCell::default(), off: Cell::default(), asking: true };
        let mut st = MoveState { run: Some(job), source: r"C:\Datos\X".into(), ..Default::default() };
        tx.send(Event::Done(0, Err(MoveError::Cancelled))).unwrap();
        drop(tx);
        st.poll_run();
        let now = now(&st, &inputs, true, &Settings::default());
        assert_eq!((now.title, now.short.0.as_str()), ("Cancelado", "No se movió nada"));
        assert!(now.short.1.starts_with("X sigue en su sitio") && st.stopped.is_none());
    }

    #[test]
    fn the_pc_is_turned_off_only_if_everything_went_well() {
        let ok = |id| {
            let op = Operation { id, source: r"C:\X".into(), dest: r"D:\X".into(), kind: LinkKind::Junction, same_volume: false, stage: Stage::Done, created_dirs: vec![], error: None, bytes: 1, space_released: false, dest_volume: None, registered: false, in_master: false };
            Some(Ok((op, None)))
        };
        let run = |asked: bool, ends: Vec<Option<Finished>>| {
            let cargo = ends.iter().map(|_| Cargo { trip: Trip { source: r"C:\X".into(), dest: r"D:\X".into(), master: false }, bytes: 1, same_volume: false, steps: vec![] }).collect();
            let inputs = Inputs { trips: vec![], kind: LinkKind::Junction, opts: Default::default(), data: vec![] };
            let job = RunJob { inputs, rx: mpsc::channel().1, watch: Arc::default(), step: Arc::default(), kind: Arc::default(), cargo, at: 0, ends, rate: RefCell::default(), off: Cell::new(asked), asking: false };
            let mut st = MoveState { run: Some(job), ..Default::default() };
            st.poll_run();
            assert!(st.run.is_none());
            (st.take_off_due(), st.take_off_due())
        };
        assert_eq!(run(true, vec![ok(1), ok(2)]), (true, false), "una sola vez");
        assert!(!run(false, vec![ok(1)]).0, "no se pidió");
        assert!(!run(true, vec![Some(Err(MoveError::Cancelled))]).0);
        assert!(!run(true, vec![ok(1), Some(Err(MoveError::Cancelled))]).0);
        assert!(!run(true, vec![ok(1), None]).0, "se paró antes de la segunda");
    }

    #[test]
    fn the_steps_are_ticked_as_the_engine_goes() {
        use StepKind::*;
        let steps = |kinds: &[StepKind]| kinds.iter().map(|k| Step { kind: *k, title: format!("{k:?}"), detail: String::new() }).collect::<Vec<_>>();
        let trip = Trip { source: r"C:\X".into(), dest: r"D:\X".into(), master: false };
        let job = |kinds: &[StepKind]| RunJob {
            inputs: Inputs { trips: vec![], kind: LinkKind::Junction, opts: Default::default(), data: vec![] },
            rx: mpsc::channel().1,
            watch: Arc::default(),
            step: Arc::default(),
            kind: Arc::new(AtomicU8::new(NOT_STARTED)),
            cargo: vec![Cargo { trip: trip.clone(), bytes: 1, same_volume: false, steps: steps(kinds) }],
            at: 0,
            ends: vec![None],
            rate: RefCell::default(), off: Cell::default(),
            asking: false,
        };
        let seen = |job: &RunJob, stages: &[Stage]| {
            let mut out = vec![job.steps().1];
            for s in stages {
                if let Some(kind) = StepKind::of(*s) {
                    job.kind.store(kind as u8, Ordering::Relaxed);
                }
                out.push(job.steps().1);
            }
            out
        };
        // A otro disco, sin tener que crear la carpeta.
        let other = job(&[Copy, Check, Aside, Link, CheckLink, Original]);
        let all = [Stage::Copying, Stage::Verifying, Stage::RenamingCopy, Stage::SettingAside, Stage::Linking, Stage::VerifyingLink, Stage::Done];
        assert_eq!(seen(&other, &all), [0, 0, 1, 1, 2, 3, 4, 5]);
        // En el mismo disco, hasta el final: todos hechos.
        let same = job(&[Folder, Copy, Link, CheckLink]);
        assert_eq!(seen(&same, &[Stage::CreatingParent, Stage::Moving, Stage::Linking, Stage::VerifyingLink, Stage::Done]), [0, 0, 1, 2, 3, 4]);
        // Al volver atrás, sigue señalado el que falló.
        let bad = job(&[Copy, Check, Aside, Link, CheckLink, Original]);
        assert_eq!(seen(&bad, &[Stage::Copying, Stage::SettingAside, Stage::RolledBack]), [0, 0, 2, 2]);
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
        let done = |st: &mut MoveState| {
            let root = Path::new(&st.dest).parent().unwrap().to_path_buf();
            st.last_trip = Some(LastTrip { source: st.source.clone(), dest: st.dest.clone(), root });
        };
        done(&mut st);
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
        done(&mut st);
        st.start_over();
        assert_eq!(next(&mut st), r"E:\Otro");
        st.source = r"C:\X\Cuatro".into();
        assert_eq!(next(&mut st), r"E:\Otro\Cuatro");
        // Lo que se escribe a mano para la siguiente manda.
        done(&mut st);
        (st.source, st.dest) = (r"C:\X\Cinco".into(), r"F:\Mio".into());
        assert_eq!(next(&mut st), r"F:\Mio");
    }

    #[test]
    fn first_sentence_splits_title_and_detail() {
        assert_eq!(first_sentence("Discord está abierto. Ciérralo. Y repite."), ("Discord está abierto", "Ciérralo. Y repite."));
        assert_eq!(first_sentence(r"El origen C:\a.b no existe."), (r"El origen C:\a.b no existe", ""));
        assert_eq!(first_sentence(r"Contiene 1 enlace (p. ej. C:\a (x86)\b). Se copia."), ("Contiene 1 enlace", r"(p. ej. C:\a (x86)\b). Se copia."));
        assert_eq!(first_sentence(r"It contains 1 link (e.g. C:\a). It is copied."), ("It contains 1 link", r"(e.g. C:\a). It is copied."));
        assert_eq!(first_sentence(r"Ciérralo. Mira dentro (p. ej. C:\a)."), ("Ciérralo", r"Mira dentro (p. ej. C:\a)."));
    }
}
