//! Pestaña «Configuración».

use std::path::PathBuf;

use eframe::egui;

use super::create_link::{kind_selector, path_row, pick_folder};
use super::{GREEN, RED, YELLOW};
use crate::core::settings::Settings;
use crate::core::i18n::{self, t, Lang};
use crate::core::{detector, LinkKind};
use crate::tr;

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
            Toggle::Expert => t("¿Despedir a la niñera?", "Fire the nanny?"),
            Toggle::OneClick => t("¿Mover en un clic?", "Move in one click?"),
            Toggle::Permanent => t("¿Borrar respaldos para siempre?", "Delete backups forever?"),
            Toggle::ProgramDirs => t("¿Permitir carpetas de programas?", "Allow program folders?"),
        }
    }

    fn checkbox(self) -> &'static str {
        match self {
            Toggle::Expert | Toggle::OneClick => t("Sé lo que hago", "I know what I am doing"),
            Toggle::Permanent => t("Entiendo que lo borrado NO se puede recuperar", "I understand that deleted data CANNOT be recovered"),
            Toggle::ProgramDirs => t("Entiendo que algún programa puede dejar de funcionar", "I understand that some program may stop working"),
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
                ui.label(t("Con el modo experto, PathShift deja de preguntar antes de:", "With expert mode, PathShift stops asking before:"));
                lines(
                    ui,
                    &[
                        t("• Mover y enlazar", "• Move and link"),
                        t("• Liberar espacio", "• Free space"),
                        t("• Deshacer", "• Undo"),
                        t("• Descartar sobrantes", "• Discard leftovers"),
                        t("• Reparar un enlace", "• Repair a link"),
                    ],
                );
                ui.add_space(6.0);
                ui.label(
                    t("Además aparecerán opciones peligrosas (cada una con su propia advertencia).", "Dangerous options will also appear (each with its own warning)."),
                );
                ui.add_space(6.0);
                ui.colored_label(
                    YELLOW,
                    t("Ojo: tendrás que acordarte tú de cerrar la aplicación que usa la carpeta antes de actuar.", "Note: you will have to remember yourself to close the application that uses the folder before acting."),
                );
            }
            Toggle::OneClick => {
                ui.label(t(
                    "«Mover y enlazar» funcionará sin pulsar «Simular» antes: comprueba todo y \
                     mueve de una vez.",
                    "«Move and link» will work without pressing «Simulate» first: it checks everything and \
                     moves in one go.",
                ));
                ui.label(t(
                    "Las comprobaciones se hacen igual: si algo está mal, no se toca nada y te \
                     dice por qué. Lo que pierdes es ver el plan antes.",
                    "The checks still run: if something is wrong, nothing is touched and it \
                     tells you why. What you lose is seeing the plan first.",
                ));
            }
            Toggle::Permanent => {
                ui.colored_label(
                    RED,
                    t("⚠ PELIGRO: los respaldos se borrarán PARA SIEMPRE, sin pasar por la Papelera.", "⚠ DANGER: backups will be deleted FOREVER, without going through the Recycle Bin."),
                );
                ui.label(t(
                    "Afecta a «Liberar espacio» (el original apartado, .pathshift-bak) y a \
                     «Descartar sobrantes». Si después descubres que la aplicación no funciona \
                     con los datos movidos, NO habrá copia para volver atrás.",
                    "It affects «Free space» (the set-aside original, .pathshift-bak) and \
                     «Discard leftovers». If you later find out that the application does not work \
                     with the moved data, there will be NO copy to go back to.",
                ));
                ui.label(t("A cambio, el espacio se libera al momento (sin vaciar la Papelera).", "In return, the space is freed at once (no need to empty the Recycle Bin)."));
                ui.add_space(4.0);
                ui.weak(t(
                    "Sigue siendo imposible borrar otra cosa: solo copias creadas por PathShift, \
                     y solo cuando el enlace funciona.",
                    "It is still impossible to delete anything else: only copies made by PathShift, \
                     and only when the link works.",
                ));
            }
            Toggle::ProgramDirs => {
                ui.colored_label(
                    RED,
                    t("⚠ PELIGRO: podrás mover subcarpetas de Program Files y ProgramData.", "⚠ DANGER: you will be able to move subfolders of Program Files and ProgramData."),
                );
                ui.label(t(
                    "Útil para juegos o programas grandes, pero algunos instaladores, \
                     actualizaciones, antivirus o sistemas antitrampas no se llevan bien con \
                     enlaces y pueden fallar o pedir reinstalar.",
                    "Useful for games or big programs, but some installers, \
                     updates, antivirus or anti-cheat systems do not get along with \
                     links and may fail or ask to reinstall.",
                ));
                ui.add_space(4.0);
                ui.weak(t(
                    "Siguen bloqueados siempre: Windows, la raíz de Program Files / ProgramData y \
                     sus componentes de Windows (WindowsApps, Common Files, Microsoft, «Windows …»).",
                    "Always blocked: Windows, the root of Program Files / ProgramData and \
                     their Windows components (WindowsApps, Common Files, Microsoft, «Windows …»).",
                ));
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
            None => Err(t("no se encontró %LOCALAPPDATA%", "%LOCALAPPDATA% was not found").to_owned()),
        };
        if result.is_ok() {
            self.saved = self.settings.clone();
        }
        result
    }

    /// Al cambiar de idioma: quita el mensaje escrito en el anterior.
    pub fn forget_texts(&mut self) {
        self.message = None;
    }

    /// Modo experto: sin ventanas de confirmación.
    pub fn expert(&self) -> bool {
        self.settings.expert
    }

    fn set(&mut self, toggle: Toggle, on: bool) {
        toggle.set(&mut self.settings, on);
        self.message = Some(match self.persist() {
            Err(e) => (
                RED,
                tr!("❌ No se pudo guardar el ajuste ({e}). Vale solo hasta cerrar PathShift.", "❌ The setting could not be saved ({e}). It only lasts until PathShift is closed."),
            ),
            Ok(()) => match (toggle, on) {
                (Toggle::Expert, true) => {
                    (YELLOW, t("⚡ Niñera despedida: ya no se piden confirmaciones.", "⚡ Nanny fired: confirmations are no longer asked.").into())
                }
                (Toggle::Expert, false) => (
                    GREEN,
                    t("✅ La niñera volvió: se piden confirmaciones y se apagaron las opciones peligrosas.", "✅ The nanny is back: confirmations are asked and dangerous options were turned off.")
                        .into(),
                ),
                (_, true) => (YELLOW, t("⚡ Opción activada.", "⚡ Option turned on.").into()),
                (_, false) => (GREEN, t("✅ Opción desactivada.", "✅ Option turned off.").into()),
            },
        });
    }
}

