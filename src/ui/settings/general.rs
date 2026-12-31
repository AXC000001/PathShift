//! General: idioma, qué pasa al cerrar, valores de partida, menú de aplicaciones, clic derecho y versión.

use std::sync::mpsc;

use eframe::egui;

use crate::tr;
use crate::core::{LinkKind, app_menu, shell_menu, update};
use crate::core::sys::links::KINDS;
use crate::core::i18n::{Lang, os, t};
use crate::ui::{green, help, red, theme, yellow};
use crate::ui::create_link::{path_row, pick_folder, symlink_hint};
use crate::ui::move_visual::OTHER_DRIVE;
use crate::ui::stepper::Choice;
use super::{choice_row, SettingsState};
use super::look::hint;

/// Búsqueda de una versión nueva (solo al pulsar el botón).
#[derive(Default)]
pub(super) enum Update {
    #[default]
    NotAsked,
    Asking(mpsc::Receiver<Result<Option<String>, String>>),
    Answer(Result<Option<String>, String>),
}

/// PathShift en el menú de aplicaciones o en Inicio.
pub(super) fn app_menu_section(ui: &mut egui::Ui, st: &mut SettingsState) {
    theme::card(ui, Some(os!(t("Menú Inicio", "Start menu"), t("Menú de aplicaciones", "Application menu"))), |ui| {
        let mut on = st.app_menu;
        let text = os!(t("PathShift en el menú Inicio", "PathShift in the Start menu"), t("PathShift en el menú de aplicaciones, con su icono", "PathShift in the application menu, with its icon"));
        if ui.checkbox(&mut on, text).changed() {
            let result = if on { app_menu::turn_on() } else { app_menu::turn_off() };
            st.app_menu = app_menu::is_on();
            st.app_menu_error = result.err().map(|e| tr!("No se pudo cambiar el menú: {e}", "The menu could not be changed: {e}"));
        }
        theme::help(ui, t(
            "Si cambias PathShift de carpeta, se corrige al abrirlo. Apágalo antes de borrar PathShift.",
            "If you move PathShift to another folder, it is fixed when you open it. Turn it off before deleting PathShift.",
        ));
        help::notice(ui, "app menu", st.app_menu_error.as_ref().map(|e| (red(), e.as_str(), true)), (0.0, 0.0));
    });
}

/// «Mover con PathShift» en el clic derecho de las carpetas.
pub(super) fn explorer_section(ui: &mut egui::Ui, st: &mut SettingsState) {
    theme::card(ui, Some(t("Explorador de Windows", "File Explorer")), |ui| {
        let mut on = st.shell_menu;
        if ui
            .checkbox(&mut on, t("«Mover con PathShift» al hacer clic derecho en carpetas", "«Move with PathShift» when you right-click folders"))
            .changed()
        {
            let result = if on { shell_menu::turn_on() } else { shell_menu::turn_off() };
            st.shell_menu = shell_menu::is_on();
            st.shell_error = result
                .err()
                .map(|e| tr!("No se pudo cambiar el menú del Explorador: {e}", "The Explorer menu could not be changed: {e}"));
        }
        theme::help(ui, t(
            "En Windows 11 sale en «Mostrar más opciones». Sirve con varias carpetas a la vez. Solo abre PathShift con ellas puestas: no mueve nada. \
             Apágalo antes de borrar PathShift.",
            "In Windows 11 it is under «Show more options». It works with several folders at once. It only opens PathShift with them filled in: nothing is moved. \
             Turn it off before deleting PathShift.",
        ));
        help::notice(ui, "shell", st.shell_error.as_ref().map(|e| (red(), e.as_str(), true)), (0.0, 0.0));
    });
}

/// Versión y búsqueda de una nueva. No descarga ni instala: abre la página.
pub(super) fn about_section(ui: &mut egui::Ui, st: &mut SettingsState) {
    if let Update::Asking(rx) = &st.update {
        match rx.try_recv() {
            Ok(answer) => st.update = Update::Answer(answer),
            Err(mpsc::TryRecvError::Empty) => {}
            Err(mpsc::TryRecvError::Disconnected) => st.update = Update::NotAsked,
        }
    }
    theme::card(ui, Some(&tr!("PathShift {}", "PathShift {}", update::VERSION)), |ui| {
        ui.horizontal(|ui| {
            let asking = matches!(st.update, Update::Asking(_));
            if ui.add_enabled(!asking, theme::button(t("Buscar actualizaciones", "Check for updates"))).clicked() {
                let (tx, rx) = mpsc::channel();
                let ctx = ui.ctx().clone();
                std::thread::spawn(move || {
                    let _ = tx.send(update::check());
                    ctx.request_repaint();
                });
                st.update = Update::Asking(rx);
            }
            if ui.add(theme::button(t("Ver en GitHub", "View on GitHub"))).clicked() {
                ui.ctx().open_url(egui::OpenUrl::new_tab(update::REPO_URL));
            }
            if asking {
                ui.spinner();
            }
        });
        let new = if let Update::Answer(Ok(Some(new))) = &st.update { Some(new) } else { None };
        theme::unfold_still(ui, "new version", new.is_some(), |ui| {
            let Some(new) = new else { return };
            theme::status(ui, yellow(), &tr!("Hay una versión nueva: {new}", "There is a new version: {new}"));
            if ui.add(theme::suggested(t("Abrir la página de descarga", "Open the download page"))).clicked() {
                ui.ctx().open_url(egui::OpenUrl::new_tab(update::DOWNLOAD_URL));
            }
        });
        let failed = if let Update::Answer(Err(e)) = &st.update { tr!("No se pudo buscar: {e}", "The check failed: {e}") } else { String::new() };
        let answer = match &st.update {
            Update::Answer(Ok(None)) => Some((green(), t("Tienes la última versión.", "You have the latest version."), false)),
            Update::Answer(Err(_)) => Some((red(), failed.as_str(), true)),
            _ => None,
        };
        help::notice(ui, "update", answer, (0.0, 0.0));
        theme::help(ui, t(
            "Solo se conecta a internet si pulsas el botón. Software libre (GPL-3.0 o posterior).",
            "It only connects to the internet if you press the button. Free software (GPL-3.0 or later).",
        ));
    });
}

