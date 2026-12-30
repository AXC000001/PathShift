//! Avanzado: dónde guarda PathShift sus datos.

use std::path::PathBuf;

use eframe::egui;

use crate::tr;
use crate::core::data_dir;
use crate::core::i18n::t;
use crate::ui::{help, red, theme, yellow};
use crate::ui::create_link::pick_folder;
use super::{said, SettingsState};

/// Lo que se pide sobre la carpeta de datos.
pub enum DataRequest {
    /// Llevar los datos a esa carpeta.
    MoveTo(PathBuf),
    /// Usar los que ya hay en esa carpeta.
    Adopt(PathBuf),
    /// Volver a mirar si está disponible.
    Retry,
}

/// Dónde guarda PathShift sus archivos. Solo apunta lo que se pide: el cambio lo hace
/// la app, que es quien tiene abierto el historial.
pub(super) fn data_section(ui: &mut egui::Ui, st: &mut SettingsState) {
    theme::card(ui, Some(t("Datos de PathShift", "PathShift data")), |ui| {
        theme::help(ui, t(
            "Aquí se guardan tus ajustes, atajos y el historial de enlaces.",
            "Your settings, shortcuts and link history are kept here.",
        ));
        ui.add_space(4.0);
        let home = data_dir::home();
        match &st.data_dir {
            Ok(dir) => {
                let at_home = home.as_ref() == Some(dir);
                theme::slide(ui, dir.display().to_string());
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    if ui.add(theme::button(t("Cambiar", "Change"))).clicked() {
                        if let Some(p) = pick_folder(t("Carpeta para los datos de PathShift", "Folder for PathShift's data"), "") {
                            st.data_request = Some(DataRequest::MoveTo(p));
                        }
                    }
                    if ui.add_enabled(!at_home, theme::button(t("Volver al original", "Back to the original"))).clicked() {
                        st.data_request = home.map(DataRequest::MoveTo);
                    }
                });
            }
            Err(e) => {
                theme::status(ui, red(), &tr!("No se pueden leer los datos: {e}.", "The data cannot be read: {e}."));
                help::why(ui, e);
                ui.horizontal(|ui| {
                    if ui.add(theme::suggested(t("Volver a probar", "Try again"))).clicked() {
                        st.data_request = Some(DataRequest::Retry);
                    }
                    let fresh = ui.add(theme::button(t("Usar la carpeta original", "Use the original folder"))).on_hover_text(t(
                        "Empieza con un historial vacío. El de la otra carpeta no se toca.",
                        "Starts with an empty history. The one in the other folder is not touched.",
                    ));
                    if fresh.clicked() {
                        st.data_request = home.map(DataRequest::Adopt);
                    }
                });
            }
        }
        if let Some(dir) = st.data_found.clone() {
            theme::status(ui, yellow(), &tr!(
                "En {} ya hay datos de PathShift. No se cambió nada.", "There is already PathShift data in {}. Nothing was changed.",
                dir.display()
            ));
            ui.horizontal(|ui| {
                let hint = t("Los de ahora se quedan donde están, sin usarse.", "The current ones stay where they are, unused.");
                if ui.add(theme::button(t("Usar esos datos", "Use that data"))).on_hover_text(hint).clicked() {
                    st.data_request = Some(DataRequest::Adopt(dir));
                }
                if ui.add(theme::button(t("Dejarlo como está", "Leave it as it is"))).clicked() {
                    st.data_found = None;
                }
            });
        }
        help::notice(ui, "data", st.data_message.as_ref().map(said), (0.0, 0.0));
    });
}