pub fn show(ui: &mut egui::Ui, st: &mut SettingsState) {
    ui.heading(t("Configuración", "Settings"));
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.add_space(12.0);
            language_section(ui, st);
            ui.add_space(16.0);
            symlink_section(ui, st);
            ui.add_space(16.0);
            defaults_section(ui, st);
            ui.add_space(16.0);
            expert_section(ui, st);
        });
    confirm_window(ui.ctx(), st);
}

/// Idioma de la interfaz. Se aplica al momento y se guarda.
fn language_section(ui: &mut egui::Ui, st: &mut SettingsState) {
    ui.horizontal(|ui| {
        // En los dos idiomas: quien no entienda el actual debe poder encontrarlo.
        ui.strong("🌐 Idioma / Language:");
        let current = st.settings.lang();
        for lang in Lang::ALL {
            if ui.selectable_label(current == lang, lang.name()).clicked() && current != lang {
                st.settings.language = Some(lang);
                i18n::set(lang);
                if let Err(e) = st.persist() {
                    st.message = Some((
                        RED,
                        tr!("❌ No se pudo guardar el ajuste ({e}).", "❌ The setting could not be saved ({e})."),
                    ));
                }
            }
        }
    });
    if st.settings.language.is_none() {
        ui.weak(t(
            "Elegido según el idioma de Windows.",
            "Chosen from the Windows language.",
        ));
    }
}

