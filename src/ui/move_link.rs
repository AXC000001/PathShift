//! Página «Mover carpeta»: qué mover y adónde, la revisión (preflight) que se hace sola, la
//! pregunta y el movimiento. Con dos o más carpetas, «Desde» pasa a ser una lista.

mod check;
mod notes;
mod now;
mod page;
mod plan;
mod run;
#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use eframe::egui;

use crate::tr;
use crate::app::SharedJournal;
use crate::core::LinkKind;
use crate::core::batch::{self, Event, Item, Known, Master, Trip};
use crate::core::i18n::t;
use crate::core::journal::Operation;
use crate::core::mover::MoveError;
use crate::core::preflight::{self, BACKUP_SUFFIX, Level, same_path, SpaceForecast, Step, with_suffix};
use crate::core::settings::{Settings, Shortcut};
use super::create_link::{not_folders, pick_folder, pick_folders};
use super::folder_list::{self, Aims, ListUi, Mark, Row};
use super::manager::Freeing;
use super::move_visual::{DestPreview, name_of};
use super::shortcuts::Side;
use super::taskbar::Progress;
use super::unblock::Unblock;

use check::{Checked, CheckJob, Inputs, resolved};
use notes::{moved_notes, Note, Tone};
pub use page::show;
use plan::first_sentence;
use run::{Cargo, end_mark, Ended, NOT_STARTED, RunJob};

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

/// ¿Sigue el original apartado, ocupando espacio?
fn has_backup(op: &Operation) -> bool {
    !op.same_volume && !op.space_released && with_suffix(&op.source, BACKUP_SUFFIX).is_dir()
}

/// `carpeta\nombre de source` (o solo la carpeta si aún no se eligió qué mover).
fn join_name(root: &Path, source: &Path) -> PathBuf {
    source.file_name().map_or_else(|| root.to_path_buf(), |name| root.join(name))
}

/// Lo que se le pide a «Mis enlaces».
pub enum ToLinks {
    /// Ir a verlos.
    See,
    /// Preguntar, sin salir de aquí, si se liberan estas operaciones.
    Free(Vec<u64>),
}
