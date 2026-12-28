//! Página «Mis enlaces»: operaciones hechas, estado del enlace, liberar espacio y deshacer.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

use eframe::egui;

use super::rate::Rate;
use super::link_groups::{self, Entry, Kind};
use super::stepper::{self, Choice};
use super::taskbar::Progress;
use super::{help, motion, theme, green, red, yellow};
use crate::app::{lock, SharedJournal};
use crate::core::awake::Awake;
use crate::core::batch::clean_name;
use crate::core::health::{self, Health};
use crate::core::journal::{Journal, Operation, Stage};
use crate::core::preflight::{self, with_suffix, BACKUP_SUFFIX};
use crate::core::safe_fs::REPLACED_SUFFIX;
use crate::core::settings::{LinksOrder, Settings};
use crate::core::i18n::t;
use crate::core::{count, human_bytes, mover, volume};
use crate::tr;

#[derive(Default)]
pub struct ManagerState {
    confirm: Option<Confirm>,
    job: Option<Job>,
    message: Option<(egui::Color32, String)>,
    /// Estado de cada enlace (por id de operación), calculado en `refresh`.
    health: HashMap<u64, Health>,
    checked: bool,
    search: super::find_links::FindState,
    /// Qué enlaces se ven. No se guarda: al abrir la app salen todos.
    shown: Shown,
    /// La fila abierta (id de operación): solo una a la vez.
    open: Option<u64>,
    /// Los grupos abiertos.
    groups: HashSet<Kind>,
    /// Los marcados para liberar.
    picked: HashSet<u64>,
    /// Se pidió liberar desde «Mover carpeta».
    elsewhere: bool,
    /// Los que ya no existen: ni el enlace ni los datos.
    gone: HashSet<u64>,
    /// El nombre que se está escribiendo para una carpeta maestra, y cuál es.
    rename: Option<(PathBuf, String)>,
    seen: Option<Seen>,
}

/// Lo que hay en el disco de cada operación. Mirarlo en cada fotograma frenaba el desplazamiento.
struct Seen {
    at: Instant,
    /// Cómo estaba el registro: si cambia, se mira otra vez.
    ops: Vec<(u64, Stage, bool)>,
    /// Las que tienen el original apartado.
    backup: HashSet<u64>,
    /// Las que otra posterior reemplazó.
    superseded: HashSet<u64>,
    left: HashMap<u64, Vec<PathBuf>>,
    /// Las que se pueden quitar del historial.
    finished: HashSet<u64>,
}

impl Seen {
    fn look(j: &Journal) -> Self {
        let ops = j.ops();
        let ids = |keep: &dyn Fn(&Operation) -> bool| ops.iter().filter(|o| keep(o)).map(|o| o.id).collect();
        Self {
            at: Instant::now(),
            ops: Self::key(j),
            backup: ids(&has_backup),
            superseded: ids(&|o| mover::superseded(j, o.id)),
            left: ops.iter().filter(|o| o.stage == Stage::Undone).map(|o| (o.id, mover::leftovers(o))).collect(),
            finished: ids(&mover::can_forget),
        }
    }

    fn key(j: &Journal) -> Vec<(u64, Stage, bool)> {
        j.ops().iter().map(|o| (o.id, o.stage, o.space_released)).collect()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Shown {
    #[default]
    All,
    Problems,
    /// Con respaldos o copias que se pueden quitar.
    ToFree,
}

/// Lo que se liberó desde otra página.
#[derive(Clone)]
pub enum Freeing {
    Working,
    Done(egui::Color32, String),
}

impl ManagerState {
    /// Al cambiar de idioma: quita los mensajes escritos en el anterior.
    pub fn forget_texts(&mut self) {
        self.message = None;
        self.search.forget_texts();
    }

    /// Recoge el resultado aunque se esté viendo otra página.
    pub fn poll(&mut self) {
        poll_job(self);
    }

    pub fn progress(&self) -> Option<Progress> {
        // Solo «Deshacer» copia datos y sabe cuánto falta.
        self.job.as_ref().map(|job| match job.action {
            Action::Undo | Action::UndoMany => Progress::of(job.copied.load(Ordering::Relaxed), job.total),
            _ => Progress::Unknown,
        })
    }

    pub fn is_busy(&self) -> bool {
        self.job.is_some()
    }

    /// Hay una pregunta delante.
    pub fn is_asking(&self) -> bool {
        self.confirm.is_some()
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
        let missing = |o: &&Operation| matches!(map.get(&o.id), Some(Health::SourceMissing { found }) if found.is_empty());
        self.gone = j.ops().iter().filter(missing).filter(|o| health::is_gone(o, volumes.get_or_insert_with(volume::mounted))).map(|o| o.id).collect();
        self.health = map;
        self.seen = Some(Seen::look(&j));
        self.checked = true;
    }

    /// Pregunta si se liberan esos respaldos (desde la pantalla de «Listo»).
    /// La respuesta, el avance y el resultado salen en esa página (`confirm_window`, `freeing`).
    /// Devuelve si se pudo: con otra tarea en marcha, no.
    pub fn ask_release(&mut self, journal: &SharedJournal, ids: &[u64]) -> bool {
        let Some(j) = journal.try_lock().ok().filter(|_| self.job.is_none()) else { return false };
        let ops: Vec<Operation> = ids.iter().filter_map(|id| j.get(*id)).filter(|o| has_backup(o)).cloned().collect();
        self.message = None;
        self.confirm = Confirm::release(&ops);
        self.elsewhere = self.confirm.is_some();
        true
    }

    /// Cómo va lo que se pidió liberar desde «Mover carpeta».
    pub fn freeing(&self) -> Option<Freeing> {
        if !self.elsewhere {
            return None;
        }
        match (&self.job, &self.message) {
            (Some(_), _) => Some(Freeing::Working),
            (None, Some((color, text))) => Some(Freeing::Done(*color, text.clone())),
            (None, None) => None,
        }
    }

    /// Esa página ya habla de otra cosa. Lo que se pregunta en «Mis enlaces» no se toca.
    pub fn stop_telling(&mut self) {
        if std::mem::take(&mut self.elsewhere) {
            self.confirm = None;
        }
    }

    /// Vuelve a mirar el disco si algo cambió o ya hace un rato, pero no mientras se desplaza la página.
    fn look(&mut self, j: &Journal, scrolling: bool) {
        let fresh = self.seen.as_ref().is_some_and(|s| (scrolling || s.at.elapsed() < Duration::from_secs(2)) && s.ops == Seen::key(j));
        if !fresh {
            self.seen = Some(Seen::look(j));
        }
    }

    /// ¿Sigue su original apartado? Según la última mirada.
    fn backup(&self, op: &Operation) -> bool {
        self.seen.as_ref().is_some_and(|s| s.backup.contains(&op.id))
    }

    /// ¿Se puede liberar ya? Solo con el enlace funcionando.
    fn can_release(&self, op: &Operation) -> bool {
        self.backup(op) && self.health.get(&op.id).is_some_and(Health::is_ok)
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
    /// Apartar la carpeta que ocupó el sitio del enlace y volver a ponerlo.
    Relink,
    /// Cambiar el nombre de la carpeta maestra, con los enlaces de todo lo que guarda.
    Rename,
    /// Lo mismo, a varios de una vez.
    ReleaseMany,
    UndoMany,
    RepairMany,
}

struct Confirm {
    action: Action,
    op: Operation,
    checked: bool,
    /// Para `Repair` y `Rename`: la ruta nueva.
    target: Option<PathBuf>,
    /// Para las acciones de varios: cada uno y, al reparar, la ruta nueva.
    many: Vec<(Operation, PathBuf)>,
}

impl Confirm {
    fn new(action: Action, op: &Operation) -> Self {
        Self {
            action,
            op: op.clone(),
            checked: false,
            target: None,
            many: Vec::new(),
        }
    }

    fn many(action: Action, many: Vec<(Operation, PathBuf)>) -> Option<Self> {
        let first = Self::new(action, &many.first()?.0);
        Some(Self { many, ..first })
    }

    /// Liberar uno o varios.
    fn release(ops: &[Operation]) -> Option<Self> {
        match ops {
            [one] => Some(Self::new(Action::ReleaseSpace, one)),
            _ => Self::many(Action::ReleaseMany, ops.iter().map(|o| (o.clone(), PathBuf::new())).collect()),
        }
    }

    fn repair(op: &Operation, target: &Path) -> Self {
        Self { target: Some(target.to_owned()), ..Self::new(Action::Repair, op) }
    }
}

/// Lo que se cuenta al terminar. `partial`: con alguno no se pudo.
struct Done {
    text: String,
    partial: bool,
}

struct Job {
    action: Action,
    rx: mpsc::Receiver<Result<Done, String>>,
    copied: Arc<AtomicU64>,
    total: u64,
    permanent: bool,
    rate: RefCell<Rate>,
}

/// Adónde llevan los botones de la página vacía.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Go {
    Move,
    Find,
}

/// Cuando aún no hay ningún enlace.
fn nothing_yet(ui: &mut egui::Ui) -> Option<Go> {
    let c = theme::colors();
    let mut go = None;
    ui.add_space(theme::GAP);
    ui.vertical_centered(|ui| {
        ui.label(egui::RichText::new(egui_phosphor::regular::LINK).size(44.0).color(c.text_weak));
        ui.add_space(4.0);
        ui.label(egui::RichText::new(t("Todavía no hay enlaces", "No links yet")).font(theme::strong_font(theme::SIZE_BODY)).color(c.text));
        ui.label(egui::RichText::new(t("Mueve una carpeta pesada a otro disco y aparecerá aquí.", "Move a heavy folder to another drive and it will show up here.")).size(theme::SIZE_SMALL).color(c.text_weak));
    });
    ui.add_space(theme::GAP - 4.0);
    theme::centered_row(ui, "nothing", |ui| {
        if ui.add(theme::suggested(t("Mover carpeta", "Move folder"))).clicked() {
            go = Some(Go::Move);
        }
        if ui.add(theme::button(t("Buscar los que ya tengas", "Find the ones you already have"))).clicked() {
            go = Some(Go::Find);
        }
    });
    ui.add_space(theme::GAP);
    go
}

/// Devuelve si hay que ir a otra página.
pub fn show(ui: &mut egui::Ui, st: &mut ManagerState, journal: Option<&SharedJournal>, cfg: &Settings, order: &mut LinksOrder) -> Option<Go> {
    theme::header(ui, t("Mis enlaces", "My links"), "", |ui| {
        if ui
            .add_enabled(st.job.is_none(), theme::button(t("Revisar", "Check")))
            .on_hover_text(t("Comprueba otra vez que cada enlace funciona.", "Checks again that every link works."))
            .clicked()
        {
            st.checked = false;
        }
    });

    poll_job(st);
    if st.job.is_none() {
        st.elsewhere = false; // aquí ya se ve cómo quedó
    }
    let Some(journal) = journal else {
        ui.colored_label(red(), t("No se pudo abrir el registro de operaciones.", "The operations log could not be opened."));
        return None;
    };
    if !st.checked && st.job.is_none() {
        st.refresh(journal);
    }

    if let Some(job) = &st.job {
        show_progress(ui, job);
        motion::keep_lines(ui.ctx(), ("links", view(st, *order)));
        return None; // el journal está ocupado mientras tanto
    }
    help::notice(ui, "message", st.message.as_ref().map(|(c, m)| (*c, m.as_str(), *c != green())), (0.0, 8.0));

    let ops: Vec<(Operation, bool)> = match journal.try_lock() {
        Ok(j) => {
            st.look(&j, ui.input(|i| i.time_since_last_scroll()) < 0.5);
            let old = st.seen.as_ref().map(|s| &s.superseded);
            j.ops().iter().rev().map(|o| (o.clone(), old.is_some_and(|s| s.contains(&o.id)))).collect()
        }
        Err(_) => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(t("Hay otra operación en curso…", "Another operation is in progress…"));
            });
            ui.ctx().request_repaint_after(Duration::from_millis(250));
            motion::keep_lines(ui.ctx(), ("links", view(st, *order)));
            return None;
        }
    };
    let (mut rows, history) = split(ops, |o| st.seen.as_ref().and_then(|s| s.left.get(&o.id)).cloned().unwrap_or_default());
    // Los que ya no existen no son enlaces: salen aparte, en un aviso.
    let mut gone = Vec::new();
    rows.retain(|r| {
        let lost = st.gone.contains(&r.op.id);
        gone.extend(lost.then(|| r.op.clone()));
        !lost
    });
    let before = view(st, *order);
    if rows.len() > 1 {
        list_options(ui, st, &rows, order);
    } else {
        // Sin selector a la vista no puede quedar un filtro puesto.
        st.shown = Shown::All;
    }
    let view = view(st, *order);
    if view != before {
        theme::page_to_top(ui);
    }
    sort_rows(&mut rows, *order);

    let (mut forget, mut go) = (None, None);
    theme::page_turn(ui, "links", view, "links", |ui| {
        // Lo que necesita atención, arriba (el orden de cada grupo no cambia).
        let visible: Vec<&Row> = rows.iter().filter(|r| is_shown(r, st.shown, &st.health, st.backup(&r.op))).collect();
        let free: Vec<&Operation> = visible.iter().map(|r| &r.op).filter(|o| st.can_release(o)).collect();
        st.picked.retain(|id| free.iter().any(|o| o.id == *id));
        // Con uno solo basta el botón de su fila.
        let ticks = free.len() > 1;
        show_totals(ui, st, rows.iter().map(|r| &r.op), &free, cfg.permanent_delete());
        let lost = if st.shown == Shown::ToFree { &[][..] } else { &gone[..] };
        let quit = motion::swap(ui, ("gone", view), lost.len(), |ui| if lost.is_empty() { None } else { gone_notice(ui, st, lost) });
        if quit.is_some() {
            forget = quit;
        }
        let nothing = rows.is_empty() && gone.is_empty();
        go = motion::swap(ui, "nothing_yet", nothing, |ui| if nothing { nothing_yet(ui) } else { None });
        let none = visible.is_empty() && !rows.is_empty() && (gone.is_empty() || st.shown == Shown::ToFree);
        let none = none.then(|| match st.shown {
            Shown::ToFree => t("No hay espacio por liberar.", "There is no space to free."),
            _ => t("Ningún enlace con problemas.", "No links with problems."),
        });
        motion::swap(ui, ("none_shown", view), none, |ui| {
            if let Some(text) = none {
                theme::help(ui, text);
            }
        });
        let all = link_groups::entries(&visible, |r| r.op.clone(), *order);
        let (urgent, fine): (Vec<_>, Vec<_>) = all.into_iter().partition(|e| e.rows.iter().any(|r| needs_attention(r, &st.health)));
        let key = |e: &Entry<&Row>| e.kind.as_ref().map_or_else(|| egui::Id::new(e.rows[0].op.id), egui::Id::new);
        let keys: Vec<_> = urgent.iter().chain(&fine).map(key).collect();
        let mut lines = motion::leaving(ui.ctx(), ("links", view), 0, &keys, theme::colors().bg);
        for (entry, key) in urgent.iter().chain(&fine).zip(&keys) {
            let look = Look { ticks, permanent: cfg.permanent_delete(), inside: None };
            let asked = lines.row(ui, *key, |ui| {
                let asked = match &entry.kind {
                    Some(kind) => group_row(ui, st, entry, kind, look),
                    None => link_row(ui, st, entry.rows[0], look),
                };
                theme::divider(ui);
                asked
            });
            if asked.is_some() {
                forget = asked;
            }
        }
        lines.end(ui);
        if st.shown == Shown::All && !history.is_empty() {
            if let Some(f) = show_history(ui, &mut st.open, &history, st.seen.as_ref().map(|s| &s.finished)) {
                forget = Some(f);
            }
        }
    });
    match forget {
        Some(Forget::Unregister(id)) => {
            st.message = Some(match mover::unregister(&mut lock(journal), id) {
                Ok(()) => (
                    green(),
                    t("\u{E184} Ya no se vigila ese enlace. El enlace y tus datos siguen igual.", "\u{E184} That link is no longer watched. The link and your data stay the same.").to_owned(),
                ),
                Err(e) => (red(), format!("\u{E4F8} {e}")),
            });
            st.checked = false;
        }
        Some(Forget::Gone(ids)) => {
            st.message = Some(match health::forget_gone(&mut lock(journal), &ids) {
                Ok(n) => (
                    green(),
                    tr!(
                        "\u{E184} {} de la lista. No se borró ningún archivo.", "\u{E184} {} from the list. No file was deleted.",
                        if n == 1 { t("Quitado 1 enlace", "Removed 1 link").to_owned() } else { tr!("Quitados {n} enlaces", "Removed {n} links") }
                    ),
                ),
                Err(e) => (red(), format!("\u{E4F8} {e}")),
            });
            st.checked = false;
        }
        Some(Forget::All(ids)) => {
            let mut j = lock(journal);
            let result = ids.iter().try_for_each(|id| mover::forget(&mut j, *id));
            st.message = Some(match result {
                Ok(()) => (
                    green(),
                    tr!(
                        "\u{E184} Historial limpio: se quitaron {}. Tus archivos no se tocaron.", "\u{E184} History cleared: {} removed. Your files were not touched.",
                        count(ids.len() as u64, t("operación", "operation"), t("operaciones", "operations"))
                    ),
                ),
                Err(e) => (red(), format!("\u{E4F8} {e}")),
            });
        }
        Some(Forget::One(id)) => {
            st.message = Some(match mover::forget(&mut lock(journal), id) {
                Ok(()) => (green(), t("\u{E184} Quitada del historial. Tus archivos no se tocaron.", "\u{E184} Removed from the history. Your files were not touched.").to_owned()),
                Err(e) => (red(), format!("\u{E4F8} {e}")),
            });
        }
        None => {}
    }

    confirm_window(ui.ctx(), st, journal, cfg);
    go
}

