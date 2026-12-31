//! Pestaña «Configuración».

mod data;
mod effects;
mod expert;
mod general;
mod keyboard;
mod look;
mod symlinks;
#[cfg(test)]
mod tests;

use std::path::PathBuf;

use eframe::egui;

use crate::tr;
use crate::core::{app_menu, data_dir, shell_menu};
use crate::core::effects::Fx;
use crate::core::i18n::t;
use crate::core::interface::Interface;
use crate::core::keys::{Act, Combo};
use crate::core::settings::{LinksOrder, Settings, WindowPlace};
use crate::core::sys::links::ASKS_PERMISSION;
use super::{dock, green, help, red, theme, yellow};
use super::shortcuts::Lists;
use super::stepper::{self, Choice};
use super::sys::tray;

pub use data::DataRequest;
use data::data_section;
use effects::{fx_section, Sample, sample_section, style_section};
use expert::{expert_section, Toggle};
use general::{app_menu_section, about_section, closing_section, defaults_section, explorer_section, general_section, Update};
use keyboard::{act_name, fixed_keys_section, not_that_one, page_keys_section, view_keys_section};
use look::{look_section, place_section, SIZES};
use symlinks::{symlink_section, SymlinkStatus};

/// Grupos de la página.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Group {
    #[default]
    Look,
    Effects,
    General,
    Keys,
    Advanced,
    Help,
}

pub struct SettingsState {
    group: Group,
    /// De qué se está eligiendo la tecla, y por qué no valió la que se pulsó.
    catching: Option<Act>,
    key_error: Option<String>,
    help: help::HelpState,
    /// El efecto abierto, y cómo está el recuadro de prueba.
    fx_open: Option<Fx>,
    sample: Sample,
    settings: Settings,
    /// Lo último guardado en disco (para guardar solo cuando algo cambia).
    saved: Settings,
    path: Option<PathBuf>,
    /// Interruptor esperando confirmación para encenderse.
    asking: Option<Toggle>,
    /// Llevar a la vista el aviso recién abierto.
    reveal: bool,
    /// Carpeta de datos en uso, o por qué no se puede usar.
    data_dir: Result<PathBuf, String>,
    data_request: Option<DataRequest>,
    /// La carpeta elegida ya tenía datos: falta decidir.
    data_found: Option<PathBuf>,
    data_message: Option<(egui::Color32, String)>,
    message: Option<(egui::Color32, String)>,
    symlinks: SymlinkStatus,
    /// Cambió el tipo por defecto: la app debe aplicarlo en «Crear enlace».
    kind_changed: bool,
    /// Tamaño que se está eligiendo con el deslizador (aún sin aplicar).
    scale_draft: Option<f32>,
    /// «Mover con PathShift» está en el clic derecho del Explorador.
    shell_menu: bool,
    shell_error: Option<String>,
    /// PathShift está en el menú de aplicaciones o en Inicio.
    app_menu: bool,
    app_menu_error: Option<String>,
    update: Update,
}

impl SettingsState {
    pub fn load() -> Self {
        let path = Settings::default_path();
        let settings = path.as_deref().map(Settings::load).unwrap_or_default();
        Self::with(path, settings)
    }

    fn with(path: Option<PathBuf>, settings: Settings) -> Self {
        Self {
            group: Group::default(),
            catching: None,
            key_error: None,
            help: help::HelpState::default(),
            fx_open: None,
            sample: Sample::default(),
            saved: settings.clone(),
            settings,
            path,
            asking: None,
            reveal: false,
            data_dir: data_dir::current(),
            data_request: None,
            data_found: None,
            data_message: None,
            message: None,
            symlinks: SymlinkStatus::check(false),
            kind_changed: false,
            scale_draft: None,
            shell_menu: shell_menu::is_on(),
            shell_error: None,
            app_menu: app_menu::is_on(),
            app_menu_error: None,
            update: Update::default(),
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
            None => Err(self.data_dir.clone().err().unwrap_or_default()),
        };
        if result.is_ok() {
            self.saved = self.settings.clone();
        }
        result
    }

    pub fn take_data_request(&mut self) -> Option<DataRequest> {
        self.data_request.take()
    }

    /// Hace lo que se pidió con la carpeta de datos. `true`: hay que volver a abrir el historial.
    pub fn change_data(&mut self, request: DataRequest) -> bool {
        self.data_message = None;
        self.data_found = None;
        let result = match request {
            DataRequest::MoveTo(dir) => self.persist().and_then(|()| data_dir::move_to(&dir)).map(|change| match change {
                data_dir::Change::Moved(_) => true,
                data_dir::Change::AlreadyThere(dir) => {
                    self.data_found = Some(dir);
                    false
                }
            }),
            DataRequest::Adopt(dir) => data_dir::adopt(&dir).map(|()| true),
            DataRequest::Retry => Ok(true),
        };
        match result {
            Ok(false) => false,
            Ok(true) => {
                self.data_dir = data_dir::current();
                self.path = Settings::default_path();
                if let Some(path) = &self.path {
                    self.settings = Settings::load(path);
                    self.saved = self.settings.clone();
                    self.kind_changed = true;
                    self.data_message = Some((green(), t("Listo: los datos se usan desde esa carpeta.", "Done: the data is now used from that folder.").into()));
                }
                true
            }
            Err(e) => {
                self.data_message = Some((red(), tr!("No se pudo cambiar la carpeta: {e}. Todo sigue como estaba.", "The folder could not be changed: {e}. Everything is as it was.")));
                false
            }
        }
    }