pub(super) fn general_section(ui: &mut egui::Ui, st: &mut SettingsState) {
    theme::card(ui, None, |ui| language_rows(ui, st));
}

/// Qué pasa al cerrar la ventana.
pub(super) fn closing_section(ui: &mut egui::Ui, st: &mut SettingsState) {
    theme::card(ui, Some(t("Al cerrar la ventana", "When you close the window")), |ui| {
        let text = t("Dejar PathShift en la bandeja, junto al reloj", "Keep PathShift in the tray, next to the clock");
        if ui.checkbox(&mut st.settings.close_to_tray, text).changed() {
            st.persist_or_warn();
        }
        theme::help(ui, t(
            "Una copia en marcha sigue sola y te avisa al terminar. Pulsa el icono para volver; para cerrarlo del todo, clic derecho > «Salir». \
             Si no ves el icono, está en la flechita ^ junto al reloj.",
            "A running copy keeps going on its own and tells you when it is done. Press the icon to come back; to close it for good, right click > «Quit». \
             If you do not see the icon, it is under the little arrow ^ next to the clock.",
        ));
    });
}

/// Idioma de la interfaz. Se guarda; lo aplica la app en el siguiente fotograma, o este saldría en dos idiomas.
fn language_rows(ui: &mut egui::Ui, st: &mut SettingsState) {
    let options = Lang::ALL.map(|l| Choice::new(l, l.name()));
    // En los dos idiomas: quien no entienda el actual debe poder encontrarlo.
    if let Some(chosen) = choice_row(ui, "Idioma / Language", st.settings.lang(), &options) {
        st.settings.language = Some(chosen);
        st.persist_or_warn();
    }
    hint(ui, "windows_language", st.settings.language.is_none(), os!(t("Elegido según el idioma de Windows.", "Chosen from the Windows language."), t("Elegido según el idioma del sistema.", "Chosen from the system language.")));
}

pub(super) fn defaults_section(ui: &mut egui::Ui, st: &mut SettingsState) {
    theme::card(ui, Some(t("Valores por defecto", "Defaults")), |ui| theme::form(ui, |ui| {
        if path_row(
            ui,
            t("Carpeta destino", "Destination"),
            t(
                "Al elegir una carpeta a mover, la «Nueva ubicación» se rellena con esta carpeta \
                 + el nombre de la carpeta. Déjalo vacío para no proponer nada.",
                "When you choose a folder to move, the «New location» is filled with this folder \
                 + the folder's name. Leave it empty to suggest nothing.",
            ),
            &mut st.settings.default_dest,
            OTHER_DRIVE,
        ) {
            if let Some(p) = pick_folder(t("Carpeta de destino por defecto", "Default destination folder"), &st.settings.default_dest) {
                st.settings.default_dest = p.display().to_string();
            }
        }
        // Con uno solo no hay nada que elegir.
        if KINDS.len() < 2 {
            return;
        }
        // Hardlink no sirve para carpetas: solo sale si ya estaba puesto a mano en el archivo.
        let current = st.settings.default_kind;
        let kinds: Vec<_> =
            KINDS.iter().filter(|k| **k != LinkKind::Hardlink || **k == current).map(|k| Choice::new(*k, k.label())).collect();
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            if let Some(kind) = choice_row(ui, t("Tipo de enlace", "Link type"), current, &kinds) {
                st.settings.default_kind = kind;
                st.kind_changed = true;
            }
            theme::help(ui, st.settings.default_kind.summary());
        });
        symlink_hint(ui, st.settings.default_kind);
    }));
    if let Err(e) = st.persist() {
        st.message = Some((red(), tr!("\u{E4F8} No se pudo guardar el ajuste ({e}).", "\u{E4F8} The setting could not be saved ({e}).")));
    }
}
