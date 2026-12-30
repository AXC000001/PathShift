//! Avanzado: qué permite crear symlinks en esta PC.

use eframe::egui;

use crate::tr;
use crate::core::detector;
use crate::core::i18n::t;
use crate::ui::{green, red, theme, yellow};
use super::SettingsState;

/// Qué permite crear symlinks en este PC (se calcula al abrir y al pulsar «Volver a comprobar»).
pub(super) struct SymlinkStatus {
    developer_mode: bool,
    admin: bool,
    can_create: bool,
}

impl SymlinkStatus {
    pub(super) fn check(fresh: bool) -> Self {
        Self {
            developer_mode: detector::developer_mode(),
            admin: detector::is_admin(),
            can_create: if fresh {
                detector::recheck_symlinks()
            } else {
                detector::can_create_symlinks()
            },
        }
    }
}

pub(super) fn symlink_section(ui: &mut egui::Ui, st: &mut SettingsState) {
    theme::card(ui, Some(t("Permiso para crear symlinks", "Permission to create symlinks")), |ui| {
        theme::help(ui, t("Junction no necesita nada de esto. Symlink necesita una de las dos cosas.", "Junction needs none of this. Symlink needs one of the two."));
        ui.add_space(4.0);
        let s = &st.symlinks;
        let row = |ui: &mut egui::Ui, ok: bool, yes: &str, no: &str| {
            if ok {
                ui.colored_label(green(), format!("\u{E182} {yes}"));
            } else {
                ui.colored_label(yellow(), format!("\u{E4F6} {no}"));
            }
        };
        row(ui, s.developer_mode, t("Modo de desarrollador: activo", "Developer Mode: on"), t("Modo de desarrollador: desactivado", "Developer Mode: off"));
        row(
            ui,
            s.admin,
            t("PathShift está abierto como administrador", "PathShift is running as administrator"),
            t("PathShift no está abierto como administrador", "PathShift is not running as administrator"),
        );
        if s.can_create {
            ui.colored_label(green(), t("\u{E182} Se pueden crear symlinks.", "\u{E182} Symlinks can be created."));
        } else {
            ui.colored_label(red(), t("\u{E4F6} Ahora mismo NO se pueden crear symlinks (usa Junction).", "\u{E4F6} Right now symlinks CANNOT be created (use Junction)."));
        }
        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            if ui
                .button(t("\u{E270} Abrir Modo de desarrollador en Windows", "\u{E270} Open Developer Mode in Windows"))
                .on_hover_text(t("Configuración de Windows > Sistema > Para programadores.", "Windows Settings > System > For developers."))
                .clicked()
            {
                if let Err(e) = detector::open_developer_settings() {
                    st.message = Some((red(), tr!("\u{E4F8} No se pudo abrir la configuración: {e}", "\u{E4F8} Settings could not be opened: {e}")));
                }
            }
            if ui.add(theme::button(t("\u{E094} Volver a comprobar", "\u{E094} Check again"))).clicked() {
                st.symlinks = SymlinkStatus::check(true);
            }
        });
        if !st.symlinks.developer_mode && !st.symlinks.admin {
            ui.add_space(4.0);
            theme::help(
                ui,
                t(
                    "Sin Modo de desarrollador: cierra PathShift y ábrelo con clic derecho > \
                     «Ejecutar como administrador». Ojo: como administrador no se ven las unidades \
                     de red ni las letras creadas con «subst» sin permisos de administrador.",
                    "Without Developer Mode: close PathShift and open it with right click > \
                     «Run as administrator». Note: as administrator you do not see network \
                     drives or letters created with «subst» without administrator rights.",
                ),
            );
        }
    });
}
