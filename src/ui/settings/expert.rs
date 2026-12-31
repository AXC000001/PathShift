//! Avanzado: la niñera y las opciones peligrosas, cada una con su aviso.

use eframe::egui;
use egui_phosphor::regular as icon;

use crate::tr;
use crate::core::i18n::{os, t, BIN, SYSTEM};
use crate::core::settings::Settings;
use crate::ui::{green, help, red, theme, yellow};
use super::{said, SettingsState};

/// Lo que se puede encender sin niñera. Encender avisa antes; apagar es inmediato.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Toggle {
    Expert,
    OneClick,
    ProgramDirs,
    NoBackups,
    Permanent,
}

impl Toggle {
    /// Las opciones peligrosas, en el orden en que salen.
    pub(super) const DANGEROUS: [Toggle; 4] = [Toggle::OneClick, Toggle::ProgramDirs, Toggle::NoBackups, Toggle::Permanent];

    pub(super) fn get(self, s: &Settings) -> bool {
        match self {
            Toggle::Expert => s.expert,
            Toggle::OneClick => s.one_click,
            Toggle::ProgramDirs => s.allow_program_dirs,
            Toggle::NoBackups => s.no_backups,
            Toggle::Permanent => s.permanent_delete,
        }
    }

    pub(super) fn set(self, s: &mut Settings, on: bool) {
        match self {
            Toggle::Expert => {
                s.expert = on;
                if !on {
                    // Al volver la niñera, todo lo peligroso se apaga.
                    for danger in Toggle::DANGEROUS {
                        danger.set(s, false);
                    }
                }
            }
            Toggle::OneClick => s.one_click = on,
            Toggle::ProgramDirs => s.allow_program_dirs = on,
            Toggle::NoBackups => s.no_backups = on,
            Toggle::Permanent => s.permanent_delete = on,
        }
    }

    /// Icono, nombre y explicación corta.
    fn label(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Toggle::Expert => ("\u{E774}", t("Niñera", "Nanny"), ""),
            Toggle::OneClick => (
                "\u{E2DE}",
                t("Mover en un clic", "Move in one click"),
                t("Sin esperar a la revisión. Se comprueba todo igual", "Without waiting for the check. Everything is still checked"),
            ),
            Toggle::ProgramDirs => (
                "\u{E256}",
                t("Permitir carpetas protegidas", "Allow protected folders"),
                os!(t("Dentro de Program Files y ProgramData. Windows, nunca", "Inside Program Files and ProgramData. Windows, never"), t("Dentro de /opt. El sistema, nunca", "Inside /opt. The system, never")),
            ),
            Toggle::NoBackups => (
                "\u{E094}",
                t("No guardar respaldos", "Do not keep backups"),
                t("El original se quita en cuanto el enlace funciona", "The original is removed as soon as the link works"),
            ),
            Toggle::Permanent => (
                "\u{E4A6}",
                t("Borrar para siempre", "Delete forever"),
                os!(
                    t("Sin pasar por la Papelera. El espacio se libera al momento", "Without the Recycle Bin. The space is freed at once"),
                    t("Sin pasar por la Papelera. El espacio se libera al momento", "Without the trash. The space is freed at once"),
                ),
            ),
        }
    }

    /// Título y texto del aviso que sale antes de encenderla.
    fn warning(self) -> (&'static str, String) {
        match self {
            Toggle::Expert => (
                t("¿Despedir a la niñera?", "Fire the nanny?"),
                tr!(
                    "Tendrás que acordarte tú de cerrar la aplicación antes de mover.",
                    "You will have to remember to close the application before moving.",
                ),
            ),
            Toggle::OneClick => (
                t("¿Mover en un clic?", "Move in one click?"),
                tr!(
                    "«Mover carpeta» comprueba todo y mueve de una vez. Si algo está mal, no se toca nada. \
                     Lo que pierdes es ver el plan antes.",
                    "«Move folder» checks everything and moves in one go. If something is wrong, nothing is touched. \
                     What you lose is seeing the plan first.",
                ),
            ),
            Toggle::ProgramDirs => (
                t("¿Permitir carpetas protegidas?", "Allow protected folders?"),
                tr!(
                    "Sirve para juegos y programas grandes, pero algunos instaladores, actualizaciones, antivirus o \
                     sistemas antitrampas pueden fallar con un enlace, o pedir reinstalar. {SYSTEM} y sus componentes \
                     siguen bloqueados siempre.",
                    "Useful for games and big programs, but some installers, updates, antivirus or anti-cheat systems \
                     may fail with a link, or ask to reinstall. {SYSTEM} and its components are always blocked.",
                ),
            ),
            Toggle::NoBackups => (
                t("¿No guardar respaldos?", "Stop keeping backups?"),
                tr!(
                    "Al terminar de mover, el original irá a la Papelera sin preguntar. Antes se verifica la copia y se \
                     prueba el enlace, pero la única copia fuera de la Papelera será la del destino.",
                    "When a move finishes, the original will go to the {BIN} without asking. The copy is verified \
                     and the link is tested first, but the only copy outside the {BIN} will be the one at the destination.",
                ),
            ),
            Toggle::Permanent => (
                t("¿Borrar para siempre?", "Delete forever?"),
                tr!(
                    "Los respaldos y sobrantes se borrarán sin pasar por la Papelera. Si después la aplicación no \
                     funciona con los datos movidos, no habrá otra copia. Solo se borran copias hechas por PathShift, \
                     y solo si el enlace funciona.",
                    "Backups and leftovers will be deleted without going through the {BIN}. If the application \
                     later does not work with the moved data, there will be no other copy. Only copies made by PathShift \
                     are deleted, and only if the link works.",
                ),
            ),
        }
    }
}

