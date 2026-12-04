//! Pestaña «Configuración».

use std::path::PathBuf;

use eframe::egui;

use super::create_link::{kind_selector, path_row, pick_folder};
use super::{GREEN, RED, YELLOW};
use crate::core::settings::Settings;
use crate::core::{detector, LinkKind};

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

/// Qué permite crear symlinks en este PC (se calcula al abrir y al pulsar «Volver a comprobar»).
struct SymlinkStatus {
    developer_mode: bool,
    admin: bool,
    can_create: bool,
}

impl SymlinkStatus {
    fn check(fresh: bool) -> Self {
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

pub struct SettingsState {
    settings: Settings,
    /// Lo último guardado en disco (para guardar solo cuando algo cambia).
    saved: Settings,
    path: Option<PathBuf>,
    /// Interruptor esperando confirmación para encenderse.
    asking: Option<Toggle>,
    understood: bool,
    message: Option<(egui::Color32, String)>,
    symlinks: SymlinkStatus,
    /// Cambió el tipo por defecto: la app debe aplicarlo en «Crear enlace».
    kind_changed: bool,
}

impl SettingsState {
    pub fn load() -> Self {
        let path = Settings::default_path();
        let settings: Settings = path.as_deref().map(Settings::load).unwrap_or_default();
        Self {
            saved: settings.clone(),
            settings,
            path,
            asking: None,
            understood: false,
            message: None,
            symlinks: SymlinkStatus::check(false),
            kind_changed: false,
        }
    }

    pub fn get(&self) -> &Settings {
        &self.settings
    }

    /// `true` una sola vez después de cambiar el tipo de enlace por defecto.
    pub fn take_kind_changed(&mut self) -> bool {
        std::mem::take(&mut self.kind_changed)
    }

    /// Guarda en disco si algo cambió desde la última vez.
    fn persist(&mut self) -> Result<(), String> {
        if self.settings == self.saved {
            return Ok(());
        }
        let result = match &self.path {
            Some(p) => self.settings.save(p).map_err(|e| e.to_string()),
            None => Err("no se encontró %LOCALAPPDATA%".to_owned()),
        };
        if result.is_ok() {
            self.saved = self.settings.clone();
        }
        result
    }

    /// Modo experto: sin ventanas de confirmación.
    pub fn expert(&self) -> bool {
        self.settings.expert
    }

    fn set(&mut self, t: Toggle, on: bool) {
        t.set(&mut self.settings, on);
        self.message = Some(match self.persist() {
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
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.add_space(12.0);
            symlink_section(ui, st);
            ui.add_space(16.0);
            defaults_section(ui, st);
            ui.add_space(16.0);
            expert_section(ui, st);
        });
    confirm_window(ui.ctx(), st);
}

fn symlink_section(ui: &mut egui::Ui, st: &mut SettingsState) {
    ui.strong("Permiso para crear symlinks");
    ui.weak("Junction no necesita nada de esto. Symlink necesita una de las dos cosas.");
    ui.add_space(4.0);
    let s = &st.symlinks;
    let row = |ui: &mut egui::Ui, ok: bool, yes: &str, no: &str| {
        if ok {
            ui.colored_label(GREEN, format!("✔ {yes}"));
        } else {
            ui.colored_label(YELLOW, format!("✖ {no}"));
        }
    };
    row(ui, s.developer_mode, "Modo de desarrollador: activo", "Modo de desarrollador: desactivado");
    row(
        ui,
        s.admin,
        "PathShift está abierto como administrador",
        "PathShift no está abierto como administrador",
    );
    if s.can_create {
        ui.colored_label(GREEN, "✔ Se pueden crear symlinks.");
    } else {
        ui.colored_label(RED, "✖ Ahora mismo NO se pueden crear symlinks (usa Junction).");
    }
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        if ui
            .button("⚙ Abrir Modo de desarrollador en Windows")
            .on_hover_text("Configuración de Windows > Sistema > Para programadores.")
            .clicked()
        {
            if let Err(e) = detector::open_developer_settings() {
                st.message = Some((RED, format!("❌ No se pudo abrir la configuración: {e}")));
            }
        }
        if ui.button("🔄 Volver a comprobar").clicked() {
            st.symlinks = SymlinkStatus::check(true);
        }
    });
    if !st.symlinks.developer_mode && !st.symlinks.admin {
        ui.add_space(4.0);
        ui.weak(
            "Sin Modo de desarrollador: cierra PathShift y ábrelo con clic derecho > \
             «Ejecutar como administrador». Ojo: como administrador no se ven las unidades \
             de red ni las letras creadas con «subst» sin permisos de administrador.",
        );
    }
}

fn defaults_section(ui: &mut egui::Ui, st: &mut SettingsState) {
    ui.strong("Valores por defecto");
    ui.add_space(4.0);
    if path_row(
        ui,
        "Carpeta de destino:",
        "Al elegir una carpeta a mover, la «Nueva ubicación» se rellena con esta carpeta \
         + el nombre de la carpeta. Déjalo vacío para no proponer nada.",
        &mut st.settings.default_dest,
        r"D:\AppData",
    ) {
        if let Some(p) = pick_folder("Carpeta de destino por defecto", &st.settings.default_dest) {
            st.settings.default_dest = p.display().to_string();
        }
    }
    let before = st.settings.default_kind;
    kind_selector(ui, &mut st.settings.default_kind, |k| k != LinkKind::Hardlink);
    if st.settings.default_kind != before {
        st.kind_changed = true;
    }
    if let Err(e) = st.persist() {
        st.message = Some((RED, format!("❌ No se pudo guardar el ajuste ({e}).")));
    }
}

fn expert_section(ui: &mut egui::Ui, st: &mut SettingsState) {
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
