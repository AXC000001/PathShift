//! Página «Mis enlaces»: operaciones hechas, estado del enlace, liberar espacio y deshacer.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

use eframe::egui;

use super::stepper::{self, Choice};
use super::taskbar::Progress;
use super::{theme, green, red, yellow};
use crate::app::{lock, SharedJournal};
use crate::core::batch::clean_name;
use crate::core::health::{self, Health};
use crate::core::journal::{Operation, Stage};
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
    /// El nombre que se está escribiendo para una carpeta maestra, y cuál es.
    rename: Option<(PathBuf, String)>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Shown {
    #[default]
    All,
    Problems,
    /// Con respaldos o copias que se pueden quitar.
    ToFree,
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
            Action::Undo => Progress::of(job.copied.load(Ordering::Relaxed), job.total),
            _ => Progress::Unknown,
        })
    }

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
    /// Apartar la carpeta que ocupó el sitio del enlace y volver a ponerlo.
    Relink,
    /// Cambiar el nombre de la carpeta maestra, con los enlaces de todo lo que guarda.
    Rename,
}

struct Confirm {
    action: Action,
    op: Operation,
    checked: bool,
    /// Para `Repair` y `Rename`: la ruta nueva.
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

    fn repair(op: &Operation, target: &Path) -> Self {
        Self { target: Some(target.to_owned()), ..Self::new(Action::Repair, op) }
    }
}

struct Job {
    action: Action,
    rx: mpsc::Receiver<Result<String, String>>,
    copied: Arc<AtomicU64>,
    total: u64,
    permanent: bool,
    started: Instant,
}