/// Con niñera o sin ella, y lo que solo se puede encender sin ella.
pub(super) fn expert_section(ui: &mut egui::Ui, st: &mut SettingsState) {
    theme::card(ui, Some(t("Modo experto", "Expert mode")), |ui| {
        let expert = st.settings.expert;
        let leaving = st.asking == Some(Toggle::Expert);
        let width = (ui.available_width() - theme::GAP) / 2.0;
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = theme::GAP;
            let with = (icon::BABY, t("Con niñera", "With nanny"), t("Pregunta antes de cada cambio", "Asks before every change"));
            if theme::big_choice(ui, !expert && !leaving, theme::colors().accent, with, width).clicked() {
                st.asking = None;
                if expert {
                    st.set(Toggle::Expert, false);
                }
            }
            let without = (icon::LIGHTNING, t("Sin niñera", "Without nanny"), t("Actúa al pulsar el botón", "Acts when you press the button"));
            if theme::big_choice(ui, expert || leaving, yellow(), without, width).clicked() && !expert {
                st.ask(Toggle::Expert);
            }
        });
        theme::unfold(ui, "warning", leaving, |ui| {
            ui.add_space(theme::GAP);
            warning_panel(ui, st, Toggle::Expert);
        });

        ui.add_space(theme::GAP);
        ui.horizontal(|ui| {
            ui.label(t("Opciones peligrosas", "Dangerous options"));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let note = if expert { t("Cada una avisa antes", "Each one warns you first") } else { t("Solo sin niñera", "Only without the nanny") };
                theme::help(ui, note);
            });
        });
        ui.add_enabled_ui(expert, |ui| {
            for toggle in Toggle::DANGEROUS {
                danger_row(ui, st, toggle);
                let name = toggle.label().1;
                theme::unfold(ui, ("warning", name), st.asking == Some(toggle), |ui| {
                    warning_panel(ui, st, toggle);
                    ui.add_space(8.0);
                });
            }
        });
        theme::unfold_still(ui, "no way back", expert && st.settings.no_backups && st.settings.permanent_delete, |ui| {
            ui.add_space(4.0);
            theme::status(ui, red(), t(
                "Con las dos últimas encendidas, el original se borra al terminar y no hay vuelta atrás.",
                "With the last two on, the original is deleted at the end and there is no going back.",
            ));
        });
        help::notice(ui, "message", st.message.as_ref().map(said), (8.0, 0.0));
    });
}