impl ManagerState {
    /// Un atajo usado en «Buscar enlaces».
    pub fn search_in(&mut self, path: &Path) {
        self.search.set_root(path);
    }
}

/// Página «Buscar enlaces».
pub fn show_search(ui: &mut egui::Ui, st: &mut ManagerState, journal: Option<&SharedJournal>) {
    let help = t(
        "Encuentra enlaces que no hizo PathShift, para vigilarlos y repararlos como los tuyos.",
        "Finds links that PathShift did not make, to watch and repair them like yours.",
    );
    theme::header(ui, t("Buscar enlaces", "Find links"), help, |_| {});
    let Some(journal) = journal else {
        ui.colored_label(red(), t("No se pudo abrir el registro de operaciones.", "The operations log could not be opened."));
        return;
    };
    // Con una operación en marcha el registro está ocupado: buscar bloquearía la ventana.
    if st.job.is_some() || journal.try_lock().is_err() {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(t("Hay otra operación en curso…", "Another operation is in progress…"));
        });
        ui.ctx().request_repaint_after(Duration::from_millis(250));
        return;
    }
    theme::page_scroll(ui, "find", |ui| {
        if super::find_links::show(ui, &mut st.search, journal) {
            st.refresh(journal);
        }
    });
}

/// Lo que se sacó de un disco con las operaciones que siguen enlazadas.
#[derive(Debug, PartialEq, Eq)]
struct Moved {
    drive: String,
    bytes: u64,
    folders: u64,
    /// Parte que aún ocupa sitio en ese disco como respaldo (`.bak`).
    pending: u64,
}

/// Suma por disco de origen las carpetas movidas a OTRO disco que siguen
/// enlazadas (ni registradas, ni deshechas, ni en el mismo disco).
fn moved_totals<'a>(
    ops: impl IntoIterator<Item = &'a Operation>,
    has_backup: impl Fn(&Operation) -> bool,
) -> Vec<Moved> {
    let mut out: Vec<Moved> = Vec::new();
    for op in ops {
        if op.stage != Stage::Done || op.registered || op.same_volume {
            continue;
        }
        let drive = preflight::drive_label(&op.source);
        let i = match out.iter().position(|m| m.drive == drive) {
            Some(i) => i,
            None => {
                out.push(Moved { drive, bytes: 0, folders: 0, pending: 0 });
                out.len() - 1
            }
        };
        out[i].bytes += op.bytes;
        out[i].folders += 1;
        if has_backup(op) {
            out[i].pending += op.bytes;
        }
    }
    out
}

/// Qué se ve de la lista: cada filtro y cada orden es una página, que llega desde donde se eligió. Las filas no viajan
/// además a su nuevo sitio: serían dos animaciones a la vez.
fn view(st: &ManagerState, order: LinksOrder) -> usize {
    st.shown as usize * 8 + order as usize
}

/// Lo sacado de cada disco y, a la derecha, el botón que libera todo o lo marcado.
fn show_totals<'a>(ui: &mut egui::Ui, st: &mut ManagerState, ops: impl IntoIterator<Item = &'a Operation>, free: &[&Operation], permanent: bool) {
    let totals = moved_totals(ops, |op| st.backup(op));
    let button = free.len() > 1;
    motion::swap(ui, "totals", (totals.len(), button), |ui| {
        if !totals.is_empty() {
            totals_row(ui, st, &totals, free, permanent);
        }
    });
}

fn totals_row(ui: &mut egui::Ui, st: &mut ManagerState, totals: &[Moved], free: &[&Operation], permanent: bool) {
    let button = free.len() > 1;
    let picked: Vec<Operation> = free.iter().filter(|o| st.picked.is_empty() || st.picked.contains(&o.id)).map(|o| (*o).clone()).collect();
    let mut ask = false;
    theme::row_with(
        ui,
        "totals",
        |_| {},
        |ui| {
            if button {
                let size = human_bytes(picked.iter().map(|o| o.bytes).sum());
                let label = if st.picked.is_empty() { tr!("Liberar todo: {size}", "Free all: {size}") } else { tr!("Liberar seleccionados: {size}", "Free selected: {size}") };
                let look = if permanent { theme::danger(label) } else { theme::suggested(label) };
                let tip = t(
                    "Quita los respaldos de los enlaces que funcionan. Los que tienen problemas no se tocan.",
                    "Removes the backups of the links that work. The ones with problems are left alone.",
                );
                ask = ui.add(look).on_hover_text(tip).clicked();
            }
        },
        |ui| {
            for m in totals {
                let mut rest = tr!(
                    "sacados de {} en {}", "moved off {} in {}",
                    m.drive,
                    count(m.folders, t("carpeta", "folder"), t("carpetas", "folders"))
                );
                if m.pending > 0 && !button {
                    rest.push_str(&tr!(
                        ". Al liberar los respaldos recuperas {}", ". Free the backups to get back {}",
                        human_bytes(m.pending)
                    ));
                }
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().interact_size.y = 0.0;
                    ui.spacing_mut().item_spacing.x = 4.0;
                    ui.label(egui::RichText::new(human_bytes(m.bytes)).color(theme::colors().teal));
                    ui.label(egui::RichText::new(rest).size(theme::SIZE_SMALL).color(theme::colors().text_weak));
                });
            }
        },
    );
    ui.add_space(8.0);
    if ask {
        st.confirm = Confirm::release(&picked);
    }
}