pub fn show(ui: &mut egui::Ui, st: &mut ManagerState, journal: Option<&SharedJournal>, cfg: &Settings, order: &mut LinksOrder) {
    theme::header(ui, t("Mis enlaces", "My links"), "", |ui| {
        if ui
            .add_enabled(st.job.is_none(), egui::Button::new(t("Revisar", "Check")))
            .on_hover_text(t("Comprueba otra vez que cada enlace funciona.", "Checks again that every link works."))
            .clicked()
        {
            st.checked = false;
        }
    });

    poll_job(st);
    let Some(journal) = journal else {
        ui.colored_label(red(), t("No se pudo abrir el registro de operaciones.", "The operations log could not be opened."));
        return;
    };
    if !st.checked && st.job.is_none() {
        st.refresh(journal);
    }

    if let Some(job) = &st.job {
        show_progress(ui, job);
        return; // el journal está ocupado mientras tanto
    }
    if let Some((color, msg)) = &st.message {
        theme::status(ui, *color, msg);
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
                ui.label(t("Hay otra operación en curso…", "Another operation is in progress…"));
            });
            ui.ctx().request_repaint_after(Duration::from_millis(250));
            return;
        }
    };
    let (mut rows, history) = split(ops, mover::leftovers);
    if rows.len() > 1 {
        list_options(ui, st, &rows, order);
    } else {
        // Sin selector a la vista no puede quedar un filtro puesto.
        st.shown = Shown::All;
    }
    sort_rows(&mut rows, *order);

    let mut forget = None;
    theme::page_scroll(ui, "links", |ui| {
        show_totals(ui, rows.iter().map(|r| &r.op));
        if rows.is_empty() {
            theme::help(ui, t(
                "Todavía no hay enlaces. Usa «Mover carpeta», o «Buscar enlaces» \
                 si ya tienes alguno.",
                "No links yet. Use «Move folder», or «Find links» \
                 if you already have some.",
            ));
        }
        // Lo que necesita atención, arriba (el orden de cada grupo no cambia).
        let visible: Vec<_> = rows.iter().filter(|r| is_shown(r, st.shown, &st.health, has_backup(&r.op))).collect();
        if visible.is_empty() && !rows.is_empty() {
            theme::help(ui, match st.shown {
                Shown::ToFree => t("No hay espacio por liberar.", "There is no space to free."),
                _ => t("Ningún enlace con problemas.", "No links with problems."),
            });
        }
        let (urgent, fine): (Vec<&Row>, Vec<&Row>) = visible.into_iter().partition(|r| needs_attention(r, &st.health));
        for row in urgent.into_iter().chain(fine) {
            if let Some(f) = link_row(ui, st, row, cfg.permanent_delete()) {
                forget = Some(f);
            }
            theme::divider(ui);
        }
        if st.shown == Shown::All && !history.is_empty() {
            if let Some(f) = show_history(ui, &mut st.open, &history) {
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

fn show_totals<'a>(ui: &mut egui::Ui, ops: impl IntoIterator<Item = &'a Operation>) {
    let totals = moved_totals(ops, |op| {
        with_suffix(&op.source, BACKUP_SUFFIX).is_dir()
    });
    for m in &totals {
        let mut rest = tr!(
            "sacados de {} en {}", "moved off {} in {}",
            m.drive,
            count(m.folders, t("carpeta", "folder"), t("carpetas", "folders"))
        );
        if m.pending > 0 {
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
    ui.add_space(8.0);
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

/// ¿Sigue el original apartado, ocupando espacio?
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
    let count = |shown| rows.iter().filter(|r| is_shown(r, shown, &st.health, has_backup(&r.op))).count();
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
                && ui.button(t("Ver", "Show")).on_hover_text(super::explorer_hint()).clicked()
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
        let clicked = ui.add_enabled(enabled, egui::Button::new(label)).clicked();
        theme::help(ui, what);
        clicked
    })
    .inner
}

/// Devuelve qué quitar del registro, si se pidió en el menú.
fn link_row(ui: &mut egui::Ui, st: &mut ManagerState, row: &Row, permanent: bool) -> Option<Forget> {
    let op = &row.op;
    let mut forget = None;
    let health = (op.stage == Stage::Done)
        .then(|| st.health.get(&op.id).cloned().unwrap_or_else(|| health::check(op, &[])));
    let ok = health.as_ref().is_some_and(Health::is_ok);
    let bak = with_suffix(&op.source, BACKUP_SUFFIX);
    let has_bak = has_backup(op);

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
    let pressed = theme::fold_row(
        ui,
        op.id,
        Some(open),
        &name,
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
            } else if ok
                && ui.button(t("Abrir", "Open")).on_hover_text(super::explorer_hint()).clicked()
            {
                super::show_in_explorer(&op.dest);
            }
            let size = if op.registered { t("registrado", "registered").to_owned() } else { human_bytes(op.bytes) };
            ui.label(egui::RichText::new(size).size(theme::SIZE_SMALL).color(theme::colors().text_weak));
        },
        |ui| {
            theme::slide(ui, &name);
            let color = if ok { theme::colors().text_weak } else { color };
            let text = egui::RichText::new(detail).size(theme::SIZE_SMALL).color(color);
            if ok {
                theme::slide(ui, text);
            } else {
                ui.add(egui::Label::new(text).wrap());
            }
        },
    );
    if pressed {
        st.open = (!open).then_some(op.id);
    }
    let open = st.open == Some(op.id);
    theme::unfold(ui, op.id, open, |ui| {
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
            if let Some(master) = op.master().filter(|_| op.stage == Stage::Done) {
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
        if ui.add_sized([220.0_f32.min(ui.available_width() / 2.0), theme::CONTROL_H], edit).changed() {
            *text = clean_name(text);
        }
        let name = text.trim().trim_end_matches('.').to_owned();
        let tip = t("Cambia el nombre allí y rehace los enlaces de todo lo que guarda.", "Changes the name there and remakes the links of everything it holds.");
        if ui.add_enabled(!name.is_empty() && name != now, egui::Button::new(t("Renombrar", "Rename"))).on_hover_text(tip).clicked() {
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
fn recycle(label: &str, permanent: bool) -> egui::Button<'static> {
    if permanent { theme::danger(label) } else { egui::Button::new(label.to_owned()) }
}

/// Línea informativa de la fila abierta: tipo de enlace y qué pasó con el original.
fn about(op: &Operation, has_bak: bool) -> String {
    let note = if op.registered {
        t("no lo creó PathShift", "not created by PathShift").to_owned()
    } else if has_bak || op.stage != Stage::Done {
        human_bytes(op.bytes)
    } else if op.same_volume {
        t("mismo disco", "same drive").to_owned()
    } else {
        t("respaldo ya liberado", "backup already freed").to_owned()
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
fn show_history(ui: &mut egui::Ui, opened: &mut Option<u64>, history: &[Operation]) -> Option<Forget> {
    let mut forget = None;
    let title = tr!(
        "Historial, {}", "History, {}",
        count(history.len() as u64, t("movimiento terminado", "finished move"), t("movimientos terminados", "finished moves"))
    );
    ui.visuals_mut().collapsing_header_frame = false;
    egui::CollapsingHeader::new(egui::RichText::new(title).size(theme::SIZE_SMALL).color(theme::colors().text_weak))
        .id_salt("history")
        .default_open(false)
        .show_unindented(ui, |ui| {
            // Solo las que ya no dejan nada en disco se pueden quitar.
            let finished: Vec<u64> = history.iter().filter(|op| mover::can_forget(op)).map(|op| op.id).collect();
            for op in history {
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
            }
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
                cancel = ui.button(t("Cancelar", "Cancel")).clicked();
                start = ui
                    .add_enabled(c.checked, theme::primary(go_label))
                    .on_disabled_hover_text(t("Marca la casilla primero.", "Tick the box first."))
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
            Action::Undo => mover::undo(&mut j, op.id, &counter, &mover::no_fault).map(|()| {
                tr!(
                    "\u{E184} Deshecho: {} vuelve a ser una carpeta normal con tus datos.", "\u{E184} Undone: {} is a normal folder with your data again.",
                    op.source.display()
                )
            }),
            Action::DiscardLeftovers => mover::discard_leftovers(&mut j, op.id, permanent).map(|()| {
                if permanent {
                    t("\u{E184} Sobrantes borrados para siempre.", "\u{E184} Leftovers deleted forever.").to_owned()
                } else {
                    t("\u{E184} Sobrantes enviados a la Papelera.", "\u{E184} Leftovers sent to the Recycle Bin.").to_owned()
                }
            }),
            Action::Rename => {
                let name = target.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
                let old = op.master().unwrap_or(&op.dest);
                health::rename_master(&mut j, old, &name).map(|links| {
                    tr!(
                        "\u{E184} Ahora se llama «{name}». {} al día.", "\u{E184} It is now called «{name}». {} up to date.",
                        count(links as u64, t("enlace", "link"), t("enlaces", "links"))
                    )
                })
            }
            Action::Relink => health::relink_replaced(&mut j, op.id).map(|aside| {
                tr!(
                    "\u{E184} Enlace reparado. La carpeta nueva quedó en {}: cuando veas que todo va bien, puedes borrarla.",
                    "\u{E184} Link repaired. The new folder is at {}: once you see that everything works, you can delete it.",
                    aside.display()
                )
            }),
            Action::Repair => health::repair(&mut j, op.id, &target).map(|()| {
                tr!(
                    "\u{E184} Enlace reparado: {} ahora apunta a {}.", "\u{E184} Link repaired: {} now points to {}.",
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
        started: Instant::now(),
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
        Ok(msg) => (green(), msg),
        Err(e) => (red(), tr!("\u{E4F8} {e}. No se borró nada.", "\u{E4F8} {e}. Nothing was deleted.")),
    });
}

fn show_progress(ui: &mut egui::Ui, job: &Job) {
    let copied = job.copied.load(Ordering::Relaxed);
    if job.action == Action::Undo && job.total > 0 && copied < job.total {
        ui.add(theme::progress(
            copied as f32 / job.total as f32,
            tr!(
                "Copiando de vuelta… {} de {}{}", "Copying back… {} of {}{}",
                human_bytes(copied),
                human_bytes(job.total),
                super::rate_text(copied, job.total, job.started.elapsed())
            ),
        ));
    } else {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(match job.action {
                Action::Undo => t("Terminando de deshacer…", "Finishing the undo…"),
                Action::Repair | Action::Relink => t("Reparando el enlace…", "Repairing the link…"),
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

    /// Se pulsa lo que se lee: la fila se abre, solo una, y sus botones no la abren.
    #[test]
    fn a_row_opens_with_its_actions() {
        use crate::core::{journal::Journal, safe_fs::test_util::TempDir};
        let tmp = TempDir::new();
        let mut journal = Journal::open(tmp.path().join("journal.json")).unwrap();
        for (id, name) in [(1, "Uno"), (2, "Dos")] {
            let (source, dest) = (tmp.path().join(name), tmp.path().join(format!("{name}-datos")));
            std::fs::create_dir(&dest).unwrap();
            std::fs::create_dir(with_suffix(&source, BACKUP_SUFFIX)).unwrap();
            junction::create(&dest, &source).unwrap();
            journal.put(&Operation { source, dest, ..op(id, "", 1 << 30) }).unwrap();
        }
        let journal: SharedJournal = Arc::new(std::sync::Mutex::new(journal));
        let ctx = egui::Context::default();
        theme::apply(&ctx);
        let mut st = ManagerState::default();
        let frame = |st: &mut ManagerState, events: Vec<egui::Event>| {
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 800.0));
            let out = ctx.run(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| show(ui, st, Some(&journal), &Settings::default(), &mut LinksOrder::Name));
            });
            let texts = out.shapes.iter().filter_map(|s| match &s.shape {
                egui::Shape::Text(t) => Some((t.galley.text().to_owned(), t.visual_bounding_rect().center())),
                _ => None,
            });
            texts.collect::<Vec<_>>()
        };
        let press = |st: &mut ManagerState, text: &str| {
            // Lo que se abre o se cierra termina de moverse.
            (0..20).for_each(|_| _ = frame(st, vec![]));
            let texts = frame(st, vec![]);
            let at = texts.iter().find(|(seen, _)| seen == text).unwrap_or_else(|| panic!("no sale «{text}»: {texts:?}")).1;
            let button = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
            frame(st, vec![egui::Event::PointerMoved(at)]);
            frame(st, vec![button(true)]);
            frame(st, vec![button(false)]);
        };
        press(&mut st, "Dos");
        assert_eq!(st.open, Some(2));
        press(&mut st, "Uno");
        assert_eq!(st.open, Some(1), "solo una a la vez");
        press(&mut st, "Uno");
        assert_eq!(st.open, None);
        press(&mut st, "Liberar espacio");
        assert!(st.open.is_none() && st.confirm.take().is_some_and(|c| c.action == Action::ReleaseSpace), "el botón es del botón");
        press(&mut st, "1.0 GB");
        assert!(st.open.is_some(), "se abre desde cualquier parte");
        press(&mut st, "Deshacer");
        assert!(st.confirm.take().is_some_and(|c| c.action == Action::Undo), "y antes de deshacer pregunta");
        // Solo lo guardado en una carpeta maestra ofrece renombrarla.
        assert!(!frame(&mut st, vec![]).iter().any(|(s, _)| s == "Renombrar"));
        let mastered = |o: &Operation| Operation { in_master: true, ..o.clone() };
        let ops: Vec<_> = lock(&journal).ops().iter().map(mastered).collect();
        lock(&journal).put_all(&ops).unwrap();
        frame(&mut st, vec![]);
        st.rename.as_mut().unwrap().1 = "Otro".into();
        press(&mut st, "Renombrar");
        let c = st.confirm.unwrap();
        assert!(c.action == Action::Rename && c.target.unwrap() == tmp.path().with_file_name("Otro"));
    }
}
