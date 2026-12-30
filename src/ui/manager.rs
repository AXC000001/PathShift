//! Página «Mis enlaces»: operaciones hechas, estado del enlace, liberar espacio y deshacer.

mod confirm;
mod job;
mod list;
mod rows;
mod totals;
#[cfg(test)]
mod tests;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use eframe::egui;

use crate::tr;
use crate::app::{lock, SharedJournal};
use crate::core::{count, mover, volume};
use crate::core::health::{self, Health};
use crate::core::i18n::t;
use crate::core::journal::{Operation, Stage};
use crate::core::preflight::{BACKUP_SUFFIX, with_suffix};
use crate::core::settings::{LinksOrder, Settings};
use super::{green, help, motion, red, theme};
use super::link_groups::{self, Entry, Kind};
use super::taskbar::Progress;
use super::unseen::Unseen;

pub use confirm::confirm_window;
use confirm::{Action, Confirm};
use job::{Job, poll_job, show_progress};
use list::{is_shown, list_options, needs_attention, Row, Shown, sort_rows, split, view};
use rows::{Forget, group_row, link_row, Look, show_history};
use totals::{gone_notice, show_totals};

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
    /// Los que una carpeta nueva reemplazó y se pueden volver a poner.
    relink: HashSet<u64>,
    /// El nombre que se está escribiendo para una carpeta maestra, y cuál es.
    rename: Option<(PathBuf, String)>,
    seen: Option<Seen>,
    /// Se está mirando otra vez, en segundo plano.
    looking: Option<mpsc::Receiver<Seen>>,
}

/// Lo que hay en el disco de cada operación. Mirarlo en cada fotograma frenaba el desplazamiento.
struct Seen {
    at: Instant,
    /// Lo que se tardó en mirar.
    took: Duration,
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
    fn look(ops: &[Operation]) -> Self {
        let start = Instant::now();
        let ids = |keep: &dyn Fn(&Operation) -> bool| ops.iter().filter(|o| keep(o)).map(|o| o.id).collect();
        let new = Self {
            at: start,
            took: Duration::ZERO,
            ops: Self::key(ops),
            backup: ids(&has_backup),
            superseded: mover::superseded(ops),
            left: ops.iter().filter(|o| o.stage == Stage::Undone).map(|o| (o.id, mover::leftovers(o))).collect(),
            finished: ids(&mover::can_forget),
        };
        Self { at: Instant::now(), took: start.elapsed(), ..new }
    }

    /// Cada cuánto se vuelve a mirar: en una PC lenta, menos. Nunca se va en esto más de un 1 % del tiempo.
    fn rest(&self) -> Duration {
        (self.took * 100).clamp(Duration::from_secs(5), Duration::from_secs(60))
    }

    fn key(ops: &[Operation]) -> Vec<(u64, Stage, bool)> {
        ops.iter().map(|o| (o.id, o.stage, o.space_released)).collect()
    }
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
        let replaced = |o: &&Operation| map.get(&o.id) == Some(&Health::SourceReplaced) && o.source.is_dir() && o.dest.is_dir();
        self.relink = j.ops().iter().filter(replaced).map(|o| o.id).collect();
        self.health = map;
        self.seen = Some(Seen::look(j.ops()));
        self.looking = None;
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