    fn ask(&mut self, toggle: Toggle) {
        self.asking = Some(toggle);
        self.reveal = true;
        self.message = None;
    }

    /// Tamaño de la interfaz guardado (Normal si nunca se cambió).
    pub fn scale(&self) -> f32 {
        self.settings.ui_scale.map_or(theme::SCALE_DEFAULT, theme::clamp_scale)
    }

    /// Guarda dónde quedó la ventana (al cerrar).
    pub fn set_window(&mut self, place: WindowPlace) {
        self.settings.window = Some(place);
        self.persist_or_warn();
    }

    pub fn shortcuts(&self) -> Lists {
        Lists { from: self.settings.shortcuts_from.clone(), to: self.settings.shortcuts_to.clone(), temp: Vec::new() }
    }

    /// Lo que se cambia en la tarjeta de atajos y discos. `save`: guardar ya (mientras se
    /// arrastra, solo se recuerda).
    pub fn set_dock(&mut self, interface: Interface, lists: Lists, save: bool) {
        self.settings.interface = interface;
        (self.settings.shortcuts_from, self.settings.shortcuts_to) = (lists.from, lists.to);
        if save {
            self.persist_or_warn();
        }
    }

    /// Va antes que nadie, para que no la escriba un campo: cambia la tecla que se esté
    /// eligiendo y, si no, dice qué hace la que se pulsó.
    pub fn key_pressed(&mut self, ctx: &egui::Context) -> Option<Act> {
        let (mut done, mut typed) = (None, None);
        let editing = ctx.input_mut(|i| {
            // Copiar, cortar y pegar no llegan como teclas.
            let editing = i.events.iter().any(|e| matches!(e, egui::Event::Copy | egui::Event::Cut | egui::Event::Paste(_)));
            i.events.retain(|e| {
                let egui::Event::Key { key, pressed: true, repeat, modifiers: m, .. } = e else { return true };
                let combo = Combo::pressed(m.ctrl, m.alt, m.shift, key.name());
                if self.catching.is_some() {
                    if !repeat {
                        typed = Some(combo);
                    }
                    return false;
                }
                let Some(act) = self.settings.keys.act(&combo) else { return true };
                // Dejarla pulsada solo sirve para el tamaño.
                if !repeat || matches!(act, Act::Bigger | Act::Smaller) {
                    done = Some(act);
                }
                false
            });
            editing
        });
        let Some(act) = self.catching else { return done };
        match typed {
            Some(k) if k.key == "Escape" => self.stop_catching(),
            Some(k) if k.is_free() => match self.settings.keys.set(act, k.clone()) {
                Ok(()) => {
                    self.stop_catching();
                    self.persist_or_warn();
                }
                Err(other) => {
                    let (keys, name) = (k.text(dock::shift()), act_name(other));
                    self.key_error = Some(tr!("{keys} ya es de «{name}». Elige otra, o cambia antes esa.", "{keys} already belongs to «{name}». Choose another one, or change that one first."));
                }
            },
            Some(_) => self.key_error = Some(not_that_one()),
            None if editing => self.key_error = Some(not_that_one()),
            None => {}
        }
        done
    }

    /// Cómo se escribe la tecla de `act`.
    pub fn key_text(&self, act: Act) -> String {
        self.settings.keys.get(act).text(dock::shift())
    }

    /// Se está esperando a que se pulse una combinación.
    pub fn is_catching(&self) -> bool {
        self.catching.is_some()
    }

    /// Deja de esperar una combinación, p. ej. al salir de la página.
    pub fn stop_catching(&mut self) {
        (self.catching, self.key_error) = (None, None);
    }

    /// Enseña la Ayuda (F1).
    pub fn open_help(&mut self) {
        self.group = Group::Help;
    }

    pub fn set_links_order(&mut self, order: LinksOrder) {
        self.settings.links_order = order;
        self.persist_or_warn();
    }

    /// Guarda el tamaño de la interfaz (al cambiarlo con botones, deslizador o teclas).
    pub fn set_scale(&mut self, z: f32) {
        self.settings.ui_scale = Some(z);
        if !SIZES.contains(&(theme::percent(z) as i32)) {
            self.settings.custom_scale = Some(z);
        }
        self.persist_or_warn();
    }

    fn persist_or_warn(&mut self) {
        if let Err(e) = self.persist() {
            self.message = Some((red(), tr!("\u{E4F8} No se pudo guardar el ajuste ({e}).", "\u{E4F8} The setting could not be saved ({e}).")));
        }
    }