fn symlink_section(ui: &mut egui::Ui, st: &mut SettingsState) {
    ui.strong(t("Permiso para crear symlinks", "Permission to create symlinks"));
    ui.weak(t("Junction no necesita nada de esto. Symlink necesita una de las dos cosas.", "Junction needs none of this. Symlink needs one of the two."));
    ui.add_space(4.0);
    let s = &st.symlinks;
    let row = |ui: &mut egui::Ui, ok: bool, yes: &str, no: &str| {
        if ok {
            ui.colored_label(GREEN, format!("✔ {yes}"));
        } else {
            ui.colored_label(YELLOW, format!("✖ {no}"));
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
        ui.colored_label(GREEN, t("✔ Se pueden crear symlinks.", "✔ Symlinks can be created."));
    } else {
        ui.colored_label(RED, t("✖ Ahora mismo NO se pueden crear symlinks (usa Junction).", "✖ Right now symlinks CANNOT be created (use Junction)."));
    }
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        if ui
            .button(t("⚙ Abrir Modo de desarrollador en Windows", "⚙ Open Developer Mode in Windows"))
            .on_hover_text(t("Configuración de Windows > Sistema > Para programadores.", "Windows Settings > System > For developers."))
            .clicked()
        {
            if let Err(e) = detector::open_developer_settings() {
                st.message = Some((RED, tr!("❌ No se pudo abrir la configuración: {e}", "❌ Settings could not be opened: {e}")));
            }
        }
        if ui.button(t("🔄 Volver a comprobar", "🔄 Check again")).clicked() {
            st.symlinks = SymlinkStatus::check(true);
        }
    });
    if !st.symlinks.developer_mode && !st.symlinks.admin {
        ui.add_space(4.0);
        ui.weak(t(
            "Sin Modo de desarrollador: cierra PathShift y ábrelo con clic derecho > \
             «Ejecutar como administrador». Ojo: como administrador no se ven las unidades \
             de red ni las letras creadas con «subst» sin permisos de administrador.",
            "Without Developer Mode: close PathShift and open it with right click > \
             «Run as administrator». Note: as administrator you do not see network \
             drives or letters created with «subst» without administrator rights.",
        ));
    }
}

fn defaults_section(ui: &mut egui::Ui, st: &mut SettingsState) {
    ui.strong(t("Valores por defecto", "Defaults"));
    ui.add_space(4.0);
    if path_row(
        ui,
        t("Carpeta de destino:", "Destination folder:"),
        t("Al elegir una carpeta a mover, la «Nueva ubicación» se rellena con esta carpeta \
         + el nombre de la carpeta. Déjalo vacío para no proponer nada.", "When you choose a folder to move, the «New location» is filled with this folder \
         + the folder's name. Leave it empty to suggest nothing."),
        &mut st.settings.default_dest,
        r"D:\AppData",
    ) {
        if let Some(p) = pick_folder(t("Carpeta de destino por defecto", "Default destination folder"), &st.settings.default_dest) {
            st.settings.default_dest = p.display().to_string();
        }
    }
    let before = st.settings.default_kind;
    kind_selector(ui, &mut st.settings.default_kind, |k| k != LinkKind::Hardlink);
    if st.settings.default_kind != before {
        st.kind_changed = true;
    }
    if let Err(e) = st.persist() {
        st.message = Some((RED, tr!("❌ No se pudo guardar el ajuste ({e}).", "❌ The setting could not be saved ({e}).")));
    }
}

