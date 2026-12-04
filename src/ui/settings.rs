//! Pestaña «Configuración».

use std::path::PathBuf;

use eframe::egui;

use super::{GREEN, RED, YELLOW};
use crate::core::settings::Settings;

/// Interruptores que piden confirmación al ENCENDERLOS (apagarlos es inmediato).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Toggle {
    Expert,
    OneClick,
    Permanent,
    ProgramDirs,
}

impl Toggle {
    fn get(self, s: &Settings) -> bool {
        match self {
            Toggle::Expert => s.expert,
            Toggle::OneClick => s.one_click,
            Toggle::Permanent => s.permanent_delete,
            Toggle::ProgramDirs => s.allow_program_dirs,
        }
    }

    fn set(self, s: &mut Settings, on: bool) {
        match self {
            Toggle::Expert => {
                s.expert = on;
                if !on {
                    // Al volver la niñera, todo lo peligroso se apaga.
                    s.one_click = false;
                    s.permanent_delete = false;
                    s.allow_program_dirs = false;
                }
            }
            Toggle::OneClick => s.one_click = on,
            Toggle::Permanent => s.permanent_delete = on,
            Toggle::ProgramDirs => s.allow_program_dirs = on,
        }
    }

    fn title(self) -> &'static str {
        match self {
            Toggle::Expert => "¿Despedir a la niñera?",
            Toggle::OneClick => "¿Mover en un clic?",
            Toggle::Permanent => "¿Borrar respaldos para siempre?",
            Toggle::ProgramDirs => "¿Permitir carpetas de programas?",
        }
    }

    fn checkbox(self) -> &'static str {
        match self {
            Toggle::Expert | Toggle::OneClick => "Sé lo que hago",
            Toggle::Permanent => "Entiendo que lo borrado NO se puede recuperar",
            Toggle::ProgramDirs => "Entiendo que algún programa puede dejar de funcionar",
        }
    }

    fn explain(self, ui: &mut egui::Ui) {
        let lines = |ui: &mut egui::Ui, items: &[&str]| {
            for l in items {
                ui.label(*l);
            }
        };
        match self {
            Toggle::Expert => {
                ui.label("Con el modo experto, PathShift deja de preguntar antes de:");
                lines(
                    ui,
                    &[
                        "• Mover y enlazar",
                        "• Liberar espacio",
                        "• Deshacer",
                        "• Descartar sobrantes",
                        "• Reparar un enlace",
                    ],
                );
                ui.add_space(6.0);
                ui.label(
                    "Además aparecerán opciones peligrosas (cada una con su propia advertencia).",
                );
                ui.add_space(6.0);
                ui.colored_label(
                    YELLOW,
                    "Ojo: tendrás que acordarte tú de cerrar la aplicación que usa la carpeta antes de actuar.",
                );
            }
            Toggle::OneClick => {
                ui.label(
                    "«Mover y enlazar» funcionará sin pulsar «Simular» antes: comprueba todo y \
                     mueve de una vez.",
                );
                ui.label(
                    "Las comprobaciones se hacen igual: si algo está mal, no se toca nada y te \
                     dice por qué. Lo que pierdes es ver el plan antes.",
                );
            }
            Toggle::Permanent => {
                ui.colored_label(
                    RED,
                    "⚠ PELIGRO: los respaldos se borrarán PARA SIEMPRE, sin pasar por la Papelera.",
                );
                ui.label(
                    "Afecta a «Liberar espacio» (el original apartado, .pathshift-bak) y a \
                     «Descartar sobrantes». Si después descubres que la aplicación no funciona \
                     con los datos movidos, NO habrá copia para volver atrás.",
                );
                ui.label("A cambio, el espacio se libera al momento (sin vaciar la Papelera).");
                ui.add_space(4.0);
                ui.weak(
                    "Sigue siendo imposible borrar otra cosa: solo copias creadas por PathShift, \
                     y solo cuando el enlace funciona.",
                );
            }
            Toggle::ProgramDirs => {
                ui.colored_label(
                    RED,
                    "⚠ PELIGRO: podrás mover subcarpetas de Program Files y ProgramData.",
                );
                ui.label(
                    "Útil para juegos o programas grandes, pero algunos instaladores, \
                     actualizaciones, antivirus o sistemas antitrampas no se llevan bien con \
                     enlaces y pueden fallar o pedir reinstalar.",
                );
                ui.add_space(4.0);
                ui.weak(
                    "Siguen bloqueados siempre: Windows, la raíz de Program Files / ProgramData y \
                     sus componentes de Windows (WindowsApps, Common Files, Microsoft, «Windows …»).",
                );
            }
        }
    }
}

