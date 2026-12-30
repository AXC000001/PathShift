//! Teclado: cambiar las combinaciones.

use eframe::egui;

use crate::core::i18n::t;
use crate::core::keys::{Act, Keys};
use crate::ui::{help, stepper, theme, yellow};
use super::{SettingsState, split_line};

pub(super) fn not_that_one() -> String {
    t(
        "Esa no se puede: usa Ctrl o Alt con una letra o un número, o una tecla F. Ctrl + C, Ctrl + V y las demás de escribir se quedan como están.",
        "That one will not work: use Ctrl or Alt with a letter or a number, or an F key. Ctrl + C, Ctrl + V and the other typing keys stay as they are.",
    )
    .to_owned()
}

pub(super) fn act_name(act: Act) -> &'static str {
    match act {
        Act::Move => t("Mover carpeta", "Move folder"),
        Act::LinkOnly => t("Solo enlazar", "Link only"),
        Act::Links => t("Mis enlaces", "My links"),
        Act::Find => t("Buscar enlaces", "Find links"),
        Act::Settings => t("Configuración", "Settings"),
        Act::Panel => t("Ver atajos y discos", "Show shortcuts and drives"),
        Act::Bigger => t("Agrandar la interfaz", "Make the interface bigger"),
        Act::Smaller => t("Achicar la interfaz", "Make the interface smaller"),
        Act::Normal => t("Tamaño normal", "Normal size"),
        Act::Help => t("Abrir la Ayuda", "Open Help"),
    }
}

/// Las teclas de las páginas.
pub(super) fn page_keys_section(ui: &mut egui::Ui, st: &mut SettingsState) {
    theme::card(ui, Some(t("Ir a una página", "Go to a page")), |ui| {
        for act in Act::PAGES {
            key_row(ui, st, act);
        }
    });
}

pub(super) fn view_keys_section(ui: &mut egui::Ui, st: &mut SettingsState) {
    theme::card(ui, Some(t("Vista y ayuda", "View and help")), |ui| {
        for act in Act::VIEW {
            key_row(ui, st, act);
        }
    });
}

/// Las que no se cambian, y volver a las de fábrica.
pub(super) fn fixed_keys_section(ui: &mut egui::Ui, st: &mut SettingsState) {
    theme::card(ui, Some(t("Siempre iguales", "Always the same")), |ui| {
        for (name, key) in [
            (t("Añadir las carpetas copiadas", "Add the copied folders"), "Ctrl + V"),
            (t("Cancelar o cerrar", "Cancel or close"), "Esc"),
        ] {
            ui.horizontal(|ui| {
                ui.set_min_height(theme::CONTROL_H);
                ui.label(name);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.allocate_ui_with_layout(egui::vec2(stepper::WIDTH, theme::CONTROL_H), egui::Layout::centered_and_justified(egui::Direction::LeftToRight), |ui| {
                        ui.label(egui::RichText::new(key).color(theme::colors().text_weak));
                    });
                });
            });
        }
        split_line(ui);
        theme::help(ui, t("Pulsa una combinación de arriba y teclea la nueva. Esc cancela.", "Press a combination above and type the new one. Esc cancels."));
        let changed = st.settings.keys != Keys::default();
        if ui.add_enabled(changed, theme::button(t("Restaurar teclas", "Restore keys"))).clicked() {
            st.settings.keys = Keys::default();
            st.stop_catching();
            st.persist_or_warn();
        }
    });
}

/// Qué hace y su combinación: se pulsa y se teclea la nueva.
fn key_row(ui: &mut egui::Ui, st: &mut SettingsState, act: Act) {
    let catching = st.catching == Some(act);
    ui.horizontal(|ui| {
        ui.label(act_name(act));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let text = if catching { t("Pulsa las teclas…", "Press the keys…").to_owned() } else { st.key_text(act) };
            let button = theme::button(text).fill(if catching { theme::colors().selected } else { theme::colors().field });
            let resp = ui.add_sized([stepper::WIDTH, theme::CONTROL_H], button);
            if resp.on_hover_text(t("Púlsalo y teclea la combinación nueva.", "Press it and type the new combination.")).clicked() {
                st.stop_catching();
                st.catching = (!catching).then_some(act);
            }
        });
    });
    help::notice(ui, ("key", act), st.key_error.as_ref().filter(|_| catching).map(|e| (yellow(), e.as_str(), false)), (0.0, 0.0));
}
