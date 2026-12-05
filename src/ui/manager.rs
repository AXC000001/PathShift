//! Pestaña «Gestionar»: operaciones hechas, estado del enlace, liberar espacio y deshacer.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

use eframe::egui;

use super::{theme, GREEN, RED, YELLOW};
use crate::app::{lock, SharedJournal};
use crate::core::health::{self, Health};
use crate::core::journal::{Operation, Stage};
use crate::core::preflight::{self, with_suffix, BACKUP_SUFFIX};
use crate::core::settings::Settings;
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
}

impl ManagerState {
    /// Al cambiar de idioma: quita los mensajes escritos en el anterior.
    pub fn forget_texts(&mut self) {
        self.message = None;
        self.search.forget_texts();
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
    started: Instant,
}

pub fn show(ui: &mut egui::Ui, st: &mut ManagerState, journal: Option<&SharedJournal>, cfg: &Settings) {
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(t("Gestionar", "Manage")).size(theme::SIZE_TITLE).strong().color(theme::TEXT));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui
                .add_enabled(st.job.is_none(), egui::Button::new(t("🔄 Revisar enlaces", "🔄 Check links")))
                .on_hover_text(t("Comprueba otra vez que cada enlace funciona.", "Checks again that every link works."))
                .clicked()
            {
                st.checked = false;
            }
        });
    });
    theme::help(ui, t(
        "Carpetas que moviste con PathShift y enlaces que registraste: estado del enlace, \
         reparar, liberar espacio o deshacer.",
        "Folders you moved with PathShift and links you registered: link status, \
         repair, free space or undo.",
    ));
    ui.add_space(theme::GAP - 4.0);

    poll_job(st);
    let Some(journal) = journal else {
        ui.colored_label(RED, t("No se pudo abrir el registro de operaciones.", "The operations log could not be opened."));
        return;
    };
    if !st.checked && st.job.is_none() {
        st.refresh(journal);
    }

    if let Some(job) = &st.job {
        show_progress(ui, job);
        return; // el journal está ocupado mientras tanto
    }
    if theme::card(ui, None, |ui| super::find_links::show(ui, &mut st.search, journal)) {
        st.checked = false;
    }
    ui.add_space(theme::GAP);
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
    if ops.is_empty() {
        ui.weak(t(
            "Todavía no hay nada. Usa «Crear enlace > Mover y enlazar», o busca enlaces \
             que ya tengas.",
            "Nothing here yet. Use «Create link > Move and link», or look for links \
             you already have.",
        ));
        return;
    }

    show_totals(ui, &ops);

    // Operaciones terminadas que ya no dejan nada en disco: se pueden quitar.
    let finished: Vec<u64> = ops
        .iter()
        .filter(|(op, _)| mover::can_forget(op))
        .map(|(op, _)| op.id)
        .collect();
    let mut forget = None;
    if !finished.is_empty() {
        let label = tr!("🧹 Limpiar historial ({})", "🧹 Clear history ({})", finished.len());
        if ui
            .button(label)
            .on_hover_text(t(
                "Quita de la lista las operaciones deshechas o revertidas que ya no dejan \
                 nada en disco. No toca tus archivos.",
                "Removes from the list the undone or rolled back operations that leave \
                 nothing on disk. Your files are not touched.",
            ))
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
                    t("✅ Ya no se vigila ese enlace. El enlace y tus datos siguen igual.", "✅ That link is no longer watched. The link and your data stay the same.").to_owned(),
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
                    tr!(
                        "✅ Historial limpio: se quitaron {}. Tus archivos no se tocaron.", "✅ History cleared: {} removed. Your files were not touched.",
                        count(ids.len() as u64, t("operación", "operation"), t("operaciones", "operations"))
                    ),
                ),
                Err(e) => (RED, format!("❌ {e}")),
            });
        }
        Some(Forget::One(id)) => {
            st.message = Some(match mover::forget(&mut lock(journal), id) {
                Ok(()) => (GREEN, t("✅ Quitada del historial. Tus archivos no se tocaron.", "✅ Removed from the history. Your files were not touched.").to_owned()),
                Err(e) => (RED, format!("❌ {e}")),
            });
        }
        None => {}
    }

    confirm_window(ui.ctx(), st, journal, cfg);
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