/// «4 enlaces ya no existen  [Quitar de la lista]». Al pulsarlo dice cuáles son.
fn gone_notice(ui: &mut egui::Ui, st: &mut ManagerState, gone: &[Operation]) -> Option<Forget> {
    let mut forget = None;
    let title = if gone.len() == 1 { t("1 enlace ya no existe", "1 link no longer exists").to_owned() } else { tr!("{} enlaces ya no existen", "{} links no longer exist", gone.len()) };
    let kind = Kind::Name(String::new());
    let open = st.groups.contains(&kind);
    let c = theme::colors();
    egui::Frame::none().fill(c.control).stroke(egui::Stroke::new(1.0_f32, c.border)).rounding(theme::RADIUS).inner_margin(egui::Margin::symmetric(4.0, 12.0)).show(ui, |ui| {
        let pressed = theme::fold_row(
            ui,
            "gone",
            Some(open),
            &title,
            (theme::colors().text_weak, egui_phosphor::regular::GHOST),
            |ui| {
                let tip = t("Solo los quita de esta lista. No borra ningún archivo.", "It only removes them from this list. No file is deleted.");
                if ui.add(theme::button(t("Quitar de la lista", "Remove from the list"))).on_hover_text(tip).clicked() {
                    forget = Some(Forget::Gone(gone.iter().map(|o| o.id).collect()));
                }
            },
            |ui| {
                theme::slide(ui, &title);
                theme::help(ui, t("Ni el enlace ni sus archivos están ya donde los dejó PathShift.", "Neither the link nor its files are where PathShift left them."));
            },
        );
        if pressed {
            toggle(&mut st.groups, &kind);
        }
        theme::unfold(ui, "gone", st.groups.contains(&kind), |ui| {
            ui.add_space(8.0);
            egui::Frame::none().inner_margin(egui::Margin::symmetric(10.0, 0.0)).show(ui, |ui| {
                for op in gone {
                    theme::slide(ui, folder_name(op));
                    theme::slide(ui, small(tr!("El enlace estaba en {} y los archivos en {}", "The link was at {} and the files at {}", op.source.display(), op.dest.display())));
                }
            });
        });
    });
    ui.add_space(12.0);
    forget
}

fn small(text: String) -> egui::RichText {
    egui::RichText::new(text).size(theme::SIZE_SMALL).color(theme::colors().text_weak)
}

fn toggle<T: std::hash::Hash + Eq + Clone>(set: &mut HashSet<T>, one: &T) {
    if !set.remove(one) {
        set.insert(one.clone());
    }
}

/// Entradas que el usuario pidió sacar del registro.
enum Forget {
    /// «Dejar de vigilar» un enlace registrado.
    Unregister(u64),
    /// Los que ya no existen.
    Gone(Vec<u64>),
    /// «Quitar del historial» una operación terminada.
    One(u64),
    /// «Limpiar historial».
    All(Vec<u64>),
}

/// Una fila de la lista: la operación y las copias sobrantes que deja en disco.
struct Row {
    op: Operation,
    /// Solo en operaciones deshechas.
    left: Vec<PathBuf>,
}

/// Separa los enlaces (y lo que aún pide algo) del historial: operaciones
/// deshechas o revertidas que ya no tienen nada que gestionar.
/// `ops` trae cada operación y si otra posterior la reemplazó.
fn split(ops: Vec<(Operation, bool)>, leftovers: impl Fn(&Operation) -> Vec<PathBuf>) -> (Vec<Row>, Vec<Operation>) {
    let (mut rows, mut history) = (Vec::new(), Vec::new());
    for (op, superseded) in ops {
        let left = if op.stage == Stage::Undone && !superseded { leftovers(&op) } else { Vec::new() };
        if matches!(op.stage, Stage::Undone | Stage::RolledBack) && left.is_empty() {
            history.push(op);
        } else {
            rows.push(Row { op, left });
        }
    }
    (rows, history)
}

/// ¿Hay que enseñar algo más que la fila? (enlace con problemas, a medias o con sobrantes)
fn needs_attention(row: &Row, health: &HashMap<u64, Health>) -> bool {
    row.op.stage != Stage::Done || health.get(&row.op.id).is_some_and(|h| !h.is_ok())
}

/// ¿Sigue el original apartado, ocupando espacio? Mira el disco: al dibujar, `ManagerState::backup`.
fn has_backup(op: &Operation) -> bool {
    op.stage == Stage::Done && !op.registered && !op.same_volume && with_suffix(&op.source, BACKUP_SUFFIX).is_dir()
}

fn is_shown(row: &Row, shown: Shown, health: &HashMap<u64, Health>, backup: bool) -> bool {
    match shown {
        Shown::All => true,
        // Una deshecha con copias sobrantes funciona bien: solo ocupa espacio.
        Shown::Problems => row.op.stage != Stage::Undone && needs_attention(row, health),
        Shown::ToFree => backup || !row.left.is_empty(),
    }
}

/// Ordena la lista, que llega con lo más reciente primero (y así quedan los empates).
fn sort_rows(rows: &mut [Row], order: LinksOrder) {
    let name = |r: &Row| folder_name(&r.op).to_lowercase();
    match order {
        LinksOrder::Recent => {}
        LinksOrder::Name => rows.sort_by_cached_key(name),
        LinksOrder::Size => rows.sort_by_key(|r| std::cmp::Reverse(r.op.bytes)),
        LinksOrder::Drive => rows.sort_by_cached_key(|r| (preflight::drive_label(&r.op.dest), name(r))),
    }
}

/// «Mostrar» y «Ordenar por», en una línea si caben.
fn list_options(ui: &mut egui::Ui, st: &mut ManagerState, rows: &[Row], order: &mut LinksOrder) {
    const WIDTH: f32 = stepper::WIDTH;
    let count = |shown| rows.iter().filter(|r| is_shown(r, shown, &st.health, st.backup(&r.op))).count();
    let filters = [
        (Shown::All, t("Todos", "All")),
        (Shown::Problems, t("Con problemas", "With problems")),
        (Shown::ToFree, t("Por liberar", "To free up")),
    ]
    .map(|(v, name)| Choice::new(v, format!("{name} · {}", count(v))));
    let orders = [
        (LinksOrder::Recent, t("Más reciente", "Most recent")),
        (LinksOrder::Name, t("Nombre", "Name")),
        (LinksOrder::Size, t("Tamaño", "Size")),
        (LinksOrder::Drive, t("Disco de destino", "Destination drive")),
    ]
    .map(|(v, name)| Choice::new(v, name));
    let (show, sort) = (t("Mostrar", "Show"), t("Ordenar por", "Sort by"));
    theme::card(ui, None, |ui| {
        let wide = ui.available_width() >= 2.0 * WIDTH + 200.0;
        // Pegado al borde derecho, como los botones de cada fila.
        let right = egui::Layout::right_to_left(egui::Align::Center);
        let mut filter = |ui: &mut egui::Ui| {
            if let Some(v) = stepper::show(ui, show, WIDTH, st.shown, &filters) {
                st.shown = v;
            }
        };
        let mut sorter = |ui: &mut egui::Ui| {
            if let Some(v) = stepper::show(ui, sort, WIDTH, *order, &orders) {
                *order = v;
            }
        };
        if wide {
            ui.horizontal(|ui| {
                ui.label(show);
                filter(ui);
                ui.with_layout(right, |ui| {
                    sorter(ui);
                    ui.label(sort);
                });
            });
        } else {
            ui.horizontal(|ui| {
                ui.label(show);
                ui.with_layout(right, filter);
            });
            ui.horizontal(|ui| {
                ui.label(sort);
                ui.with_layout(right, sorter);
            });
        }
    });
    ui.add_space(theme::GAP);
}

/// Nombre de la carpeta, para el título de la fila.
fn folder_name(op: &Operation) -> String {
    op.source
        .file_name()
        .map_or_else(|| op.source.display().to_string(), |n| n.to_string_lossy().into_owned())
}

/// Lo que sale debajo de una fila abierta: dónde está cada cosa y, con `actions`, qué se puede hacer.
fn details(ui: &mut egui::Ui, op: &Operation, note: &str, actions: impl FnOnce(&mut egui::Ui)) {
    ui.add_space(8.0);
    ui.scope(|ui| {
        theme::card(ui, None, |ui| {
            let aside = health::set_aside(&op.source);
            let aside = aside.iter().map(|p| (p, t("Apartada", "Set aside")));
            let link = if op.stage == Stage::Done { t("Enlace", "Link") } else { t("Origen", "Source") };
            for (path, label) in [(&op.source, link), (&op.dest, t("Archivos", "Files"))].into_iter().chain(aside) {
                path_line(ui, label, path);
            }
            ui.add_space(4.0);
            actions(ui);
            if !note.is_empty() {
                theme::help(ui, note);
            }
        });
    });
}

/// «Enlace   C:\…   [Ver]». El botón solo si la ruta existe (si no, el Explorador abriría otra carpeta).
fn path_line(ui: &mut egui::Ui, label: &str, path: &Path) {
    ui.horizontal(|ui| {
        ui.allocate_ui_with_layout(egui::vec2(80.0, theme::CONTROL_H), egui::Layout::left_to_right(egui::Align::Center), |ui| {
            ui.set_min_width(80.0);
            ui.label(egui::RichText::new(label).size(theme::SIZE_SMALL).color(theme::colors().text_weak));
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if std::fs::symlink_metadata(path).is_ok()
                && ui.add(theme::button(t("Ver", "Show"))).on_hover_text(super::explorer_hint()).clicked()
            {
                super::show_in_explorer(path);
            }
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| theme::slide(ui, path.display().to_string()));
        });
    });
}

/// Un botón y, a su lado, qué hace.
fn action_line(ui: &mut egui::Ui, enabled: bool, label: &str, what: &str) -> bool {
    ui.horizontal(|ui| {
        let clicked = ui.add_enabled(enabled, theme::button(label)).clicked();
        theme::help(ui, what);
        clicked
    })
    .inner
}

/// Cómo se dibuja una fila.
#[derive(Clone, Copy)]
struct Look<'a> {
    /// En la lista hay casillas.
    ticks: bool,
    permanent: bool,
    /// Está dentro de este grupo.
    inside: Option<&'a Kind>,
}

