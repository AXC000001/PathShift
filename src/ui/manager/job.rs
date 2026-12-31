//! Lo que se pidió, en segundo plano: liberar, deshacer o reparar, uno o varios.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use eframe::egui;

use crate::tr;
use crate::app::{lock, SharedJournal};
use crate::core::{count, health, human_bytes, mover};
use crate::core::awake::Awake;
use crate::core::i18n::{os, t, BIN};
use crate::core::journal::{Journal, Operation};
use crate::ui::{green, motion, red, theme, yellow};
use crate::ui::rate::Rate;
use super::{drive_of, ManagerState};
use super::confirm::{Action, Confirm};

/// Lo que se cuenta al terminar. `partial`: con alguno no se pudo.
pub(super) struct Done {
    pub(super) text: String,
    pub(super) partial: bool,
}

pub(super) struct Job {
    pub(super) action: Action,
    pub(super) rx: mpsc::Receiver<Result<Done, String>>,
    pub(super) copied: Arc<AtomicU64>,
    pub(super) total: u64,
    pub(super) permanent: bool,
    rate: RefCell<Rate>,
}

/// Hace lo mismo con cada uno; si uno falla se sigue con los demás.
fn each(many: &[(Operation, PathBuf)], mut act: impl FnMut(&Operation, &Path) -> std::io::Result<()>, done: impl Fn(usize, String) -> String) -> std::io::Result<Done> {
    let (mut ok, mut bytes, mut failed, mut halfway) = (0, 0, Vec::new(), false);
    for (op, target) in many {
        match act(op, target) {
            Ok(()) => (ok, bytes) = (ok + 1, bytes + op.bytes),
            Err(e) => {
                halfway |= mover::was_halfway(&e);
                failed.push(format!("{}: {e}", op.source.display()));
            }
        }
    }
    if ok == 0 {
        let text = failed.join(". ");
        return Err(if halfway { mover::halfway(text) } else { std::io::Error::other(text) });
    }
    let mut text = done(ok, human_bytes(bytes));
    if !failed.is_empty() {
        text.push_str(&tr!(" No se pudo con {}", " It was not possible with {}", failed.join(". ")));
    }
    Ok(Done { text, partial: !failed.is_empty() })
}

/// `permanent`: borrar respaldos para siempre en vez de a la Papelera (modo experto).
pub(super) fn start_job(ctx: &egui::Context, journal: SharedJournal, c: &Confirm, permanent: bool) -> Job {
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
                        tr!("\u{E184} {what} en la Papelera. Vacíala para recuperar {size}.", "\u{E184} {what} in the {BIN}. Empty it to get {size} back.")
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
        let _ = tx.send(result.map_err(|e| failure(&e)));
        ctx.request_repaint();
    });
    Job { action: c.action, rx, copied, total, permanent, rate: RefCell::default() }
}

/// Por qué no se pudo, y que no se borró nada: solo si es verdad.
fn failure(e: &std::io::Error) -> String {
    if mover::was_halfway(e) { tr!("\u{E4F8} {e}.", "\u{E4F8} {e}.") } else { tr!("\u{E4F8} {e}. No se borró nada.", "\u{E4F8} {e}. Nothing was deleted.") }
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
                    "\u{E184} Respaldo enviado a la Papelera. Vacíala para liberar el espacio en {}.", "\u{E184} Backup sent to the {BIN}. Empty it to free the space on {}.",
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
                tr!("\u{E184} Sobrantes enviados a la Papelera.", "\u{E184} Leftovers sent to the {BIN}.")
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

pub(super) fn poll_job(st: &mut ManagerState) {
    let Some(job) = &st.job else { return };
    let result = match job.rx.try_recv() {
        Ok(r) => r,
        Err(mpsc::TryRecvError::Empty) => return,
        Err(mpsc::TryRecvError::Disconnected) => {
            // No se sabe hasta dónde llegó: no se promete nada.
            Err(t("\u{E4F8} La operación se detuvo inesperadamente.", "\u{E4F8} The operation stopped unexpectedly.").to_owned())
        }
    };
    st.job = None;
    st.checked = false; // volver a revisar los enlaces
    st.message = Some(match result {
        Ok(done) => (if done.partial { yellow() } else { green() }, done.text),
        Err(e) => (red(), e),
    });
}

pub(super) fn show_progress(ui: &mut egui::Ui, job: &Job) {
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
                _ => os!(t("Enviando a la Papelera…", "Sending to the Recycle Bin…"), t("Enviando a la Papelera…", "Sending to the trash…")),
            });
        });
    }
    ui.colored_label(yellow(), t("No cierres PathShift hasta que termine.", "Do not close PathShift until it finishes."));
    ui.ctx().request_repaint_after(Duration::from_millis(100));
}
