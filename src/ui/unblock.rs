//! Lo que se puede hacer cuando algo impide mover: cerrar el programa que estorba o abrir
//! PathShift como administrador. En cuanto algo se cierra, se revisa otra vez solo.

use std::io;
use std::sync::{mpsc, OnceLock};
use std::time::{Duration, Instant};

use eframe::egui;
use egui_phosphor::regular as icon;

use super::{motion, theme};
use crate::core::busy::Watcher;
use crate::core::elevate;
use crate::core::i18n::t;
use crate::core::preflight::Plan;
use crate::core::program::{merge, Asked, Program};
use crate::tr;

/// Lo que tarda un programa normal en cerrarse. Después se dice por qué puede seguir ahí.
const PATIENCE: Duration = Duration::from_secs(3);

/// Lo que se pulsó.
pub enum Want {
    Close(Program),
    /// Preguntar antes de cerrarlo de golpe.
    Doubt(Program),
    Force(Program),
    /// Dejarlo como estaba.
    Leave(Program),
    Admin,
}

/// En qué va cada programa.
enum Step {
    Asked(Asked, Instant),
    Doubt,
    Failed(String),
}

#[derive(Default)]
pub struct Unblock {
    steps: Vec<(Program, Step)>,
    watcher: Watcher,
    /// Esperando a que el usuario responda a Windows.
    admin: Option<mpsc::Receiver<io::Result<bool>>>,
    /// Por qué no se abrió como administrador.
    refused: Option<String>,
}

impl Unblock {
    /// Olvida lo que se hizo: ya se está mirando otra cosa.
    pub fn forget(&mut self) {
        self.steps.clear();
        self.refused = None;
    }

    /// Windows está preguntando: no se empieza nada mientras tanto.
    pub fn waiting(&self) -> bool {
        self.admin.is_some()
    }

    /// ¿Se cerró algo de lo que estorbaba? Entonces hay que revisar otra vez.
    pub fn cleared<'a>(&mut self, ctx: &egui::Context, plans: impl IntoIterator<Item = &'a Plan>) -> bool {
        let mut busy = plans.into_iter().filter_map(|p| p.busy.as_ref()).peekable();
        if busy.peek().is_none() {
            return false;
        }
        ctx.request_repaint_after(Watcher::EVERY);
        let changed = self.watcher.changed(busy);
        if changed {
            self.steps.retain(|(p, _)| !p.changed());
        }
        changed
    }

    /// Recoge la respuesta de Windows. `Some(true)`: ya se abrió la otra ventana.
    pub fn answer(&mut self) -> Option<bool> {
        let answer = match self.admin.as_ref()?.try_recv() {
            Ok(answer) => answer,
            Err(mpsc::TryRecvError::Empty) => return None,
            Err(mpsc::TryRecvError::Disconnected) => Err(io::Error::other(t("se interrumpió", "it was interrupted"))),
        };
        self.admin = None;
        self.refused = match answer {
            Ok(true) => return Some(true),
            Ok(false) => Some(t("No se dio permiso: todo sigue igual.", "Permission was not given: nothing changed.").to_owned()),
            Err(e) => Some(tr!("No se pudo abrir como administrador: {e}", "It could not be opened as administrator: {e}")),
        };
        Some(false)
    }

    /// Hace lo pulsado. `hand_over`: deja la lista para la ventana nueva.
    pub fn act(&mut self, ctx: &egui::Context, want: Want, hand_over: impl FnOnce() -> io::Result<()>) {
        match want {
            Want::Close(p) => {
                let asked = p.ask_to_close();
                self.set(p, Some(Step::Asked(asked, Instant::now())));
            }
            Want::Doubt(p) => self.set(p, Some(Step::Doubt)),
            Want::Leave(p) => self.set(p, None),
            Want::Force(p) => {
                let step = match p.force_close() {
                    Ok(()) => Step::Asked(Asked::Sent, Instant::now()),
                    Err(e) => Step::Failed(e.to_string()),
                };
                self.set(p, Some(step));
            }
            Want::Admin => {
                if let Err(e) = hand_over() {
                    self.refused = Some(tr!("No se pudo guardar la lista para la ventana nueva: {e}", "The list could not be saved for the new window: {e}"));
                    return;
                }
                self.refused = None;
                let (tx, rx) = mpsc::channel();
                let (ctx, over) = (ctx.clone(), elevate::window_in_use());
                std::thread::spawn(move || {
                    let _ = tx.send(elevate::open_again(over));
                    ctx.request_repaint();
                });
                self.admin = Some(rx);
            }
        }
    }

    fn set(&mut self, program: Program, step: Option<Step>) {
        self.steps.retain(|(p, _)| !p.same(&program));
        self.steps.extend(step.map(|s| (program, s)));
    }

    /// Los botones para lo que impide esos planes. `expert`: sin niñera.
    pub fn show<'a>(&self, ui: &mut egui::Ui, plans: impl IntoIterator<Item = &'a Plan>, expert: bool) -> Option<Want> {
        let mut want = None;
        let (mut programs, mut admin) = (Vec::new(), false);
        for plan in plans {
            admin |= plan.needs_admin;
            for p in plan.busy.iter().flat_map(|b| &b.programs).filter(|p| p.closable) {
                merge(&mut programs, p.clone());
            }
        }
        for (n, program) in programs.into_iter().enumerate() {
            let step = self.steps.iter().find(|(p, _)| p.same(&program)).map(|s| &s.1);
            admin |= matches!(step, Some(Step::Asked(Asked::Denied, _)));
            let what = match step {
                None => 0,
                Some(Step::Doubt) => 1,
                Some(Step::Failed(_)) => 2,
                Some(Step::Asked(Asked::Sent, at)) => if at.elapsed() < PATIENCE { 3 } else { 4 },
                Some(Step::Asked(Asked::NoWindow, _)) => 5,
                Some(Step::Asked(Asked::Denied, _)) => 6,
            };
            let id = ("program", n, program.name.clone());
            want = motion::swap(ui, id, what, |ui| program_buttons(ui, program, step, expert)).or(want);
        }
        if admin && can_be_admin() {
            let button = big(ui, format!("{} {}", icon::SHIELD, t("Abrir como administrador", "Open as administrator")));
            let tip = t(
                "Windows te pedirá permiso. PathShift se cierra y se abre con lo que ya elegiste.\n\nComo administrador no se pueden arrastrar carpetas desde el Explorador.",
                "Windows will ask for permission. PathShift closes and opens again with what you already chose.\n\nAs administrator you cannot drag folders from Explorer.",
            );
            if ui.add_enabled(!self.waiting(), button).on_hover_text(tip).clicked() {
                want = Some(Want::Admin);
            }
            theme::unfold_still(ui, "waiting", self.waiting(), |ui| {
                theme::help(ui, t("Responde a la pregunta de Windows.", "Answer the question from Windows."));
            });
        }
        motion::swap(ui, "refused", &self.refused, |ui| {
            if let Some(why) = &self.refused {
                theme::help(ui, why);
                super::help::why(ui, why);
            }
        });
        want
    }
}