/// Varios enlaces en una fila; al abrirla salen, cada uno con lo suyo.
fn group_row(ui: &mut egui::Ui, st: &mut ManagerState, entry: &Entry<&Row>, kind: &Kind, look: Look) -> Option<Forget> {
    let ops: Vec<&Operation> = entry.rows.iter().map(|r| &r.op).collect();
    let (first, n) = (ops[0], ops.len());
    let master = first.master().filter(|_| matches!(kind, Kind::Master(_)));
    let name = master.and_then(Path::file_name).map_or_else(|| folder_name(first), |n| n.to_string_lossy().into_owned());
    let bad = entry.rows.iter().filter(|r| needs_attention(r, &st.health)).count();
    let free: Vec<Operation> = ops.iter().filter(|o| st.can_release(o)).map(|o| (*o).clone()).collect();
    let repairs: Vec<(Operation, PathBuf)> = ops.iter().filter_map(|o| Some(((*o).clone(), st.health.get(&o.id)?.repair_targets().first()?.clone()))).collect();
    let undo: Vec<(Operation, PathBuf)> =
        ops.iter().filter(|o| !o.registered && st.health.get(&o.id).is_some_and(Health::is_ok)).map(|o| ((*o).clone(), PathBuf::new())).collect();

    let detail = match master {
        Some(m) => tr!("Carpeta maestra con {n} carpetas, en {}", "Master folder with {n} folders, at {}", m.display()),
        None => tr!("{n} carpetas con el mismo nombre", "{n} folders with the same name"),
    };
    let icon = match (bad, master) {
        (1.., _) => (yellow(), "\u{E4E0}"),
        (_, Some(_)) => (theme::colors().accent_hover, egui_phosphor::regular::FOLDERS),
        _ => (theme::colors().accent_hover, egui_phosphor::regular::STACK),
    };
    let picked = free.iter().filter(|o| st.picked.contains(&o.id)).count();
    let tick = look.ticks.then(|| {
        let on = if picked == 0 { Some(false) } else { (picked == free.len()).then_some(true) };
        (!free.is_empty()).then(|| theme::Tick { on, name: tr!("Elegir todo {name}", "Select all of {name}") })
    });
    let pressed = theme::ticked_row(
        ui,
        kind,
        Some(st.groups.contains(kind)),
        &name,
        tick,
        icon,
        |ui| {
            if !repairs.is_empty() {
                if ui.add(theme::suggested(tr!("Reparar {}", "Repair {}", repairs.len()))).clicked() {
                    st.confirm = Confirm::many(Action::RepairMany, repairs.clone());
                }
            } else if !free.is_empty() && ui.add(recycle(&tr!("Liberar {}", "Free {}", free.len()), look.permanent)).on_hover_text(t("Quita los respaldos de este grupo.", "Removes the backups of this group.")).clicked() {
                st.confirm = Confirm::release(&free);
            }
            ui.label(small(human_bytes(ops.iter().map(|o| o.bytes).sum())));
        },
        |ui| {
            theme::slide(ui, &name);
            if bad > 0 {
                let what = if bad == 1 { t("1 con problemas", "1 with problems").to_owned() } else { tr!("{bad} con problemas", "{bad} with problems") };
                theme::slide(ui, small(format!("{what}. {detail}")).color(yellow()));
            } else {
                theme::slide(ui, small(detail));
            }
        },
    );
    if pressed.row {
        toggle(&mut st.groups, kind);
    }
    if pressed.tick {
        // Con parte marcada, un clic marca el resto.
        for o in &free {
            if picked == free.len() { st.picked.remove(&o.id) } else { st.picked.insert(o.id) };
        }
    }
    let open = st.groups.contains(kind);
    theme::unfold(ui, kind, open, |ui| {
        let mut forget = None;
        egui::Frame::none().inner_margin(egui::Margin { left: 28.0, ..Default::default() }).show(ui, |ui| {
            for row in &entry.rows {
                theme::divider(ui);
                forget = link_row(ui, st, row, Look { inside: Some(kind), ..look }).or(forget.take());
            }
            if undo.len() < 2 && master.is_none() {
                return;
            }
            theme::divider(ui);
            egui::Frame::none().inner_margin(egui::Margin::symmetric(10.0, 0.0)).show(ui, |ui| {
                if let Some(master) = master {
                    rename_line(ui, st, first, master);
                }
                if undo.len() > 1 {
                    let size = human_bytes(undo.iter().map(|(o, _)| o.bytes).sum());
                    let what = tr!("Regresa {size} a su sitio y quita esos enlaces.", "Brings {size} back and removes those links.");
                    if action_line(ui, true, &tr!("Deshacer las {}", "Undo all {}", undo.len()), &what) {
                        st.confirm = Confirm::many(Action::UndoMany, undo.clone());
                    }
                }
            });
        });
        forget
    })
    .flatten()
}

/// Devuelve qué quitar del registro, si se pidió en el menú.
fn link_row(ui: &mut egui::Ui, st: &mut ManagerState, row: &Row, look: Look) -> Option<Forget> {
    let permanent = look.permanent;
    let op = &row.op;
    let mut forget = None;
    let health = (op.stage == Stage::Done)
        .then(|| st.health.get(&op.id).cloned().unwrap_or_else(|| health::check(op, &[])));
    let ok = health.as_ref().is_some_and(Health::is_ok);
    let bak = with_suffix(&op.source, BACKUP_SUFFIX);
    let has_bak = st.backup(op);

    let (color, detail) = match &health {
        Some(h) => health_text(op, h),
        None if op.stage == Stage::Undone => {
            let list: Vec<String> = row.left.iter().map(|p| p.display().to_string()).collect();
            (yellow(), tr!("Deshecha. Quedan copias sobrantes ocupando espacio en {}", "Undone. Leftover copies are still using space at {}", list.join(", ")))
        }
        None => (yellow(), t("Quedó a medias. Usa «Revertir» en el aviso de arriba.", "It was left unfinished. Use «Revert» in the notice above.").to_owned()),
    };
    let icon = if ok {
        (color, "\u{E184}")
    } else if color == red() {
        (color, "\u{E4F8}")
    } else {
        (color, "\u{E4E0}")
    };
    let repairs = health.as_ref().map(Health::repair_targets).unwrap_or_default();

    let name = folder_name(op);
    let open = st.open == Some(op.id);
    let free = has_bak && ok;
    let tick = look.ticks.then(|| free.then(|| theme::Tick { on: Some(st.picked.contains(&op.id)), name: tr!("Elegir {}", "Select {}", op.source.display()) }));
    let pressed = theme::ticked_row(
        ui,
        op.id,
        Some(open),
        &name,
        tick,
        icon,
        |ui| {
            // Un solo botón por fila: lo siguiente que conviene hacer.
            if let Some(target) = repairs.first() {
                if ui
                    .add(theme::suggested(t("Reparar", "Repair")))
                    .on_hover_text(tr!(
                        "Apunta el enlace a {}. No mueve ni borra datos.", "Points the link to {}. No data is moved or deleted.",
                        target.display()
                    ))
                    .clicked()
                {
                    st.confirm = Some(Confirm::repair(op, target));
                }
            } else if health == Some(Health::SourceReplaced) && op.source.is_dir() && op.dest.is_dir() {
                if ui
                    .add(theme::suggested(t("Reparar", "Repair")))
                    .on_hover_text(t("Aparta la carpeta nueva, sin borrarla, y vuelve a poner el enlace.", "Sets the new folder aside, without deleting it, and puts the link back."))
                    .clicked()
                {
                    st.confirm = Some(Confirm::new(Action::Relink, op));
                }
            } else if op.stage == Stage::Undone {
                let how = if permanent {
                    t("Borra para siempre las copias sobrantes.", "Deletes the leftover copies forever.")
                } else {
                    t("Manda las copias sobrantes a la Papelera.", "Sends the leftover copies to the Recycle Bin.")
                };
                if ui.add(recycle(t("Quitar sobrantes", "Remove leftovers"), permanent)).on_hover_text(how).clicked() {
                    st.confirm = Some(Confirm::new(Action::DiscardLeftovers, op));
                }
            } else if has_bak {
                release_button(ui, st, op, &bak, ok, permanent);
            }
            let size = if op.registered { t("registrado", "registered").to_owned() } else { human_bytes(op.bytes) };
            ui.label(egui::RichText::new(size).size(theme::SIZE_SMALL).color(theme::colors().text_weak));
        },
        |ui| {
            match op.source.parent().filter(|_| look.inside.is_some()) {
                // Se llaman igual: lo que las distingue es de dónde son.
                Some(home) => theme::slide(ui, tr!("{name}, de {}", "{name}, from {}", home.display())),
                None => theme::slide(ui, &name),
            };
            let color = if ok { theme::colors().text_weak } else { color };
            let text = egui::RichText::new(&detail).size(theme::SIZE_SMALL).color(color);
            if ok {
                theme::slide(ui, text);
            } else {
                ui.add(egui::Label::new(text).wrap());
            }
        },
    );
    if pressed.tick {
        toggle(&mut st.picked, &op.id);
    }
    if pressed.row {
        st.open = (!open).then_some(op.id);
    }
    let open = st.open == Some(op.id);
    theme::unfold(ui, op.id, open, |ui| {
        if !ok {
            help::why(ui, &detail);
        }
        details(ui, op, &about(op, has_bak), |ui| {
            // La primera ya es el botón de la fila.
            for target in repairs.iter().skip(1) {
                if action_line(ui, true, t("Reparar", "Repair"), &tr!("Apunta el enlace a {}", "Points the link to {}", target.display())) {
                    st.confirm = Some(Confirm::repair(op, target));
                }
            }
            if op.registered {
                let what = t("Lo quita de esta lista. No toca el enlace ni tus datos.", "Removes it from this list. The link and your data are not touched.");
                if action_line(ui, true, t("Dejar de vigilar", "Stop watching"), what) {
                    forget = Some(Forget::Unregister(op.id));
                }
            } else if op.stage == Stage::Done && action_line(ui, ok, t("Deshacer", "Undo"), &undo_text(op, ok)) {
                st.confirm = Some(Confirm::new(Action::Undo, op));
            }
            // En un grupo, la maestra se renombra desde el grupo.
            let own = !matches!(look.inside, Some(Kind::Master(_))) && op.stage == Stage::Done;
            if let Some(master) = op.master().filter(|_| own) {
                rename_line(ui, st, op, master);
            }
        });
    });
    forget
}

/// «Carpeta maestra  [Google]  [Renombrar]».
fn rename_line(ui: &mut egui::Ui, st: &mut ManagerState, op: &Operation, master: &Path) {
    let now = master.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    if st.rename.as_ref().is_none_or(|(which, _)| which != master) {
        st.rename = Some((master.to_path_buf(), now.clone()));
    }
    let Some((_, text)) = &mut st.rename else { return };
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(t("Carpeta maestra", "Master folder")).size(theme::SIZE_SMALL).color(theme::colors().text_weak));
        let edit = egui::TextEdit::singleline(text).vertical_align(egui::Align::Center).margin(egui::vec2(10.0, 4.0));
        if theme::field(ui, egui::vec2(220.0_f32.min(ui.available_width() / 2.0), theme::CONTROL_H), edit).changed() {
            *text = clean_name(text);
        }
        let name = text.trim().trim_end_matches('.').to_owned();
        let tip = t("Cambia el nombre allí y rehace los enlaces de todo lo que guarda.", "Changes the name there and remakes the links of everything it holds.");
        if ui.add_enabled(!name.is_empty() && name != now, theme::button(t("Renombrar", "Rename"))).on_hover_text(tip).clicked() {
            st.confirm = Some(Confirm { target: Some(master.with_file_name(name)), ..Confirm::new(Action::Rename, op) });
        }
    });
}

