//! Pestaña «Configuración».

use std::path::PathBuf;

use eframe::egui;

use super::{GREEN, RED, YELLOW};
use crate::core::settings::Settings;

pub struct SettingsState {
    settings: Settings,
    path: Option<PathBuf>,
    /// Ventana de confirmación para activar el modo experto.
    asking: bool,
    understood: bool,
    message: Option<(egui::Color32, String)>,
}

impl SettingsState {
    pub fn load() -> Self {
        let path = Settings::default_path();
        Self {
            settings: path.as_deref().map(Settings::load).unwrap_or_default(),
            path,
            asking: false,
            understood: false,
            message: None,
        }
    }

    /// Modo experto: sin ventanas de confirmación.
    pub fn expert(&self) -> bool {
        self.settings.expert
    }

    fn set_expert(&mut self, on: bool) {
        self.settings.expert = on;
        let saved = match &self.path {
            Some(p) => self.settings.save(p).map_err(|e| e.to_string()),
            None => Err("no se encontró %LOCALAPPDATA%".to_owned()),
        };
        self.message = Some(match (saved, on) {
            (Err(e), _) => (
                RED,
                format!("❌ No se pudo guardar el ajuste ({e}). Vale solo hasta cerrar PathShift."),
            ),
            (Ok(()), true) => (YELLOW, "⚡ Niñera despedida: ya no se piden confirmaciones.".into()),
            (Ok(()), false) => (GREEN, "✅ La niñera volvió: se piden confirmaciones otra vez.".into()),
        });
    }
}

pub fn show(ui: &mut egui::Ui, st: &mut SettingsState) {
    ui.heading("Configuración");
    ui.add_space(12.0);

    ui.strong("Modo experto");
    ui.add_space(4.0);
    if st.settings.expert {
        ui.colored_label(
            YELLOW,
            "⚡ Activo: las acciones se hacen al pulsar el botón, sin preguntar.",
        );
        ui.add_space(4.0);
        if ui.button("🍼 Volver a contratar a la niñera").clicked() {
            st.set_expert(false);
        }
    } else {
        ui.weak(
            "Quita las ventanas de «¿Seguro?» y las casillas de confirmación. \
             Para quien sabe lo que hace y tiene prisa.",
        );
        ui.add_space(4.0);
        if ui.button("🍼 Despedir a la niñera").clicked() {
            st.asking = true;
            st.understood = false;
        }
    }
    if let Some((color, msg)) = &st.message {
        ui.add_space(6.0);
        ui.colored_label(*color, msg);
    }

    ui.add_space(16.0);
    ui.weak("Más ajustes (modo de desarrollador, carpeta y tipo por defecto) llegarán pronto.");

    confirm_window(ui.ctx(), st);
}

fn confirm_window(ctx: &egui::Context, st: &mut SettingsState) {
    if !st.asking {
        return;
    }
    let (mut go, mut cancel) = (false, false);
    egui::Window::new("¿Despedir a la niñera?")
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            ui.set_width(560.0); // ancho fijo: con un máximo, la ventana "tiembla"
            ui.label("Con el modo experto, PathShift deja de preguntar antes de:");
            for line in [
                "• Mover y enlazar",
                "• Liberar espacio (mandar el original a la Papelera)",
                "• Deshacer",
                "• Mandar sobrantes a la Papelera",
                "• Reparar un enlace",
            ] {
                ui.label(line);
            }
            ui.add_space(6.0);
            ui.label("Lo que SIGUE protegiéndote (no se puede quitar):");
            for line in [
                "• Rutas prohibidas (Windows, Program Files, raíz del disco…)",
                "• La simulación antes de mover y la reversión automática si algo falla",
                "• Nada se borra para siempre: todo va a la Papelera",
            ] {
                ui.label(line);
            }
            ui.add_space(6.0);
            ui.colored_label(
                YELLOW,
                "Ojo: tendrás que acordarte tú de cerrar la aplicación que usa la carpeta antes de actuar.",
            );
            ui.add_space(8.0);
            ui.checkbox(&mut st.understood, "Sé lo que hago");
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                cancel = ui.button("Cancelar").clicked();
                go = ui
                    .add_enabled(st.understood, egui::Button::new("⚡ Despedirla"))
                    .on_disabled_hover_text("Marca la casilla primero.")
                    .clicked();
            });
        });
    if cancel {
        st.asking = false;
    } else if go {
        st.asking = false;
        st.set_expert(true);
    }
}
