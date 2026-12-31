//! El recuadro de la derecha: qué dice y qué botones tiene en cada momento.

use std::path::Path;

use crate::tr;
use crate::core::i18n::t;
use crate::core::preflight::Level;
use crate::core::settings::Settings;
use crate::core::volume::drive_name;
use crate::ui::guide::{self, Now};
use crate::ui::move_visual::name_of;
use super::{MoveState, Phase};
use super::check::Inputs;
use super::notes::{ended_notes, moved_title};
use super::plan::first_sentence;
use super::run::{Ended, progress_title, RunJob, step_name};

/// Lo que se puede pulsar en el recuadro.
#[derive(Clone, Copy)]
pub(super) enum Action {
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

/// Título, resumen y botones de cada momento.
pub(super) fn now(st: &MoveState, inputs: &Inputs, journal: bool, cfg: &Settings) -> Now<Action> {
    let many = st.many();
    let ready = !inputs.trips.is_empty();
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
    match st.phase() {
        Phase::Moving(job) => moving(job),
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
        Phase::Ended(ended) => ended_now(ended, st.list.iter().filter(|i| !ended.moved(&i.source)).count()),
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
                Some(s) => tr!("Cabe en {} y se puede deshacer", "It fits on {} and can be undone", drive_name(&s.dest_drive)),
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

fn button(text: String, action: Action, primary: bool, enabled: bool, tip: &'static str) -> guide::Button<Action> {
    guide::Button { text: text.into(), action, primary, enabled, tip }
}

fn short(a: &str, b: &str) -> (String, String) {
    (a.to_owned(), b.to_owned())
}

/// Mientras se mueve: por dónde va, parar o cancelar.
fn moving(job: &RunJob) -> Now<Action> {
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

/// Terminó la lista.
fn ended_now(ended: &Ended, left: usize) -> Now<Action> {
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

fn see() -> guide::Button<Action> {
    button(t("Ver en Mis enlaces", "See it in My links").to_owned(), Action::SeeLinks, false, true, "")
}