/// Qué pasa al deshacer, dicho antes de pulsar.
fn undo_text(op: &Operation, ok: bool) -> String {
    if !ok {
        return t("Primero hay que reparar el enlace.", "The link has to be repaired first.").to_owned();
    }
    let drive = preflight::drive_label(&op.source);
    tr!("Regresa {} a {drive} y quita el enlace.", "Brings {} back to {drive} and removes the link.", human_bytes(op.bytes))
}

/// Botón que quita copias: en rojo si se borran para siempre.
fn recycle(label: &str, permanent: bool) -> motion::Button {
    if permanent { theme::danger(label) } else { theme::button(label.to_owned()) }
}

/// Línea informativa de la fila abierta: tipo de enlace y, si hace falta decirlo, qué pasó con el original.
/// El tamaño ya está en la fila.
fn about(op: &Operation, has_bak: bool) -> String {
    let note = if op.registered {
        t("no lo creó PathShift", "not created by PathShift")
    } else if has_bak || op.stage != Stage::Done {
        return op.kind.name().to_owned();
    } else if op.same_volume {
        t("mismo disco", "same drive")
    } else {
        t("respaldo ya liberado", "backup already freed")
    };
    format!("{} · {note}", op.kind.name())
}

fn release_button(ui: &mut egui::Ui, st: &mut ManagerState, op: &Operation, bak: &Path, ok: bool, permanent: bool) {
    let how = if permanent {
        t("Lo borra para siempre.", "It is deleted forever.")
    } else {
        t("Lo manda a la Papelera.", "It goes to the Recycle Bin.")
    };
    let hover = tr!(
        "El original sigue en {} ocupando unos {}. {how}", "The original is still at {} using about {}. {how}",
        bak.display(),
        human_bytes(op.bytes)
    );
    if ui
        .add_enabled(ok, recycle(t("Liberar espacio", "Free space"), permanent))
        .on_hover_text(hover)
        .on_disabled_hover_text(t("Primero hay que reparar el enlace.", "The link has to be repaired first."))
        .clicked()
    {
        st.confirm = Some(Confirm::new(Action::ReleaseSpace, op));
    }
}

/// Operaciones terminadas, plegadas. Devuelve qué quitar, si se pidió.
fn show_history(ui: &mut egui::Ui, opened: &mut Option<u64>, history: &[Operation], finished: Option<&HashSet<u64>>) -> Option<Forget> {
    let mut forget = None;
    let title = tr!(
        "Historial, {}", "History, {}",
        count(history.len() as u64, t("movimiento terminado", "finished move"), t("movimientos terminados", "finished moves"))
    );
    ui.visuals_mut().collapsing_header_frame = false;
    // De la cabecera de egui solo se usa la fila; lo de debajo se abre y se cierra como en el resto.
    let head = ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let title = egui::RichText::new(title).size(theme::SIZE_SMALL).color(theme::colors().text_weak);
        egui::CollapsingHeader::new(title).id_salt("history").default_open(false).show_unindented(ui, |_| {}).header_response.id
    });
    let open = egui::collapsing_header::CollapsingState::load(ui.ctx(), head.inner).is_some_and(|s| s.is_open());
    theme::unfold(ui, "history", open, |ui| {
            // Solo las que ya no dejan nada en disco se pueden quitar.
            let finished: Vec<u64> = history.iter().filter(|op| finished.is_some_and(|f| f.contains(&op.id))).map(|op| op.id).collect();
            let keys: Vec<_> = history.iter().map(|o| egui::Id::new(o.id)).collect();
            let mut lines = motion::leaving(ui.ctx(), "history", 0, &keys, theme::colors().bg);
            for op in history {
                lines.row(ui, egui::Id::new(op.id), |ui| {
                    let icon = if op.stage == Stage::Undone { "\u{E08A}" } else { "\u{E4F8}" };
                    let name = folder_name(op);
                    let open = *opened == Some(op.id);
                    let pressed = theme::fold_row(
                        ui,
                        op.id,
                        Some(open),
                        &name,
                        (theme::colors().text_weak, icon),
                        |_| {},
                        |ui| {
                            let what = if op.stage == Stage::Undone {
                                t("Deshecha: los datos volvieron a su sitio", "Undone: the data went back to its place")
                            } else {
                                t("Se revirtió: no se movió nada", "Rolled back: nothing was moved")
                            };
                            theme::slide(ui, &name);
                            theme::help(ui, what);
                        },
                    );
                    if pressed {
                        *opened = (!open).then_some(op.id);
                    }
                    theme::unfold(ui, op.id, *opened == Some(op.id), |ui| {
                        details(ui, op, "", |ui| {
                            let what = t("Solo lo quita de esta lista. No toca tus archivos.", "It only removes it from this list. Your files are not touched.");
                            if finished.contains(&op.id) && action_line(ui, true, t("Quitar del historial", "Remove from history"), what) {
                                forget = Some(Forget::One(op.id));
                            }
                        });
                    });
                    theme::divider(ui);
                });
            }
            lines.end(ui);
            if !finished.is_empty()
                && ui
                    .button(t("Limpiar historial", "Clear history"))
                    .on_hover_text(t("Solo vacía esta lista. No toca tus archivos.", "It only empties this list. Your files are not touched."))
                    .clicked()
            {
                forget = Some(Forget::All(finished));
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

/// Estado del enlace en una frase y su color (verde, ámbar o rojo).
fn health_text(op: &Operation, health: &Health) -> (egui::Color32, String) {
    let dst = op.dest.display();
    match health {
        Health::Ok => (green(), tr!("Ahora en {dst}", "Now at {dst}")),
        Health::TargetMissing { found, drive_present } => match found.first() {
            Some(now) if drive_of(now) != drive_of(&op.dest) => (
                yellow(),
                tr!(
                    "El disco{} cambió de letra: {} a {}", "The disk{} changed letter: {} to {}",
                    label_hint(op),
                    drive_of(&op.dest),
                    drive_of(now)
                ),
            ),
            Some(now) => (yellow(), tr!("Tus datos están ahora en {}", "Your data is now at {}", now.display())),
            None if !drive_present => (
                yellow(),
                tr!(
                    "El disco {}{} no está conectado. Conéctalo y pulsa «Revisar». Mientras tanto no abras \
                     la aplicación que usa esta carpeta: podría crear una nueva vacía.",
                    "Drive {}{} is not connected. Connect it and press «Check». Meanwhile do not open \
                     the application that uses this folder: it could create a new empty one.",
                    drive_of(&op.dest),
                    label_hint(op)
                ),
            ),
            None => (red(), tr!("No se encuentra {dst}: ¿se renombró, se movió o se borró?", "{dst} cannot be found: was it renamed, moved or deleted?")),
        },
        Health::SourceMissing { found } => match found.first() {
            Some(now) => (yellow(), tr!("El enlace desapareció, pero tus datos siguen en {}", "The link disappeared, but your data is still at {}", now.display())),
            None => (red(), tr!("El enlace desapareció y tampoco encuentro tus datos en {dst}", "The link disappeared and I cannot find your data at {dst} either")),
        },
        Health::SourceReplaced => (
            yellow(),
            tr!(
                "Un programa cambió el enlace por una carpeta nueva (suele pasar al actualizarse). \
                 Los datos que moviste siguen en {dst}",
                "A program replaced the link with a new folder (it often happens after an update). \
                 The data you moved is still at {dst}",
            ),
        ),
        Health::PointsElsewhere(now) => (
            yellow(),
            tr!(
                "El enlace ahora apunta a {}, no a {dst}. Alguien lo cambió; PathShift no lo toca.",
                "The link now points to {}, not to {dst}. Someone changed it; PathShift does not touch it.",
                now.display()
            ),
        ),
        Health::Other(e) => (red(), tr!("Problema con el enlace: {e}", "Problem with the link: {e}")),
    }
}

fn drive_of(p: &Path) -> String {
    p.components()
        .next()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// La pregunta antes de tocar nada.
pub fn confirm_window(ctx: &egui::Context, st: &mut ManagerState, journal: &SharedJournal, cfg: &Settings) {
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
            t("¿Liberar espacio?", "Free space?"),
            t("Comprobé que la aplicación funciona bien con los datos movidos", "I checked that the application works fine with the moved data"),
            t("\u{E4A6} Mandar a la Papelera", "\u{E4A6} Send to the Recycle Bin"),
        ),
        Action::Undo => (
            t("¿Deshacer?", "Undo?"),
            t("Cerré la aplicación que usa esta carpeta", "I closed the application that uses this folder"),
            t("\u{E08A} Deshacer", "\u{E08A} Undo"),
        ),
        Action::DiscardLeftovers => (
            t("¿Mandar sobrantes a la Papelera?", "Send leftovers to the Recycle Bin?"),
            t("Comprobé que la aplicación funciona bien tras deshacer", "I checked that the application works fine after undoing"),
            t("\u{E4A6} Mandar a la Papelera", "\u{E4A6} Send to the Recycle Bin"),
        ),
        Action::Repair => (
            t("¿Reparar el enlace?", "Repair the link?"),
            t("Cerré la aplicación que usa esta carpeta", "I closed the application that uses this folder"),
            t("\u{E5D4} Reparar", "\u{E5D4} Repair"),
        ),
        Action::Relink => (
            t("¿Volver a poner el enlace?", "Put the link back?"),
            t("Cerré la aplicación que usa esta carpeta", "I closed the application that uses this folder"),
            t("Reparar", "Repair"),
        ),
        Action::Rename => (
            t("¿Renombrar la carpeta maestra?", "Rename the master folder?"),
            t("Cerré las aplicaciones que usan lo que hay dentro", "I closed the applications that use what is inside"),
            t("Renombrar", "Rename"),
        ),
        Action::ReleaseMany => (
            t("¿Liberar espacio?", "Free space?"),
            t("Comprobé que estos programas funcionan bien con los datos movidos", "I checked that these programs work fine with the moved data"),
            t("\u{E4A6} Mandar a la Papelera", "\u{E4A6} Send to the Recycle Bin"),
        ),
        Action::UndoMany => (
            t("¿Deshacer todas?", "Undo all of them?"),
            t("Cerré las aplicaciones que usan estas carpetas", "I closed the applications that use these folders"),
            t("\u{E08A} Deshacer", "\u{E08A} Undo"),
        ),
        Action::RepairMany => (
            t("¿Reparar los enlaces?", "Repair the links?"),
            t("Cerré las aplicaciones que usan estas carpetas", "I closed the applications that use these folders"),
            t("Reparar", "Repair"),
        ),
    };
    let (mut start, mut cancel) = (false, false);

    let shown = egui::Window::new(title)
        .collapsible(false)
        .resizable(false)
        .constrain_to(theme::room(ctx))
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            ui.set_width(560.0); // ancho fijo: con un máximo, la ventana "tiembla"
            let op = &c.op;
            if !c.many.is_empty() {
                many_list(ui, c.action, &c.many);
            }
            match c.action {
                Action::ReleaseMany => {
                    ui.colored_label(yellow(), t(
                        "Ojo: el espacio vuelve al vaciar la Papelera, no antes.",
                        "Note: the space comes back when you empty the Recycle Bin, not before.",
                    ));
                    ui.label(t("Podrás seguir deshaciendo: los datos se copiarían de vuelta.", "You will still be able to undo: the data would be copied back."));
                }
                Action::UndoMany => {
                    ui.label(t("Van una por una. Si una falla, su enlace queda como está y se sigue con las demás.", "They go one by one. If one fails, its link stays as it is and the rest continue."));
                }
                Action::RepairMany => {
                    ui.label(t("No se mueve ni se borra ningún dato: solo cambian los enlaces.", "No data is moved or deleted: only the links change."));
                }
                Action::ReleaseSpace => {
                    let bak = with_suffix(&op.source, BACKUP_SUFFIX);
                    ui.label(tr!(
                        "Se enviará {} (unos {}) a la Papelera de reciclaje.", "{} (about {}) will be sent to the Recycle Bin.",
                        bak.display(),
                        human_bytes(op.bytes)
                    ));
                    ui.colored_label(
                        yellow(),
                        tr!(
                            "Ojo: mientras esté en la Papelera sigue ocupando espacio en {}. \
                             Vacía la Papelera para liberarlo de verdad.",
                            "Note: while it is in the Recycle Bin it still uses space on {}. \
                             Empty the Recycle Bin to really free it.",
                            drive_of(&op.source)
                        ),
                    );
                    ui.label(tr!(
                        "Podrás seguir deshaciendo: los datos se copiarían de vuelta desde {}.", "You will still be able to undo: the data would be copied back from {}.",
                        op.dest.display()
                    ));
                }
                Action::Undo => {
                    if op.same_volume {
                        ui.label(t("Mismo disco: los datos volverán a su sitio al instante.", "Same drive: the data will go back to its place instantly."));
                    } else {
                        ui.label(tr!(
                            "Se copiarán los datos (unos {}) de {} de vuelta a {}, y se quitará el enlace.", "The data (about {}) will be copied from {} back to {}, and the link will be removed.",
                            human_bytes(op.bytes),
                            op.dest.display(),
                            op.source.display()
                        ));
                        ui.label(t(
                            "Se copia desde el destino porque tiene lo más reciente \
                             (lo que la aplicación haya guardado después de mover).",
                            "It is copied from the destination because it has the latest data \
                             (whatever the application saved after the move).",
                        ));
                        ui.label(
                            t("Las copias que sobren no se borran: podrás mandarlas a la Papelera después.", "Leftover copies are not deleted: you can send them to the Recycle Bin later."),
                        );
                    }
                    ui.label(t("Si algo falla, el enlace queda como está y no se pierde nada.", "If something fails, the link stays as it is and nothing is lost."));
                }
                Action::DiscardLeftovers => {
                    let list: Vec<String> = mover::leftovers(op)
                        .iter()
                        .map(|p| p.display().to_string())
                        .collect();
                    ui.label(tr!("Se enviará a la Papelera: {}", "It will be sent to the Recycle Bin: {}", list.join(", ")));
                    ui.label(tr!(
                        "Tus datos están a salvo en {}.", "Your data is safe at {}.",
                        op.source.display()
                    ));
                }
                Action::Repair => {
                    let target = c.target.as_deref().unwrap_or(Path::new("?"));
                    ui.label(tr!(
                        "Se quitará el enlace roto de {} y se creará uno nuevo que apunte a {}.", "The broken link at {} will be removed and a new one pointing to {} will be created.",
                        op.source.display(),
                        target.display()
                    ));
                    ui.label(t("No se mueve ni se borra ningún dato: solo cambia el enlace.", "No data is moved or deleted: only the link changes."));
                }
                Action::Rename => {
                    let (old, new) = (op.master().unwrap_or(&op.dest), c.target.as_deref().unwrap_or(Path::new("?")));
                    ui.label(tr!("{} pasará a ser {}.", "{} will become {}.", old.display(), new.display()));
                    ui.label(t(
                        "Se rehacen los enlaces de todo lo que guarda. Tus datos no se copian ni se borran, y si algo falla queda como estaba.",
                        "The links of everything it holds are remade. Your data is not copied or deleted, and if something fails it stays as it was.",
                    ));
                }
                Action::Relink => {
                    ui.label(tr!(
                        "1. La carpeta nueva de {} se aparta con otro nombre (terminado en {REPLACED_SUFFIX}). No se borra.",
                        "1. The new folder at {} is set aside under another name (ending in {REPLACED_SUFFIX}). It is not deleted.",
                        op.source.display()
                    ));
                    ui.label(tr!(
                        "2. Vuelve a ponerse el enlace a {}.", "2. The link to {} is put back.",
                        op.dest.display()
                    ));
                    ui.colored_label(yellow(), t(
                        "La aplicación volverá a usar los datos que moviste. Lo que haya guardado desde que \
                         apareció la carpeta nueva quedará en la carpeta apartada.",
                        "The application will use the data you moved again. Whatever it saved since the new \
                         folder appeared will stay in the set-aside folder.",
                    ));
                }
            }
            ui.add_space(8.0);
            ui.checkbox(&mut c.checked, checkbox);
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                cancel = ui.add(theme::button(t("Cancelar", "Cancel"))).clicked();
                start = ui
                    .add_enabled(c.checked, theme::primary(go_label))
                    .on_disabled_hover_text(t("Marca la casilla primero.", "Tick the box first."))
                    .clicked();
            });
        });

    if let Some(w) = shown {
        motion::window(ctx, w.response.id, w.response.layer_id, w.response.rect, cancel || start);
    }
    if cancel {
        st.confirm = None;
    } else if start {
        if let Some(c) = st.confirm.take() {
            st.message = None;
            st.job = Some(start_job(ctx, journal.clone(), &c, permanent));
        }
    }
}