    /// Vuelve a mirar el disco si algo cambió o ya hace un rato. Lo segundo, en segundo plano (un disco dormido
    /// tarda en contestar) y solo con la ventana en uso: al volver a ella se mira enseguida.
    fn look(&mut self, ctx: &egui::Context, ops: &[Operation]) {
        let key = Seen::key(ops);
        if let Some(new) = self.looking.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.looking = None;
            if new.ops == key {
                self.seen = Some(new);
            }
        }
        match &self.seen {
            Some(s) if s.ops == key => {
                if self.looking.is_none() && s.at.elapsed() > s.rest() && ctx.input(|i| i.focused) {
                    let (tx, rx) = mpsc::channel();
                    let (ops, ctx) = (ops.to_vec(), ctx.clone());
                    std::thread::spawn(move || {
                        let _ = tx.send(Seen::look(&ops));
                        ctx.request_repaint();
                    });
                    self.looking = Some(rx);
                }
            }
            _ => {
                self.looking = None;
                self.seen = Some(Seen::look(ops));
            }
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

    /// Cerrada y sin problemas: su fila mide lo que todas.
    fn is_plain(&self, entry: &Entry<&Row>) -> bool {
        let open = entry.kind.as_ref().is_some_and(|k| self.groups.contains(k)) || self.open == Some(entry.rows[0].op.id);
        !open && entry.rows.iter().all(|r| self.health.get(&r.op.id).is_some_and(Health::is_ok))
    }

    /// Quita del registro lo que se pidió, y lo cuenta.
    fn forget(&mut self, journal: &SharedJournal, what: Forget) {
        match what {
            Forget::Unregister(id) => {
                self.message = Some(match mover::unregister(&mut lock(journal), id) {
                    Ok(()) => (
                        green(),
                        t("\u{E184} Ya no se vigila ese enlace. El enlace y tus datos siguen igual.", "\u{E184} That link is no longer watched. The link and your data stay the same.").to_owned(),
                    ),
                    Err(e) => (red(), format!("\u{E4F8} {e}")),
                });
                self.checked = false;
            }
            Forget::Gone(ids) => {
                self.message = Some(match health::forget_gone(&mut lock(journal), &ids) {
                    Ok(n) => (
                        green(),
                        tr!(
                            "\u{E184} {} de la lista. No se borró ningún archivo.", "\u{E184} {} from the list. No file was deleted.",
                            if n == 1 { t("Quitado 1 enlace", "Removed 1 link").to_owned() } else { tr!("Quitados {n} enlaces", "Removed {n} links") }
                        ),
                    ),
                    Err(e) => (red(), format!("\u{E4F8} {e}")),
                });
                self.checked = false;
            }
            Forget::All(ids) => {
                let mut j = lock(journal);
                let result = ids.iter().try_for_each(|id| mover::forget(&mut j, *id));
                self.message = Some(match result {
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
            Forget::One(id) => {
                self.message = Some(match mover::forget(&mut lock(journal), id) {
                    Ok(()) => (green(), t("\u{E184} Quitada del historial. Tus archivos no se tocaron.", "\u{E184} Removed from the history. Your files were not touched.").to_owned()),
                    Err(e) => (red(), format!("\u{E4F8} {e}")),
                });
            }
        }
    }

    /// Cuántos enlaces tienen problemas (según la última revisión).
    pub fn problems(&self) -> usize {
        self.health.values().filter(|h| !h.is_ok()).count()
    }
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

/// Las filas, con las que necesitan atención arriba. `view` y `order`: qué lista es.
fn show_rows(ui: &mut egui::Ui, st: &mut ManagerState, visible: &[&Row], ticks: bool, (view, order): (usize, LinksOrder), permanent: bool) -> Option<Forget> {
    let mut forget = None;
    let all = link_groups::entries(visible, |r| r.op.clone(), order);
    let (urgent, fine): (Vec<_>, Vec<_>) = all.into_iter().partition(|e| e.rows.iter().any(|r| needs_attention(r, &st.health)));
    let key = |e: &Entry<&Row>| e.kind.as_ref().map_or_else(|| egui::Id::new(e.rows[0].op.id), egui::Id::new);
    let keys: Vec<_> = urgent.iter().chain(&fine).map(key).collect();
    let mut lines = motion::leaving(ui.ctx(), ("links", view), 0, &keys, theme::colors().bg);
    let mut unseen = Unseen::begin(ui, "links");
    for (entry, key) in urgent.iter().chain(&fine).zip(&keys) {
        let plain = st.is_plain(entry);
        if plain && unseen.gap(ui, *key).is_some_and(|h| lines.skip(ui, *key, h)) {
            continue;
        }
        let top = ui.cursor().top();
        let look = Look { ticks, permanent, inside: None };
        let asked = lines.row(ui, *key, |ui| {
            let asked = match &entry.kind {
                Some(kind) => group_row(ui, st, entry, kind, look),
                None => link_row(ui, st, entry.rows[0], look),
            };
            theme::divider(ui);
            asked
        });
        unseen.drawn(*key, ui.cursor().top() - ui.spacing().item_spacing.y - top, plain);
        if asked.is_some() {
            forget = asked;
        }
    }
    unseen.end(ui);
    lines.end(ui);
    forget
}

/// Las operaciones, la última primero, y si otra posterior la reemplazó. `None`: el registro está ocupado, y se dice.
fn operations(ui: &mut egui::Ui, st: &mut ManagerState, journal: &SharedJournal, order: LinksOrder) -> Option<Vec<(Operation, bool)>> {
    let Ok(j) = journal.try_lock() else {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(t("Hay otra operación en curso…", "Another operation is in progress…"));
        });
        ui.ctx().request_repaint_after(Duration::from_millis(250));
        motion::keep_lines(ui.ctx(), ("links", view(st, order)));
        return None;
    };
    st.look(ui.ctx(), j.ops());
    let old = st.seen.as_ref().map(|s| &s.superseded);
    Some(j.ops().iter().rev().map(|o| (o.clone(), old.is_some_and(|s| s.contains(&o.id)))).collect())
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

    let ops = operations(ui, st, journal, *order)?;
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
        if let Some(f) = show_rows(ui, st, &visible, ticks, (view, *order), cfg.permanent_delete()) {
            forget = Some(f);
        }
        if st.shown == Shown::All && !history.is_empty() {
            if let Some(f) = show_history(ui, &mut st.open, &history, st.seen.as_ref().map(|s| &s.finished)) {
                forget = Some(f);
            }
        }
    });
    if let Some(what) = forget {
        st.forget(journal, what);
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

fn small(text: String) -> egui::RichText {
    egui::RichText::new(text).size(theme::SIZE_SMALL).color(theme::colors().text_weak)
}

fn toggle<T: std::hash::Hash + Eq + Clone>(set: &mut HashSet<T>, one: &T) {
    if !set.remove(one) {
        set.insert(one.clone());
    }
}

/// ¿Sigue el original apartado, ocupando espacio? Mira el disco: al dibujar, `ManagerState::backup`.
fn has_backup(op: &Operation) -> bool {
    op.stage == Stage::Done && !op.registered && !op.same_volume && with_suffix(&op.source, BACKUP_SUFFIX).is_dir()
}

/// Nombre de la carpeta, para el título de la fila.
fn folder_name(op: &Operation) -> String {
    op.source
        .file_name()
        .map_or_else(|| op.source.display().to_string(), |n| n.to_string_lossy().into_owned())
}

/// Botón que quita copias: en rojo si se borran para siempre.
fn recycle(label: &str, permanent: bool) -> motion::Button {
    if permanent { theme::danger(label) } else { theme::button(label.to_owned()) }
}

fn drive_of(p: &Path) -> String {
    p.components()
        .next()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .unwrap_or_default()
}