fn show_totals(ui: &mut egui::Ui, ops: &[(Operation, bool)]) {
    let totals = moved_totals(ops.iter().map(|(op, _)| op), |op| {
        with_suffix(&op.source, BACKUP_SUFFIX).is_dir()
    });
    for m in &totals {
        let mut line = tr!(
            "📊 Has sacado {} de {} ({}).",
            "📊 You moved {} off {} ({}).",
            human_bytes(m.bytes),
            m.drive,
            count(m.folders, t("carpeta", "folder"), t("carpetas", "folders"))
        );
        if m.pending > 0 {
            line.push(' ');
            line.push_str(&tr!(
                "{} siguen ahí como respaldo hasta que pulses «Liberar espacio».",
                "{} is still there as a backup until you press «Free space».",
                human_bytes(m.pending)
            ));
        }
        ui.label(line);
    }
    if !totals.is_empty() {
        ui.add_space(6.0);
    }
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
    theme::card_frame(theme::BORDER).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.strong(format!("{}  ->  {}", op.source.display(), op.dest.display()));
        if op.registered {
            ui.weak(tr!("{} · registrado (no lo creó PathShift)", "{} · registered (not created by PathShift)", op.kind.name()));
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
                    tr!("↩ Deshecha: los datos volvieron a {}.", "↩ Undone: the data went back to {}.", op.source.display()),
                );
                let left = if superseded { Vec::new() } else { mover::leftovers(op) };
                if superseded {
                    ui.weak(t("Después volviste a mover esta carpeta: lo que quede se gestiona en esa operación.", "You moved this folder again later: whatever is left is managed in that operation."));
                } else if !left.is_empty() {
                    let list: Vec<String> = left.iter().map(|p| p.display().to_string()).collect();
                    ui.colored_label(
                        YELLOW,
                        tr!("Quedan copias sobrantes ocupando espacio: {}", "Leftover copies are still using space: {}", list.join(", ")),
                    );
                    let label = if permanent {
                        t("🔥 Borrar sobrantes para siempre", "🔥 Delete leftovers forever")
                    } else {
                        t("🗑 Mandar sobrantes a la Papelera", "🗑 Send leftovers to the Recycle Bin")
                    };
                    if ui.add(if permanent { theme::danger(label) } else { egui::Button::new(label) }).clicked() {
                        st.confirm = Some(Confirm::new(Action::DiscardLeftovers, op));
                    }
                }
            }
            Stage::RolledBack => {
                ui.weak(t("Se revirtió: no se movió nada.", "It was rolled back: nothing was moved."));
            }
            _ => {
                ui.colored_label(
                    YELLOW,
                    t("⚠ Quedó a medias. Usa «Revertir» en el aviso de arriba.", "⚠ It was left unfinished. Use «Revert» in the notice above."),
                );
            }
        }
        ui.horizontal(|ui| {
            // Solo si la ruta existe (si no, el Explorador abriría otra carpeta).
            for (path, label) in [
                (&op.source, t("📂 Ver origen", "📂 Show source")),
                (&op.dest, t("📂 Ver destino", "📂 Show destination")),
            ] {
                if std::fs::symlink_metadata(path).is_ok()
                    && ui.small_button(label).on_hover_text(super::explorer_hint()).clicked()
                {
                    super::show_in_explorer(path);
                }
            }
            if mover::can_forget(op)
                && ui
                    .small_button(t("🧹 Quitar del historial", "🧹 Remove from history"))
                    .on_hover_text(t("Solo la quita de esta lista. No toca tus archivos.", "It only removes it from this list. Your files are not touched."))
                    .clicked()
            {
                forget = Some(Forget::One(op.id));
            }
        });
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
            ui.colored_label(GREEN, t("✔ El enlace funciona.", "✔ The link works."));
        }
        Health::TargetMissing {
            drive_present,
            found,
        } => {
            ui.colored_label(RED, tr!("✖ No se encuentra {dst}.", "✖ {dst} cannot be found."));
            if !found.is_empty() {
                ui.colored_label(
                    YELLOW,
                    tr!(
                        "Encontré tus datos en otra unidad: parece que el disco{} cambió de letra.", "I found your data on another drive: it looks like the disk{} changed letter.",
                        label_hint(op)
                    ),
                );
            } else if !drive_present {
                ui.colored_label(
                    YELLOW,
                    tr!(
                        "La unidad {} no está conectada y no encuentro el disco{} con otra letra. \
                         Conéctalo y pulsa «Revisar enlaces». Mientras tanto no abras la \
                         aplicación que usa {src}: podría crear una carpeta nueva vacía.",
                        "Drive {} is not connected and I cannot find the disk{} under another letter. \
                         Connect it and press «Check links». Meanwhile do not open the \
                         application that uses {src}: it could create a new empty folder.",
                        drive_of(&op.dest),
                        label_hint(op)
                    ),
                );
            } else {
                ui.colored_label(
                    YELLOW,
                    t("La unidad está, pero la carpeta no: ¿se renombró, se movió o se borró?", "The drive is there, but the folder is not: was it renamed, moved or deleted?"),
                );
            }
        }
        Health::SourceMissing { found } => {
            ui.colored_label(RED, tr!("✖ El enlace de {src} desapareció.", "✖ The link at {src} disappeared."));
            if found.is_empty() {
                ui.colored_label(YELLOW, tr!("Y tampoco encuentro tus datos en {dst}.", "And I cannot find your data at {dst} either."));
            }
        }
        Health::SourceReplaced => {
            ui.colored_label(
                YELLOW,
                tr!(
                    "⚠ En {src} ya no hay un enlace sino una carpeta normal (seguramente la \
                     aplicación creó una nueva al no encontrar sus datos). Tus datos siguen en \
                     {dst}. PathShift no toca esa carpeta; arreglar este caso llegará más adelante.",
                    "⚠ At {src} there is no longer a link but a normal folder (the application \
                     probably created a new one when it could not find its data). Your data is still in \
                     {dst}. PathShift does not touch that folder; fixing this case will come later.",
                ),
            );
        }
        Health::PointsElsewhere(t) => {
            ui.colored_label(
                YELLOW,
                tr!(
                    "⚠ El enlace ahora apunta a {}, no a {dst}. Alguien lo cambió; PathShift no lo toca.", "⚠ The link now points to {}, not to {dst}. Someone changed it; PathShift does not touch it.",
                    t.display()
                ),
            );
        }
        Health::Other(e) => {
            ui.colored_label(RED, tr!("✖ Problema con el enlace: {e}", "✖ Problem with the link: {e}"));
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
            .button(tr!("🔧 Reparar: apuntar a {}", "🔧 Repair: point to {}", target.display()))
            .on_hover_text(t("Solo cambia el enlace. No mueve ni borra datos.", "Only changes the link. No data is moved or deleted."))
            .clicked()
        {
            let mut c = Confirm::new(Action::Repair, op);
            c.target = Some(target.clone());
            st.confirm = Some(c);
        }
    }

    if op.registered {
        return ui
            .button(t("👁 Dejar de vigilar", "👁 Stop watching"))
            .on_hover_text(t("Lo quita de esta lista. No toca el enlace ni tus datos.", "Removes it from this list. The link and your data are not touched."))
            .clicked();
    }

    let bak = with_suffix(&op.source, BACKUP_SUFFIX);
    let has_bak = !op.same_volume && bak.is_dir();
    if has_bak {
        ui.colored_label(
            YELLOW,
            tr!(
                "El original sigue en {} ocupando unos {}.", "The original is still at {} using about {}.",
                bak.display(),
                human_bytes(op.bytes)
            ),
        );
    } else if !op.same_volume {
        ui.weak(t("Respaldo ya liberado.", "Backup already freed."));
    }

    ui.horizontal(|ui| {
        let ok = health.is_ok();
        let (label, hover) = if permanent {
            (t("🔥 Liberar espacio", "🔥 Free space"), t("Borra para siempre el original apartado (.bak).", "Deletes the set-aside original (.bak) forever."))
        } else {
            (t("🗑 Liberar espacio", "🗑 Free space"), t("Manda el original apartado (.bak) a la Papelera.", "Sends the set-aside original (.bak) to the Recycle Bin."))
        };
        if has_bak
            && ui
                .add_enabled(ok, if permanent { theme::danger(label) } else { egui::Button::new(label) })
                .on_hover_text(hover)
                .clicked()
        {
            st.confirm = Some(Confirm::new(Action::ReleaseSpace, op));
        }
        if ui
            .add_enabled(ok, egui::Button::new(t("↩ Deshacer", "↩ Undo")))
            .on_hover_text(t("Devuelve los datos a su sitio original y quita el enlace.", "Puts the data back in its original place and removes the link."))
            .on_disabled_hover_text(t("Primero hay que reparar el enlace.", "The link has to be repaired first."))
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
            t("¿Liberar espacio?", "Free space?"),
            t("Comprobé que la aplicación funciona bien con los datos movidos", "I checked that the application works fine with the moved data"),
            t("🗑 Mandar a la Papelera", "🗑 Send to the Recycle Bin"),
        ),
        Action::Undo => (
            t("¿Deshacer?", "Undo?"),
            t("Cerré la aplicación que usa esta carpeta", "I closed the application that uses this folder"),
            t("↩ Deshacer", "↩ Undo"),
        ),
        Action::DiscardLeftovers => (
            t("¿Mandar sobrantes a la Papelera?", "Send leftovers to the Recycle Bin?"),
            t("Comprobé que la aplicación funciona bien tras deshacer", "I checked that the application works fine after undoing"),
            t("🗑 Mandar a la Papelera", "🗑 Send to the Recycle Bin"),
        ),
        Action::Repair => (
            t("¿Reparar el enlace?", "Repair the link?"),
            t("Cerré la aplicación que usa esta carpeta", "I closed the application that uses this folder"),
            t("🔧 Reparar", "🔧 Repair"),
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
                        YELLOW,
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
                        "✅ Respaldo borrado para siempre: espacio liberado en {}.", "✅ Backup deleted forever: space freed on {}.",
                        drive_of(&op.source)
                    )
                } else {
                    tr!(
                        "✅ Respaldo enviado a la Papelera. Vacíala para liberar el espacio en {}.", "✅ Backup sent to the Recycle Bin. Empty it to free the space on {}.",
                        drive_of(&op.source)
                    )
                }
            }),
            Action::Undo => mover::undo(&mut j, op.id, &counter, &mover::no_fault).map(|()| {
                tr!(
                    "✅ Deshecho: {} vuelve a ser una carpeta normal con tus datos.", "✅ Undone: {} is a normal folder with your data again.",
                    op.source.display()
                )
            }),
            Action::DiscardLeftovers => mover::discard_leftovers(&mut j, op.id, permanent).map(|()| {
                if permanent {
                    t("✅ Sobrantes borrados para siempre.", "✅ Leftovers deleted forever.").to_owned()
                } else {
                    t("✅ Sobrantes enviados a la Papelera.", "✅ Leftovers sent to the Recycle Bin.").to_owned()
                }
            }),
            Action::Repair => health::repair(&mut j, op.id, &target).map(|()| {
                tr!(
                    "✅ Enlace reparado: {} ahora apunta a {}.", "✅ Link repaired: {} now points to {}.",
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
        Ok(msg) => (GREEN, msg),
        Err(e) => (RED, tr!("❌ {e}. No se borró nada.", "❌ {e}. Nothing was deleted.")),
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
                Action::Repair => t("Reparando el enlace…", "Repairing the link…"),
                _ if job.permanent => t("Borrando…", "Deleting…"),
                _ => t("Enviando a la Papelera…", "Sending to the Recycle Bin…"),
            });
        });
    }
    ui.colored_label(YELLOW, t("No cierres PathShift hasta que termine.", "Do not close PathShift until it finishes."));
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
        }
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
}