/// Cuáles son, con lo que ocupan o adónde apuntarán.
fn many_list(ui: &mut egui::Ui, action: Action, many: &[(Operation, PathBuf)]) {
    egui::ScrollArea::vertical().id_salt("many").max_height(200.0).show(ui, |ui| {
        ui.spacing_mut().interact_size.y = theme::ICON_BIG;
        for (op, target) in many {
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if action != Action::RepairMany {
                        ui.label(small(human_bytes(op.bytes)));
                    }
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        let from = op.source.display();
                        theme::slide(ui, if action == Action::RepairMany { tr!("{from} apuntará a {}", "{from} will point to {}", target.display()) } else { from.to_string() })
                    });
                });
            });
        }
    });
    if action != Action::RepairMany {
        let all = human_bytes(many.iter().map(|(o, _)| o.bytes).sum());
        ui.label(tr!("En total: {all}", "In total: {all}"));
    }
}

/// Hace lo mismo con cada uno; si uno falla se sigue con los demás.
fn each(many: &[(Operation, PathBuf)], mut act: impl FnMut(&Operation, &Path) -> std::io::Result<()>, done: impl Fn(usize, String) -> String) -> std::io::Result<Done> {
    let (mut ok, mut bytes, mut failed) = (0, 0, Vec::new());
    for (op, target) in many {
        match act(op, target) {
            Ok(()) => (ok, bytes) = (ok + 1, bytes + op.bytes),
            Err(e) => failed.push(format!("{}: {e}", op.source.display())),
        }
    }
    if ok == 0 {
        return Err(std::io::Error::other(failed.join(". ")));
    }
    let mut text = done(ok, human_bytes(bytes));
    if !failed.is_empty() {
        text.push_str(&tr!(" No se pudo con {}", " It was not possible with {}", failed.join(". ")));
    }
    Ok(Done { text, partial: !failed.is_empty() })
}

/// `permanent`: borrar respaldos para siempre en vez de a la Papelera (modo experto).
fn start_job(ctx: &egui::Context, journal: SharedJournal, c: &Confirm, permanent: bool) -> Job {
    let (tx, rx) = mpsc::channel();
    let copied = Arc::new(AtomicU64::new(0));
    let (counter, ctx, action, op) = (copied.clone(), ctx.clone(), c.action, c.op.clone());
    let target = c.target.clone().unwrap_or_default();
    // Lo que se copia al deshacer (en el mismo disco, nada).
    let total = if c.many.is_empty() { c.op.bytes } else { c.many.iter().filter(|(o, _)| !o.same_volume).map(|(o, _)| o.bytes).sum() };
    let many = c.many.clone();
    std::thread::spawn(move || {
        let _awake = Awake::new();
        let mut j = lock(&journal);
        let result = match action {
            Action::ReleaseMany => {
                let done = |n: usize, size: String| {
                    let what = count(n as u64, t("respaldo", "backup"), t("respaldos", "backups"));
                    if permanent {
                        tr!("\u{E184} {what} borrados para siempre: {size} libres.", "\u{E184} {what} deleted forever: {size} freed.")
                    } else {
                        tr!("\u{E184} {what} en la Papelera. Vacíala para recuperar {size}.", "\u{E184} {what} in the Recycle Bin. Empty it to get {size} back.")
                    }
                };
                each(&many, |op, _| mover::release_space(&mut j, op.id, permanent), done)
            }
            Action::UndoMany => each(&many, |op, _| mover::undo(&mut j, op.id, &counter, &mover::no_fault), |n, _| {
                tr!("\u{E184} Deshecho: {} con tus datos, en su sitio.", "\u{E184} Undone: {} with your data, back in place.", count(n as u64, t("carpeta", "folder"), t("carpetas", "folders")))
            }),
            Action::RepairMany => each(&many, |op, target| health::repair(&mut j, op.id, target), |n, _| {
                tr!("\u{E184} Reparado: {}.", "\u{E184} Repaired: {}.", count(n as u64, t("enlace", "link"), t("enlaces", "links")))
            }),
            _ => one_job(&mut j, action, &op, &target, &counter, permanent).map(|text| Done { text, partial: false }),
        };
        let _ = tx.send(result.map_err(|e| e.to_string()));
        ctx.request_repaint();
    });
    Job { action: c.action, rx, copied, total, permanent, rate: RefCell::default() }
}