fn expert_section(ui: &mut egui::Ui, st: &mut SettingsState) {
    ui.strong(t("Modo experto", "Expert mode"));
    ui.add_space(4.0);
    if st.settings.expert {
        ui.colored_label(
            YELLOW,
            t("⚡ Activo: las acciones se hacen al pulsar el botón, sin preguntar.", "⚡ On: actions run when you press the button, without asking."),
        );
        ui.add_space(4.0);
        if ui.button(t("🍼 Volver a contratar a la niñera", "🍼 Hire the nanny again")).clicked() {
            st.set(Toggle::Expert, false);
        }
        ui.add_space(10.0);
        danger_options(ui, st);
    } else {
        ui.weak(t(
            "Quita las ventanas de «¿Seguro?» y las casillas de confirmación. \
             Para quien sabe lo que hace y tiene prisa.",
            "Removes the «Are you sure?» windows and the confirmation boxes. \
             For people who know what they are doing and are in a hurry.",
        ));
        ui.add_space(4.0);
        if ui.button(t("🍼 Despedir a la niñera", "🍼 Fire the nanny")).clicked() {
            ask(st, Toggle::Expert);
        }
    }
    if let Some((color, msg)) = &st.message {
        ui.add_space(6.0);
        ui.colored_label(*color, msg);
    }
}

fn ask(st: &mut SettingsState, toggle: Toggle) {
    st.asking = Some(toggle);
    st.understood = false;
}

fn danger_options(ui: &mut egui::Ui, st: &mut SettingsState) {
    egui::Frame::group(ui.style())
        .stroke(egui::Stroke::new(1.0_f32, RED))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.colored_label(RED, t("☠ Opciones peligrosas", "☠ Dangerous options"));
            ui.weak(t("Cada una pide su propia confirmación. Apagarlas es inmediato.", "Each one asks for its own confirmation. Turning them off is immediate."));
            ui.add_space(6.0);
            for (toggle, label, help) in [
                (
                    Toggle::OneClick,
                    t("⚡ Mover en un clic (sin «Simular» antes)", "⚡ Move in one click (without «Simulate» first)"),
                    t("Las comprobaciones se hacen igual; solo te ahorras ver el plan.", "The checks still run; you only skip seeing the plan."),
                ),
                (
                    Toggle::Permanent,
                    t("🔥 Borrar respaldos para siempre (sin Papelera)", "🔥 Delete backups forever (no Recycle Bin)"),
                    t("Libera el espacio al momento, pero no hay vuelta atrás.", "Frees the space at once, but there is no going back."),
                ),
                (
                    Toggle::ProgramDirs,
                    t("📂 Permitir subcarpetas de Program Files / ProgramData", "📂 Allow subfolders of Program Files / ProgramData"),
                    t("Para juegos y programas grandes. Algunos pueden fallar con un enlace.", "For games and big programs. Some may fail with a link."),
                ),
            ] {
                let mut on = toggle.get(&st.settings);
                if ui.checkbox(&mut on, label).on_hover_text(help).changed() {
                    if on {
                        ask(st, toggle); // se enciende solo si se confirma
                    } else {
                        st.set(toggle, false);
                    }
                }
            }
        });
}

fn confirm_window(ctx: &egui::Context, st: &mut SettingsState) {
    let Some(toggle) = st.asking else { return };
    let (mut go, mut cancel) = (false, false);
    egui::Window::new(toggle.title())
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            ui.set_width(560.0); // ancho fijo: con un máximo, la ventana "tiembla"
            toggle.explain(ui);
            ui.add_space(8.0);
            ui.checkbox(&mut st.understood, toggle.checkbox());
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                cancel = ui.button(t("Cancelar", "Cancel")).clicked();
                let label = if toggle == Toggle::Expert { t("⚡ Despedirla", "⚡ Fire her") } else { t("Activar", "Turn on") };
                go = ui
                    .add_enabled(st.understood, egui::Button::new(label))
                    .on_disabled_hover_text(t("Marca la casilla primero.", "Tick the box first."))
                    .clicked();
            });
        });
    if cancel {
        st.asking = None;
    } else if go {
        st.asking = None;
        st.set(toggle, true);
    }
}