    /// Al cambiar de idioma: quita el mensaje escrito en el anterior.
    pub fn forget_texts(&mut self) {
        self.message = None;
        self.data_message = None;
        self.shell_error = None;
        self.app_menu_error = None;
        if !matches!(self.update, Update::Asking(_)) {
            self.update = Update::NotAsked;
        }
    }

    /// Modo experto: sin ventanas de confirmación.
    pub fn expert(&self) -> bool {
        self.settings.expert
    }

    fn set(&mut self, toggle: Toggle, on: bool) {
        toggle.set(&mut self.settings, on);
        self.message = Some(match self.persist() {
            Err(e) => (
                red(),
                tr!("\u{E4F8} No se pudo guardar el ajuste ({e}). Vale solo hasta cerrar PathShift.", "\u{E4F8} The setting could not be saved ({e}). It only lasts until PathShift is closed."),
            ),
            Ok(()) => match (toggle, on) {
                (Toggle::Expert, true) => {
                    (yellow(), t("\u{E2DE} Niñera despedida: ya no se piden confirmaciones.", "\u{E2DE} Nanny fired: confirmations are no longer asked.").into())
                }
                (Toggle::Expert, false) => (
                    green(),
                    t("\u{E184} La niñera volvió: se piden confirmaciones y se apagaron las opciones peligrosas.", "\u{E184} The nanny is back: confirmations are asked and dangerous options were turned off.")
                        .into(),
                ),
                (_, true) => (yellow(), t("\u{E2DE} Opción activada.", "\u{E2DE} Option turned on.").into()),
                (_, false) => (green(), t("\u{E184} Opción desactivada.", "\u{E184} Option turned off.").into()),
            },
        });
    }
}

pub fn show(ui: &mut egui::Ui, st: &mut SettingsState) {
    theme::header(
        ui,
        t("Configuración", "Settings"),
        if st.group == Group::Help { t("Preguntas y errores explicados. Funciona sin internet.", "Questions and errors explained. Works offline.") } else { t("Se guarda sola al cambiar cualquier cosa.", "Saved automatically whenever you change something.") },
        |ui| {
            let groups = [
                Choice::new(Group::Look, t("Interfaz", "Interface")),
                Choice::new(Group::Effects, t("Efectos", "Effects")),
                Choice::new(Group::General, t("General", "General")),
                Choice::new(Group::Keys, t("Teclado", "Keyboard")),
                Choice::new(Group::Advanced, t("Avanzado", "Advanced")),
                Choice::new(Group::Help, t("Ayuda", "Help")),
            ];
            if let Some(group) = stepper::show(ui, t("Sección", "Section"), stepper::WIDTH, st.group, &groups) {
                st.group = group;
                st.asking = None;
                st.message = None;
            }
        },
    );
    if st.group != Group::Keys || !ui.input(|i| i.focused) {
        st.stop_catching();
    }
    // En «Avanzado» sale junto a lo que se acaba de tocar.
    help::notice(ui, "message", st.message.as_ref().filter(|_| st.group != Group::Advanced).map(said), (0.0, 8.0));
    let sections = sections(st.group);
    theme::page_turn(ui, "settings", st.group as usize, st.group as u8, |ui| {
        for (n, section) in sections.iter().enumerate() {
            if n > 0 {
                ui.add_space(theme::GAP);
            }
            section(ui, st);
        }
    });
}

type Section = fn(&mut egui::Ui, &mut SettingsState);

/// Lo que hay en cada grupo, sin lo que este sistema no tiene.
fn sections(group: Group) -> Vec<Section> {
    let all: &[(bool, Section)] = match group {
        Group::Look => &[(true, look_section), (true, place_section)],
        Group::Effects => &[(true, style_section), (true, sample_section), (true, fx_section)],
        Group::General => &[
            (true, general_section),
            (tray::OFFERED, closing_section),
            (true, defaults_section),
            (true, app_menu_section),
            (shell_menu::OFFERED, explorer_section),
            (true, about_section),
        ],
        Group::Keys => &[(true, page_keys_section), (true, view_keys_section), (true, fixed_keys_section)],
        Group::Help => &[(true, |ui, st| help::show(ui, &mut st.help))],
        Group::Advanced => &[(ASKS_PERMISSION, symlink_section), (true, data_section), (true, expert_section)],
    };
    all.iter().filter(|(here, _)| *here).map(|(_, section)| *section).collect()
}

/// Un mensaje, con su «¿Por qué?» si es un error.
fn said((color, text): &(egui::Color32, String)) -> (egui::Color32, &str, bool) {
    (*color, text, *color == red())
}

fn split_line(ui: &mut egui::Ui) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 8.0), egui::Sense::hover());
    ui.painter().hline(rect.x_range(), rect.center().y, egui::Stroke::new(1.0_f32, theme::colors().border));
}

/// Nombre a la izquierda y selector pegado a la derecha.
fn choice_row<T: PartialEq + Copy>(ui: &mut egui::Ui, label: &str, value: T, options: &[Choice<T>]) -> Option<T> {
    ui.horizontal(|ui| {
        ui.label(label);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| stepper::show(ui, label, stepper::WIDTH, value, options)).inner
    })
    .inner
}