/// Lo que se hace con un solo enlace; devuelve qué contar.
fn one_job(j: &mut Journal, action: Action, op: &Operation, target: &Path, counter: &AtomicU64, permanent: bool) -> std::io::Result<String> {
    match action {
        Action::ReleaseSpace => mover::release_space(j, op.id, permanent).map(|()| {
            if permanent {
                tr!(
                    "\u{E184} Respaldo borrado para siempre: espacio liberado en {}.", "\u{E184} Backup deleted forever: space freed on {}.",
                    drive_of(&op.source)
                )
            } else {
                tr!(
                    "\u{E184} Respaldo enviado a la Papelera. Vacíala para liberar el espacio en {}.", "\u{E184} Backup sent to the Recycle Bin. Empty it to free the space on {}.",
                    drive_of(&op.source)
                )
            }
        }),
        Action::Undo => mover::undo(j, op.id, counter, &mover::no_fault).map(|()| {
            tr!(
                "\u{E184} Deshecho: {} vuelve a ser una carpeta normal con tus datos.", "\u{E184} Undone: {} is a normal folder with your data again.",
                op.source.display()
            )
        }),
        Action::DiscardLeftovers => mover::discard_leftovers(j, op.id, permanent).map(|()| {
            if permanent {
                t("\u{E184} Sobrantes borrados para siempre.", "\u{E184} Leftovers deleted forever.").to_owned()
            } else {
                t("\u{E184} Sobrantes enviados a la Papelera.", "\u{E184} Leftovers sent to the Recycle Bin.").to_owned()
            }
        }),
        Action::Rename => {
            let name = target.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
            let old = op.master().unwrap_or(&op.dest);
            health::rename_master(j, old, &name).map(|links| {
                tr!(
                    "\u{E184} Ahora se llama «{name}». {} al día.", "\u{E184} It is now called «{name}». {} up to date.",
                    count(links as u64, t("enlace", "link"), t("enlaces", "links"))
                )
            })
        }
        Action::Relink => health::relink_replaced(j, op.id).map(|aside| {
            tr!(
                "\u{E184} Enlace reparado. La carpeta nueva quedó en {}: cuando veas que todo va bien, puedes borrarla.",
                "\u{E184} Link repaired. The new folder is at {}: once you see that everything works, you can delete it.",
                aside.display()
            )
        }),
        Action::Repair => health::repair(j, op.id, target).map(|()| {
            tr!(
                "\u{E184} Enlace reparado: {} ahora apunta a {}.", "\u{E184} Link repaired: {} now points to {}.",
                op.source.display(),
                target.display()
            )
        }),
        Action::ReleaseMany | Action::UndoMany | Action::RepairMany => unreachable!("van en `start_job`"),
    }
}

fn poll_job(st: &mut ManagerState) {
    let Some(job) = &st.job else { return };
    let result = match job.rx.try_recv() {
        Ok(r) => r,
        Err(mpsc::TryRecvError::Empty) => return,
        Err(mpsc::TryRecvError::Disconnected) => {
            Err(t("la operación se detuvo inesperadamente", "the operation stopped unexpectedly").to_owned())
        }
    };
    st.job = None;
    st.checked = false; // volver a revisar los enlaces
    st.message = Some(match result {
        Ok(done) => (if done.partial { yellow() } else { green() }, done.text),
        Err(e) => (red(), tr!("\u{E4F8} {e}. No se borró nada.", "\u{E4F8} {e}. Nothing was deleted.")),
    });
}

