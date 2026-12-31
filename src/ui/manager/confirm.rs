//! La pregunta antes de tocar un enlace: qué se va a hacer y qué pasará.

use std::path::{Path, PathBuf};

use eframe::egui;

use crate::core::safe_fs::REPLACED_SUFFIX;
use crate::tr;
use crate::app::SharedJournal;
use crate::core::{human_bytes, mover};
use crate::core::i18n::{os, t, BIN};
use crate::core::journal::Operation;
use crate::core::preflight::{BACKUP_SUFFIX, with_suffix};
use crate::core::settings::Settings;
use crate::ui::{motion, theme, yellow};
use super::{drive_of, ManagerState, small};
use super::job::start_job;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Action {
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

pub(super) struct Confirm {
    pub(super) action: Action,
    pub(super) op: Operation,
    pub(super) checked: bool,
    /// Para `Repair` y `Rename`: la ruta nueva.
    pub(super) target: Option<PathBuf>,
    /// Para las acciones de varios: cada uno y, al reparar, la ruta nueva.
    pub(super) many: Vec<(Operation, PathBuf)>,
}

impl Confirm {
    pub(super) fn new(action: Action, op: &Operation) -> Self {
        Self {
            action,
            op: op.clone(),
            checked: false,
            target: None,
            many: Vec::new(),
        }
    }

    pub(super) fn many(action: Action, many: Vec<(Operation, PathBuf)>) -> Option<Self> {
        let first = Self::new(action, &many.first()?.0);
        Some(Self { many, ..first })
    }

    /// Liberar uno o varios.
    pub(super) fn release(ops: &[Operation]) -> Option<Self> {
        match ops {
            [one] => Some(Self::new(Action::ReleaseSpace, one)),
            _ => Self::many(Action::ReleaseMany, ops.iter().map(|o| (o.clone(), PathBuf::new())).collect()),
        }
    }

    pub(super) fn repair(op: &Operation, target: &Path) -> Self {
        Self { target: Some(target.to_owned()), ..Self::new(Action::Repair, op) }
    }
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
    let (title, checkbox, go_label) = question(c.action);
    let (mut start, mut cancel) = (false, false);

    let shown = egui::Window::new(title)
        .collapsible(false)
        .resizable(false)
        .constrain_to(theme::room(ctx))
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            ui.set_width(560.0); // ancho fijo: con un máximo, la ventana "tiembla"
            explain(ui, c);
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

fn to_bin() -> &'static str {
    os!(t("\u{E4A6} Mandar a la Papelera", "\u{E4A6} Send to the Recycle Bin"), t("\u{E4A6} Mandar a la Papelera", "\u{E4A6} Send to the trash"))
}

/// El título, lo que hay que marcar y el botón que lo hace.
fn question(action: Action) -> (&'static str, &'static str, &'static str) {
    match action {
        Action::ReleaseSpace => (
            t("¿Liberar espacio?", "Free space?"),
            t("Comprobé que la aplicación funciona bien con los datos movidos", "I checked that the application works fine with the moved data"),
            to_bin(),
        ),
        Action::Undo => (
            t("¿Deshacer?", "Undo?"),
            t("Cerré la aplicación que usa esta carpeta", "I closed the application that uses this folder"),
            t("\u{E08A} Deshacer", "\u{E08A} Undo"),
        ),
        Action::DiscardLeftovers => (
            os!(t("¿Mandar sobrantes a la Papelera?", "Send leftovers to the Recycle Bin?"), t("¿Mandar sobrantes a la Papelera?", "Send leftovers to the trash?")),
            t("Comprobé que la aplicación funciona bien tras deshacer", "I checked that the application works fine after undoing"),
            to_bin(),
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
            to_bin(),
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
    }
}

/// Qué va a pasar exactamente.
fn explain(ui: &mut egui::Ui, c: &Confirm) {
    let op = &c.op;
    if !c.many.is_empty() {
        many_list(ui, c.action, &c.many);
    }
    match c.action {
        Action::ReleaseMany => {
            ui.colored_label(yellow(), tr!(
                "Ojo: el espacio vuelve al vaciar la Papelera, no antes.",
                "Note: the space comes back when you empty the {BIN}, not before.",
            ));
            ui.label(t("Podrás seguir deshaciendo: los datos se copiarían de vuelta.", "You will still be able to undo: the data would be copied back."));
        }
        Action::UndoMany => {
            ui.label(t("Van una por una. Si una falla, su enlace queda como está y se sigue con las demás.", "They go one by one. If one fails, its link stays as it is and the rest continue."));
        }
        Action::RepairMany => {
            ui.label(t("No se mueve ni se borra ningún dato: solo cambian los enlaces.", "No data is moved or deleted: only the links change."));
        }
        Action::ReleaseSpace => explain_release(ui, op),
        Action::Undo => explain_undo(ui, op),
        Action::DiscardLeftovers => {
            let list: Vec<String> = mover::leftovers(op)
                .iter()
                .map(|p| p.display().to_string())
                .collect();
            ui.label(tr!("Se enviará a la Papelera: {}", "It will be sent to the {BIN}: {}", list.join(", ")));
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
        Action::Relink => explain_relink(ui, op),
    }
}

/// Mandar el respaldo a la Papelera.
fn explain_release(ui: &mut egui::Ui, op: &Operation) {
    let bak = with_suffix(&op.source, BACKUP_SUFFIX);
    let size = human_bytes(op.bytes);
    ui.label(os!(
        tr!("Se enviará {} (unos {size}) a la Papelera de reciclaje.", "{} (about {size}) will be sent to the Recycle Bin.", bak.display()),
        tr!("Se enviará {} (unos {size}) a la Papelera.", "{} (about {size}) will be sent to the trash.", bak.display()),
    ));
    ui.colored_label(
        yellow(),
        tr!(
            "Ojo: mientras esté en la Papelera sigue ocupando espacio en {}. \
             Vacía la Papelera para liberarlo de verdad.",
            "Note: while it is in the {BIN} it still uses space on {}. \
             Empty the {BIN} to really free it.",
            drive_of(&op.source)
        ),
    );
    ui.label(tr!(
        "Podrás seguir deshaciendo: los datos se copiarían de vuelta desde {}.", "You will still be able to undo: the data would be copied back from {}.",
        op.dest.display()
    ));
}

/// Traer los datos de vuelta.
fn explain_undo(ui: &mut egui::Ui, op: &Operation) {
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
            tr!("Las copias que sobren no se borran: podrás mandarlas a la Papelera después.", "Leftover copies are not deleted: you can send them to the {BIN} later."),
        );
    }
    ui.label(t("Si algo falla, el enlace queda como está y no se pierde nada.", "If something fails, the link stays as it is and nothing is lost."));
}

/// Apartar la carpeta nueva y volver a poner el enlace.
fn explain_relink(ui: &mut egui::Ui, op: &Operation) {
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