/// Una opción peligrosa: nombre, explicación e interruptor.
fn danger_row(ui: &mut egui::Ui, st: &mut SettingsState, toggle: Toggle) {
    let (glyph, name, detail) = toggle.label();
    const H: f32 = 56.0;
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), H), egui::Sense::hover());
    let c = theme::colors();
    ui.painter().hline(rect.x_range(), rect.top(), egui::Stroke::new(1.0_f32, c.border));
    theme::inside(
        ui,
        rect,
        egui::Layout::right_to_left(egui::Align::Center),
        |ui| {
            let on = toggle.get(&st.settings);
            if theme::switch(ui, on || st.asking == Some(toggle), yellow(), name).clicked() {
                if on {
                    st.set(toggle, false);
                } else if st.asking == Some(toggle) {
                    st.asking = None;
                } else {
                    st.ask(toggle); // se enciende solo si se confirma
                }
            }
            ui.add_space(8.0);
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.add_sized([32.0, H], egui::Label::new(egui::RichText::new(glyph).size(theme::ICON_BIG).color(if on { yellow() } else { c.text_weak })).selectable(false));
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.add_space(8.0);
                    ui.label(name);
                    theme::slide(ui, egui::RichText::new(detail).size(theme::SIZE_SMALL).color(c.text_weak));
                });
            });
        },
    );
}

/// El aviso antes de encender algo, dentro de la página y centrado.
fn warning_panel(ui: &mut egui::Ui, st: &mut SettingsState, toggle: Toggle) {
    let (title, text) = toggle.warning();
    let expert = toggle == Toggle::Expert;
    let danger = matches!(toggle, Toggle::Permanent | Toggle::NoBackups);
    let color = if danger { red() } else { yellow() };
    let c = theme::colors();
    let (mut go, mut cancel) = (false, false);
    let panel = theme::card_frame(color.gamma_multiply(0.6)).fill(c.bg).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.vertical_centered(|ui| {
            ui.label(egui::RichText::new(toggle.label().0).size(theme::ICON_HUGE).color(color));
            ui.label(egui::RichText::new(title).font(theme::strong_font(theme::SIZE_BODY)));
            ui.add_space(4.0);
        });
        if expert {
            ui.columns(2, |cols| {
                fact_box(&mut cols[0], t("Ya no preguntará al", "It will no longer ask when you"), yellow(), icon::BELL_SLASH, &[
                    t("Mover carpetas", "Move folders"),
                    t("Liberar espacio", "Free space"),
                    t("Deshacer o reparar", "Undo or repair"),
                    t("Descartar sobrantes", "Discard leftovers"),
                ]);
                fact_box(&mut cols[1], t("Te seguirá protegiendo", "It will still protect you"), green(), icon::SHIELD_CHECK, &[
                    t("Comprueba el espacio", "Checks the space"),
                    t("Verifica cada copia", "Verifies every copy"),
                    &tr!("No toca {SYSTEM}", "Never touches {SYSTEM}"),
                    t("Si algo falla, lo revierte", "If something fails, it rolls back"),
                ]);
            });
            ui.add_space(8.0);
        }
        ui.vertical_centered(|ui| {
            ui.set_max_width(ui.available_width().min(620.0));
            ui.label(egui::RichText::new(text).color(if expert { yellow() } else { c.text }));
        });
        ui.add_space(8.0);
        theme::centered_row(ui, "buttons", |ui| {
            cancel = ui.add(theme::button(if expert { t("Que se quede", "Let her stay") } else { t("Cancelar", "Cancel") })).clicked();
            go = ui.add(theme::primary(if expert { t("Despedirla", "Fire her") } else { t("Activar", "Turn on") })).clicked();
        });
    });
    if st.asking != Some(toggle) {
        // Se está cerrando: sus botones ya no cuentan.
        return;
    }
    if std::mem::take(&mut st.reveal) {
        panel.response.scroll_to_me(None);
    }
    if cancel {
        st.asking = None;
    } else if go {
        st.asking = None;
        st.set(toggle, true);
    }
}

/// Recuadro con un título y cosas cortas, todo centrado.
fn fact_box(ui: &mut egui::Ui, title: &str, color: egui::Color32, glyph: &str, items: &[&str]) {
    theme::lit_frame(ui, theme::card_frame(theme::colors().border), |ui| {
        ui.set_width(ui.available_width());
        ui.vertical_centered(|ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            ui.label(egui::RichText::new(format!("{glyph} {title}")).color(color));
            for item in items {
                ui.label(egui::RichText::new(*item).size(theme::SIZE_SMALL));
            }
        });
    });
}