fn show_progress(ui: &mut egui::Ui, job: &Job) {
    let copied = job.copied.load(Ordering::Relaxed);
    if matches!(job.action, Action::Undo | Action::UndoMany) && job.total > 0 && copied < job.total {
        ui.add(theme::progress(
            motion::flow(ui.ctx(), egui::Id::new("undo_bar"), copied as f32 / job.total as f32),
            tr!(
                "Copiando de vuelta… {} de {}{}", "Copying back… {} of {}{}",
                human_bytes(copied),
                human_bytes(job.total),
                job.rate.borrow_mut().text(copied, job.total)
            ),
        ));
    } else {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(match job.action {
                Action::Undo | Action::UndoMany => t("Terminando de deshacer…", "Finishing the undo…"),
                Action::Repair | Action::Relink | Action::RepairMany => t("Reparando el enlace…", "Repairing the link…"),
                Action::Rename => t("Renombrando…", "Renaming…"),
                _ if job.permanent => t("Borrando…", "Deleting…"),
                _ => t("Enviando a la Papelera…", "Sending to the Recycle Bin…"),
            });
        });
    }
    ui.colored_label(yellow(), t("No cierres PathShift hasta que termine.", "Do not close PathShift until it finishes."));
    ui.ctx().request_repaint_after(Duration::from_millis(100));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::safe_fs::test_util::{remove_empty, TempDir};
    use crate::core::LinkKind;

    fn op(id: u64, source: &str, bytes: u64) -> Operation {
        Operation {
            id,
            source: source.into(),
            dest: format!(r"D:\{id}").into(),
            kind: LinkKind::Junction,
            same_volume: false,
            stage: Stage::Done,
            created_dirs: vec![],
            error: None,
            bytes,
            space_released: false,
            dest_volume: None,
            registered: false,
            in_master: false,
        }
    }

    #[test]
    fn history_keeps_only_what_needs_nothing() {
        let stage = |id, s| {
            let mut o = op(id, r"C:\a", 1);
            o.stage = s;
            o
        };
        let ops = vec![
            (stage(1, Stage::Done), false),
            (stage(2, Stage::Undone), false),     // con sobrantes
            (stage(3, Stage::Undone), true),      // sobrantes de otra operación posterior
            (stage(4, Stage::Undone), false),     // limpia
            (stage(5, Stage::RolledBack), false),
            (stage(6, Stage::Copying), false),    // a medias: nunca se esconde
            (stage(7, Stage::RollbackFailed), false),
        ];
        let (rows, history) = split(ops, |o| if o.id == 4 { vec![] } else { vec![o.dest.clone()] });
        assert_eq!(rows.iter().map(|r| r.op.id).collect::<Vec<_>>(), [1, 2, 6, 7]);
        assert_eq!(history.iter().map(|o| o.id).collect::<Vec<_>>(), [3, 4, 5]);
    }

    #[test]
    fn the_list_can_be_sorted_and_filtered() {
        let row = |id, source: &str, dest: &str, bytes| {
            let mut o = op(id, source, bytes);
            o.dest = dest.into();
            Row { op: o, left: vec![] }
        };
        let list = || vec![row(4, r"C:\x\beta", r"E:\1", 5), row(3, r"C:\x\Alfa", r"D:\2", 9), row(2, r"C:\x\zeta", r"D:\3", 9)];
        for (order, expect) in [
            (LinksOrder::Recent, [4, 3, 2]),
            (LinksOrder::Name, [3, 4, 2]),
            (LinksOrder::Size, [3, 2, 4]),
            (LinksOrder::Drive, [3, 2, 4]),
        ] {
            let mut rows = list();
            sort_rows(&mut rows, order);
            assert_eq!(rows.iter().map(|r| r.op.id).collect::<Vec<_>>(), expect, "{order:?}");
        }

        let mut rows = list();
        rows[1].op.stage = Stage::RollbackFailed; // con problemas
        rows[2].op.stage = Stage::Undone; // solo ocupa espacio
        rows[2].left = vec![r"D:\3".into()];
        let ids = |shown| rows.iter().filter(|r| is_shown(r, shown, &HashMap::new(), r.op.id == 4)).map(|r| r.op.id).collect::<Vec<_>>();
        assert_eq!(ids(Shown::All), [4, 3, 2]);
        assert_eq!(ids(Shown::Problems), [3]);
        assert_eq!(ids(Shown::ToFree), [4, 2]);
    }

    #[test]
    fn totals_count_only_linked_moves_per_source_drive() {
        let mut undone = op(3, r"C:\c", 1000);
        undone.stage = Stage::Undone;
        let mut registered = op(4, r"C:\d", 1000);
        registered.registered = true;
        let mut same = op(5, r"C:\e", 1000);
        same.same_volume = true;
        let ops = [
            op(1, r"C:\a", 100),
            op(2, r"c:\b", 50),
            undone,
            registered,
            same,
            op(6, r"E:\f", 7),
        ];
        // Solo la operación 1 conserva su respaldo.
        let totals = moved_totals(&ops, |o| o.id == 1);
        assert_eq!(
            totals,
            vec![
                Moved { drive: "C:".into(), bytes: 150, folders: 2, pending: 100 },
                Moved { drive: "E:".into(), bytes: 7, folders: 1, pending: 0 },
            ]
        );
    }

    /// Lo que apunta un selector al elegir: con su flecha o en su lista.
    type Pick = fn(&egui::Context);

    /// La página, para pulsar lo que se lee en ella.
    struct Bench {
        ctx: egui::Context,
        st: ManagerState,
        journal: SharedJournal,
        tmp: TempDir,
    }

    impl Bench {
        /// Enlaces de verdad, con su respaldo: (carpeta del enlace, nombre).
        fn new(links: &[(&str, &str)]) -> Self {
            let tmp = TempDir::new();
            let mut journal = Journal::open(tmp.path().join("journal.json")).unwrap();
            for (n, (home, name)) in links.iter().enumerate() {
                let (source, dest) = (tmp.path().join(home).join(name), tmp.path().join("Datos").join(format!("{home}-{name}")));
                std::fs::create_dir_all(&dest).unwrap();
                std::fs::create_dir_all(with_suffix(&source, BACKUP_SUFFIX)).unwrap();
                junction::create(&dest, &source).unwrap();
                journal.put(&Operation { source, dest, ..op(n as u64 + 1, "", 1 << 30) }).unwrap();
            }
            let ctx = egui::Context::default();
            theme::apply(&ctx);
            Self { ctx, st: ManagerState::default(), journal: Arc::new(std::sync::Mutex::new(journal)), tmp }
        }

        fn frame(&mut self, events: Vec<egui::Event>) -> Vec<(String, egui::Pos2)> {
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 1000.0));
            let out = self.ctx.clone().run(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| show(ui, &mut self.st, Some(&self.journal), &Settings::default(), &mut LinksOrder::Name));
            });
            let texts = out.shapes.iter().filter_map(|s| match &s.shape {
                egui::Shape::Text(t) => Some((t.galley.text().to_owned(), t.visual_bounding_rect().center())),
                _ => None,
            });
            texts.collect()
        }

        /// Lo de cada texto a los `times` segundos de elegir el orden `to`, tras apuntarlo con `pick`.
        fn sorted(&mut self, to: LinksOrder, pick: Pick, times: &[f64]) -> Vec<Vec<(String, egui::Pos2)>> {
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 1000.0));
            let start = self.ctx.input(|i| i.time) + 1.0;
            let mut frame = |time: f64, mut order: LinksOrder, pick: Option<Pick>| {
                let out = self.ctx.clone().run(egui::RawInput { screen_rect: Some(screen), time: Some(time), ..Default::default() }, |ctx| {
                    motion::tests::pretend(ctx, crate::core::effects::Preset::Balanced, true);
                    if let Some(pick) = pick {
                        pick(ctx);
                    }
                    egui::CentralPanel::default().show(ctx, |ui| show(ui, &mut self.st, Some(&self.journal), &Settings::default(), &mut order));
                });
                let texts = out.shapes.iter().rev().filter_map(|s| match &s.shape {
                    egui::Shape::Text(t) => Some((t.galley.text().to_owned(), t.visual_bounding_rect().center())),
                    _ => None,
                });
                texts.collect::<Vec<_>>()
            };
            (0..20).for_each(|n| _ = frame(start + f64::from(n) * 0.05, LinksOrder::Name, None));
            frame(start + 2.0, to, Some(pick));
            times.iter().map(|t| frame(start + 2.0 + t, to, None)).collect()
        }

        /// Lo que se lee cuando termina de moverse lo que se abre o se cierra.
        fn settled(&mut self) -> Vec<(String, egui::Pos2)> {
            (0..20).for_each(|_| _ = self.frame(vec![]));
            self.frame(vec![])
        }

        fn reads(&mut self, text: &str) -> bool {
            self.settled().iter().any(|(seen, _)| seen.contains(text))
        }

        fn press(&mut self, text: &str) {
            let texts = self.settled();
            let at = texts.iter().find(|(seen, _)| seen == text).unwrap_or_else(|| panic!("no sale «{text}»: {texts:?}")).1;
            self.click(at);
        }

        /// La casilla de la fila que empieza por `text`: está al principio de su línea.
        fn tick(&mut self, text: &str) {
            let texts = self.settled();
            let row = texts.iter().find(|(seen, _)| seen.starts_with(text)).unwrap_or_else(|| panic!("no sale «{text}»: {texts:?}")).1;
            let icon = texts.iter().filter(|(s, p)| s.chars().count() == 1 && (p.y - row.y).abs() < 20.0).map(|(_, p)| p.x).fold(f32::MAX, f32::min);
            self.click(egui::pos2(icon - 28.0, row.y + 8.0));
        }

        fn click(&mut self, at: egui::Pos2) {
            let button = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
            self.frame(vec![egui::Event::PointerMoved(at)]);
            self.frame(vec![button(true)]);
            self.frame(vec![button(false)]);
        }

        fn change(&self, f: impl Fn(&Operation) -> Operation) {
            let ops: Vec<_> = lock(&self.journal).ops().iter().map(f).collect();
            lock(&self.journal).put_all(&ops).unwrap();
        }
    }

    /// Se pulsa lo que se lee: la fila se abre, solo una, y sus botones no la abren.
    #[test]
    fn a_row_opens_with_its_actions() {
        let mut b = Bench::new(&[("a", "Uno"), ("a", "Dos")]);
        b.press("Dos");
        assert_eq!(b.st.open, Some(2));
        b.press("Uno");
        assert_eq!(b.st.open, Some(1), "solo una a la vez");
        b.press("Uno");
        assert_eq!(b.st.open, None);
        b.press("Liberar espacio");
        assert!(b.st.open.is_none() && b.st.confirm.take().is_some_and(|c| c.action == Action::ReleaseSpace), "el botón es del botón");
        b.press("1.0 GB");
        assert!(b.st.open.is_some(), "se abre desde cualquier parte");
        b.press("Deshacer");
        assert!(b.st.confirm.take().is_some_and(|c| c.action == Action::Undo), "y antes de deshacer pregunta");
        // Solo lo guardado en una carpeta maestra ofrece renombrarla: en su grupo.
        assert!(!b.reads("Renombrar"));
        b.change(|o| Operation { in_master: true, ..o.clone() });
        b.press("Datos");
        assert!(b.reads("Renombrar"));
        b.st.rename.as_mut().unwrap().1 = "Otro".into();
        b.press("Renombrar");
        let c = b.st.confirm.take().unwrap();
        assert!(c.action == Action::Rename && c.target.unwrap() == b.tmp.path().join("Otro"));
        b.press("Deshacer las 2");
        assert!(b.st.confirm.take().is_some_and(|c| c.action == Action::UndoMany && c.many.len() == 2));
    }

    /// «Liberar todo» pasa a «Liberar seleccionados» y lleva solo lo marcado.
    #[test]
    fn the_history_folds_little_by_little_both_ways() {
        let ctx = egui::Context::default();
        let history = [op(1, r"C:\uno", 10), op(2, r"C:\dos", 10)];
        let mut time = 0.0;
        let mut frame = |events: Vec<egui::Event>| {
            time += 0.03;
            let mut tall = 0.0;
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0))),
                time: Some(time),
                events,
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().frame(egui::Frame::none()).show(ctx, |ui| {
                    show_history(ui, &mut None, &history, None);
                    tall = ui.cursor().top();
                });
            });
            tall
        };
        let at = egui::pos2(40.0, 8.0);
        let press = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        frame(vec![egui::Event::PointerMoved(at)]);
        let shut = frame(vec![]);
        let mut click = || {
            frame(vec![press(true)]);
            let mut all = vec![frame(vec![press(false)])];
            all.extend((0..25).map(|_| frame(vec![])));
            all
        };
        let (opening, closing) = (click(), click());
        let open = *opening.last().unwrap();
        assert!(open > shut + 40.0, "{opening:?}");
        assert!(opening.iter().any(|h| *h > shut + 5.0 && *h < open - 5.0), "{opening:?}");
        assert!(closing.iter().filter(|h| **h > shut + 5.0 && **h < open - 5.0).count() >= 2, "{closing:?}");
        assert!(closing.windows(2).all(|w| w[1] <= w[0] + 0.5) && closing.last() == Some(&shut), "{shut} {closing:?}");
    }

    /// Con la flecha llega de lado y desde la lista, de arriba o de abajo; lo de arriba no se mueve y las filas van juntas.
    #[test]
    fn another_order_arrives_from_where_it_was_chosen() {
        let picks: [(Pick, egui::Vec2); 4] = [
            (|c| motion::by_arrow(c, egui::Id::new("x"), true), egui::Vec2::RIGHT),
            (|c| motion::by_arrow(c, egui::Id::new("x"), false), egui::Vec2::LEFT),
            (|c| motion::by_list(c, true), egui::Vec2::DOWN),
            (|c| motion::by_list(c, false), egui::Vec2::UP),
        ];
        for (pick, from) in picks {
            let mut b = Bench::new(&[("a", "Alfa"), ("a", "Beta"), ("a", "Gama")]);
            let seen = b.sorted(LinksOrder::Recent, pick, &[0.05, 0.12, 0.2, 2.0]);
            let place = |n: usize, text: &str| seen[n].iter().find(|(s, _)| s == text).unwrap_or_else(|| panic!("no sale «{text}»: {:?}", seen[n])).1;
            assert!(place(3, "Gama").y < place(3, "Alfa").y, "la más reciente, arriba");
            let mut before = f32::MAX;
            for n in 0..3 {
                let far = ["Alfa", "Beta", "Gama"].map(|t| place(n, t) - place(3, t));
                // La página llega con un 3 % de zoom: eso se separan, y no una fila entera como si viajaran.
                assert!(far.iter().all(|f| (*f - far[0]).length() < 6.0), "{from:?}: juntas: {far:?}");
                let way = far[0].dot(from);
                assert!(way > 0.5 && way < before && (far[0] - way * from).length() < way / 2.0, "{from:?}: {far:?}");
                before = way;
                assert!((place(n, "Mostrar") - place(3, "Mostrar")).length() < 0.5, "el selector no se mueve");
            }
        }
    }

    #[test]
    fn what_is_ticked_is_what_gets_freed() {
        let mut b = Bench::new(&[("a", "Google"), ("b", "Google"), ("a", "Juego"), ("a", "Roto")]);
        // El respaldo del que no funciona no se ofrece.
        remove_empty(&b.tmp.path().join(r"Datos\a-Roto"));
        let asked = |b: &mut Bench| b.st.confirm.take().map(|c| c.many.iter().map(|(o, _)| o.id).collect::<Vec<_>>());
        b.press("Liberar todo: 3.0 GB");
        assert!(asked(&mut b).is_some_and(|ids| ids.len() == 3 && !ids.contains(&4)));
        b.tick("Google");
        assert_eq!(b.st.picked, HashSet::from([1, 2]), "el grupo entero");
        assert!(b.st.groups.is_empty(), "la casilla no abre la fila");
        b.press("Liberar seleccionados: 2.0 GB");
        assert!(asked(&mut b).is_some_and(|ids| ids.len() == 2 && !ids.contains(&3)));
        b.press("Google");
        b.tick("Google, de");
        assert_eq!(b.st.picked.len(), 1);
        b.tick("Juego");
        assert_eq!(b.st.picked.len(), 2);
        b.press("Liberar 2");
        assert!(asked(&mut b).is_some_and(|ids| ids.len() == 2 && !ids.contains(&3)), "el del grupo no mira las casillas");
    }

    /// Los que ya no existen salen aparte y se quitan sin tocar nada más.
    #[test]
    fn links_that_no_longer_exist_are_taken_off_the_list() {
        let mut b = Bench::new(&[("a", "Perdido"), ("a", "Conserva"), ("a", "Bien")]);
        let at = |b: &Bench, p: &str| b.tmp.path().join(p);
        for name in ["Perdido", "Conserva"] {
            crate::core::safe_fs::remove_link(&at(&b, &format!(r"a\{name}"))).unwrap();
            remove_empty(&at(&b, &format!(r"Datos\a-{name}")));
        }
        // El segundo todavía tiene su respaldo: no se ofrece quitarlo.
        remove_empty(&with_suffix(&at(&b, r"a\Perdido"), BACKUP_SUFFIX));
        assert!(b.reads("1 enlace ya no existe") && b.reads("Conserva"));
        assert!(!b.reads("Perdido"));
        b.press("1 enlace ya no existe");
        assert!(b.reads("Perdido"), "dice cuál es");
        b.press("Quitar de la lista");
        assert_eq!(lock(&b.journal).ops().iter().map(|o| o.id).collect::<Vec<_>>(), [2, 3]);
        assert!(!b.reads("ya no existe") && with_suffix(&at(&b, r"a\Conserva"), BACKUP_SUFFIX).is_dir());
    }

    /// Con varios, uno que falla no detiene a los demás y se dice cuál fue.
    #[test]
    fn several_are_undone_even_if_one_fails() {
        let b = Bench::new(&[("a", "Uno"), ("a", "Dos"), ("a", "Tres")]);
        remove_empty(&b.tmp.path().join(r"Datos\a-Dos"));
        let many = lock(&b.journal).ops().iter().map(|o| (o.clone(), PathBuf::new())).collect();
        let job = start_job(&b.ctx, b.journal.clone(), &Confirm::many(Action::UndoMany, many).unwrap(), false);
        let done = job.rx.recv().unwrap().ok().unwrap();
        assert!(done.partial && done.text.contains("2 carpetas") && done.text.contains("Dos"), "{}", done.text);
        let stages: Vec<_> = lock(&b.journal).ops().iter().map(|o| o.stage).collect();
        assert_eq!(stages, [Stage::Undone, Stage::Done, Stage::Undone]);
    }

    /// «Liberar» desde «Mover carpeta»: la respuesta se da ahí, y no toca lo que se pregunta aquí.
    #[test]
    fn freeing_from_another_page_is_told_there() {
        let mut b = Bench::new(&[("Local", "Uno")]);
        let journal = b.journal.clone();
        assert!(b.st.ask_release(&journal, &[1]) && b.st.is_asking());
        assert!(b.st.freeing().is_none(), "todavía no se contestó");
        b.st.message = Some((green(), "listo".into()));
        b.st.confirm = None;
        assert!(matches!(b.st.freeing(), Some(Freeing::Done(_, text)) if text == "listo"));
        b.st.stop_telling();
        assert!(b.st.freeing().is_none());
        // Una pregunta de esta página sigue ahí aunque la otra hable de otra cosa.
        b.st.confirm = Confirm::release(lock(&journal).ops());
        b.st.stop_telling();
        assert!(b.st.is_asking());
        let busy = lock(&journal);
        assert!(!b.st.ask_release(&journal, &[1]), "con otra tarea en marcha no se puede");
        drop(busy);
    }
}