pub struct SettingsState {
    settings: Settings,
    path: Option<PathBuf>,
    /// Interruptor esperando confirmación para encenderse.
    asking: Option<Toggle>,
    understood: bool,
    message: Option<(egui::Color32, String)>,
}

impl SettingsState {
    pub fn load() -> Self {
        let path = Settings::default_path();
        Self {
            settings: path.as_deref().map(Settings::load).unwrap_or_default(),
            path,
            asking: None,
            understood: false,
            message: None,
        }
    }

    pub fn get(&self) -> &Settings {
        &self.settings
    }

    /// Modo experto: sin ventanas de confirmación.
    pub fn expert(&self) -> bool {
        self.settings.expert
    }

    fn set(&mut self, t: Toggle, on: bool) {
        t.set(&mut self.settings, on);
        let saved = match &self.path {
            Some(p) => self.settings.save(p).map_err(|e| e.to_string()),
            None => Err("no se encontró %LOCALAPPDATA%".to_owned()),
        };
        self.message = Some(match saved {
            Err(e) => (
                RED,
                format!("❌ No se pudo guardar el ajuste ({e}). Vale solo hasta cerrar PathShift."),
            ),
            Ok(()) => match (t, on) {
                (Toggle::Expert, true) => {
                    (YELLOW, "⚡ Niñera despedida: ya no se piden confirmaciones.".into())
                }
                (Toggle::Expert, false) => (
                    GREEN,
                    "✅ La niñera volvió: se piden confirmaciones y se apagaron las opciones peligrosas."
                        .into(),
                ),
                (_, true) => (YELLOW, "⚡ Opción activada.".into()),
                (_, false) => (GREEN, "✅ Opción desactivada.".into()),
            },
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
            st.set(Toggle::Expert, false);
        }
        ui.add_space(10.0);
        danger_options(ui, st);
    } else {
        ui.weak(
            "Quita las ventanas de «¿Seguro?» y las casillas de confirmación. \
             Para quien sabe lo que hace y tiene prisa.",
        );
        ui.add_space(4.0);
        if ui.button("🍼 Despedir a la niñera").clicked() {
            ask(st, Toggle::Expert);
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

fn ask(st: &mut SettingsState, t: Toggle) {
    st.asking = Some(t);
    st.understood = false;
}

fn danger_options(ui: &mut egui::Ui, st: &mut SettingsState) {
    egui::Frame::group(ui.style())
        .stroke(egui::Stroke::new(1.0_f32, RED))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.colored_label(RED, "☠ Opciones peligrosas");
            ui.weak("Cada una pide su propia confirmación. Apagarlas es inmediato.");
            ui.add_space(6.0);
            for (t, label, help) in [
                (
                    Toggle::OneClick,
                    "⚡ Mover en un clic (sin «Simular» antes)",
                    "Las comprobaciones se hacen igual; solo te ahorras ver el plan.",
                ),
                (
                    Toggle::Permanent,
                    "🔥 Borrar respaldos para siempre (sin Papelera)",
                    "Libera el espacio al momento, pero no hay vuelta atrás.",
                ),
                (
                    Toggle::ProgramDirs,
                    "📂 Permitir subcarpetas de Program Files / ProgramData",
                    "Para juegos y programas grandes. Algunos pueden fallar con un enlace.",
                ),
            ] {
                let mut on = t.get(&st.settings);
                if ui.checkbox(&mut on, label).on_hover_text(help).changed() {
                    if on {
                        ask(st, t); // se enciende solo si se confirma
                    } else {
                        st.set(t, false);
                    }
                }
            }
        });
}

fn confirm_window(ctx: &egui::Context, st: &mut SettingsState) {
    let Some(t) = st.asking else { return };
    let (mut go, mut cancel) = (false, false);
    egui::Window::new(t.title())
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            ui.set_width(560.0); // ancho fijo: con un máximo, la ventana "tiembla"
            t.explain(ui);
            ui.add_space(8.0);
            ui.checkbox(&mut st.understood, t.checkbox());
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                cancel = ui.button("Cancelar").clicked();
                let label = if t == Toggle::Expert { "⚡ Despedirla" } else { "Activar" };
                go = ui
                    .add_enabled(st.understood, egui::Button::new(label))
                    .on_disabled_hover_text("Marca la casilla primero.")
                    .clicked();
            });
        });
    if cancel {
        st.asking = None;
    } else if go {
        st.asking = None;
        st.set(t, true);
    }
}