/// No cambia mientras la app está abierta.
fn can_be_admin() -> bool {
    static POSSIBLE: OnceLock<bool> = OnceLock::new();
    *POSSIBLE.get_or_init(elevate::possible)
}

/// ¿Se ofrece cerrarlo de golpe? Con niñera solo si no tiene ventana: no hay otra forma de
/// cerrarlo desde aquí. Si la tiene, puede haber algo sin guardar.
fn may_force(step: Option<&Step>, expert: bool) -> bool {
    match step {
        // No tendría permiso.
        Some(Step::Asked(Asked::Denied, _)) => false,
        Some(Step::Asked(Asked::NoWindow, _)) => true,
        _ => expert,
    }
}

/// Un botón a todo el ancho del recuadro.
fn big(ui: &egui::Ui, text: String) -> motion::Button {
    theme::suggested(text).wrap().min_size(egui::vec2(ui.available_width(), theme::CONTROL_H))
}

fn program_buttons(ui: &mut egui::Ui, program: Program, step: Option<&Step>, expert: bool) -> Option<Want> {
    // Sin el «(chrome.exe)» del final, que ya se lee arriba.
    let name = program.name.rsplit_once(" (").map_or(program.name.as_str(), |n| n.0).to_owned();
    match step {
        Some(Step::Doubt) => {
            theme::status(ui, super::red(), &tr!("Se perderá lo que no hayas guardado en {name}.", "Anything you have not saved in {name} will be lost."));
            let mut want = None;
            ui.horizontal_wrapped(|ui| {
                if ui.add(theme::danger(t("Cerrar de golpe", "Force it"))).clicked() {
                    want = Some(Want::Force(program.clone()));
                }
                if ui.add(theme::button(t("No, dejarlo", "No, leave it"))).clicked() {
                    want = Some(Want::Leave(program.clone()));
                }
            });
            return want;
        }
        Some(Step::Asked(Asked::Sent, at)) if at.elapsed() < PATIENCE => {
            ui.horizontal(|ui| {
                ui.add(egui::Spinner::new().size(theme::ICON));
                theme::status(ui, theme::colors().text, &tr!("Cerrando {name}…", "Closing {name}…"));
            });
            return None;
        }
        Some(Step::Asked(Asked::Sent, _)) => theme::help(
            ui,
            &tr!("{name} sigue abierto. Mira si te pide guardar algo, o si está junto al reloj.", "{name} is still open. See if it asks you to save something, or if it is next to the clock."),
        ),
        Some(Step::Asked(Asked::NoWindow, _)) => theme::help(
            ui,
            &tr!("{name} no tiene ninguna ventana. Ciérralo desde su icono, junto al reloj, o fuérzalo.", "{name} has no window. Close it from its icon, next to the clock, or force it."),
        ),
        Some(Step::Asked(Asked::Denied, _)) => {
            theme::help(ui, &tr!("{name} se abrió como administrador. Ciérralo tú, o abre PathShift igual.", "{name} was opened as administrator. Close it yourself, or open PathShift the same way."));
        }
        Some(Step::Failed(e)) => {
            let text = tr!("No se pudo cerrar {name}: {e}", "{name} could not be closed: {e}");
            theme::help(ui, &text);
            super::help::why(ui, &text);
        }
        None => {}
    }
    if ui.add(big(ui, tr!("Cerrar {name}", "Close {name}"))).on_hover_text(t("Como pulsar su X: te dejará guardar.", "Like pressing its X: it will let you save.")).clicked() {
        return Some(Want::Close(program));
    }
    if may_force(step, expert) && ui.add(theme::quiet(t("Forzar cierre", "Force close"))).clicked() {
        return Some(Want::Doubt(program));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn with_the_nanny_only_what_has_no_window_is_forced() {
        let asked = |a| Some(Step::Asked(a, Instant::now()));
        for (step, nanny, expert) in [(None, false, true), (asked(Asked::Sent), false, true), (asked(Asked::NoWindow), true, true), (asked(Asked::Denied), false, false)] {
            assert_eq!((may_force(step.as_ref(), false), may_force(step.as_ref(), true)), (nanny, expert));
        }
    }
}
