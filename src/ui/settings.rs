//! Pestaña «Configuración».

use std::sync::mpsc;
use std::path::PathBuf;

use eframe::egui;
use egui_phosphor::regular as icon;

use super::create_link::{label_cell, path_row, pick_folder, symlink_hint};
use super::dock;
use super::shortcuts::Lists;
use super::stepper::{self, Choice};
use super::{help, motion, theme, green, red, yellow};
use crate::core::effects::{self, Fx, Preset};
use crate::core::settings::{ColorMode, LinksOrder, Settings, WindowPlace};
use crate::core::keys::{Act, Combo, Keys};
use crate::core::interface::{Interface, MenuPlace, PanelView};
use crate::core::{data_dir, shell_menu, update};
use crate::core::i18n::{t, Lang};
use crate::core::{detector, LinkKind};
use crate::tr;

/// Lo que se puede encender sin niñera. Encender avisa antes; apagar es inmediato.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Toggle {
    Expert,
    OneClick,
    ProgramDirs,
    NoBackups,
    Permanent,
}

impl Toggle {
    /// Las opciones peligrosas, en el orden en que salen.
    const DANGEROUS: [Toggle; 4] = [Toggle::OneClick, Toggle::ProgramDirs, Toggle::NoBackups, Toggle::Permanent];

    fn get(self, s: &Settings) -> bool {
        match self {
            Toggle::Expert => s.expert,
            Toggle::OneClick => s.one_click,
            Toggle::ProgramDirs => s.allow_program_dirs,
            Toggle::NoBackups => s.no_backups,
            Toggle::Permanent => s.permanent_delete,
        }
    }

    fn set(self, s: &mut Settings, on: bool) {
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
                t("Dentro de Program Files y ProgramData. Windows, nunca", "Inside Program Files and ProgramData. Windows, never"),
            ),
            Toggle::NoBackups => (
                "\u{E094}",
                t("No guardar respaldos", "Do not keep backups"),
                t("El original se quita en cuanto el enlace funciona", "The original is removed as soon as the link works"),
            ),
            Toggle::Permanent => (
                "\u{E4A6}",
                t("Borrar para siempre", "Delete forever"),
                t("Sin pasar por la Papelera. El espacio se libera al momento", "Without the Recycle Bin. The space is freed at once"),
            ),
        }
    }

    /// Título y texto del aviso que sale antes de encenderla.
    fn warning(self) -> (&'static str, &'static str) {
        match self {
            Toggle::Expert => (
                t("¿Despedir a la niñera?", "Fire the nanny?"),
                t(
                    "Tendrás que acordarte tú de cerrar la aplicación antes de mover.",
                    "You will have to remember to close the application before moving.",
                ),
            ),
            Toggle::OneClick => (
                t("¿Mover en un clic?", "Move in one click?"),
                t(
                    "«Mover carpeta» comprueba todo y mueve de una vez. Si algo está mal, no se toca nada. \
                     Lo que pierdes es ver el plan antes.",
                    "«Move folder» checks everything and moves in one go. If something is wrong, nothing is touched. \
                     What you lose is seeing the plan first.",
                ),
            ),
            Toggle::ProgramDirs => (
                t("¿Permitir carpetas protegidas?", "Allow protected folders?"),
                t(
                    "Sirve para juegos y programas grandes, pero algunos instaladores, actualizaciones, antivirus o \
                     sistemas antitrampas pueden fallar con un enlace, o pedir reinstalar. Windows y sus componentes \
                     siguen bloqueados siempre.",
                    "Useful for games and big programs, but some installers, updates, antivirus or anti-cheat systems \
                     may fail with a link, or ask to reinstall. Windows and its components are always blocked.",
                ),
            ),
            Toggle::NoBackups => (
                t("¿No guardar respaldos?", "Stop keeping backups?"),
                t(
                    "Al terminar de mover, el original irá a la Papelera sin preguntar. Antes se verifica la copia y se \
                     prueba el enlace, pero la única copia fuera de la Papelera será la del destino.",
                    "When a move finishes, the original will go to the Recycle Bin without asking. The copy is verified \
                     and the link is tested first, but the only copy outside the Recycle Bin will be the one at the destination.",
                ),
            ),
            Toggle::Permanent => (
                t("¿Borrar para siempre?", "Delete forever?"),
                t(
                    "Los respaldos y sobrantes se borrarán sin pasar por la Papelera. Si después la aplicación no \
                     funciona con los datos movidos, no habrá otra copia. Solo se borran copias hechas por PathShift, \
                     y solo si el enlace funciona.",
                    "Backups and leftovers will be deleted without going through the Recycle Bin. If the application \
                     later does not work with the moved data, there will be no other copy. Only copies made by PathShift \
                     are deleted, and only if the link works.",
                ),
            ),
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
    update: Update,
}

/// El recuadro de prueba de los efectos.
#[derive(Default)]
struct Sample {
    page: usize,
    big: bool,
    window: bool,
}

/// Lo que se pide sobre la carpeta de datos.
pub enum DataRequest {
    /// Llevar los datos a esa carpeta.
    MoveTo(PathBuf),
    /// Usar los que ya hay en esa carpeta.
    Adopt(PathBuf),
    /// Volver a mirar si está disponible.
    Retry,
}

/// Búsqueda de una versión nueva (solo al pulsar el botón).
#[derive(Default)]
enum Update {
    #[default]
    NotAsked,
    Asking(mpsc::Receiver<Result<Option<String>, String>>),
    Answer(Result<Option<String>, String>),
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
    let sections: &[fn(&mut egui::Ui, &mut SettingsState)] = match st.group {
        Group::Look => &[look_section, place_section],
        Group::Effects => &[style_section, sample_section, fx_section],
        Group::General => &[general_section, closing_section, defaults_section, explorer_section, about_section],
        Group::Keys => &[page_keys_section, view_keys_section, fixed_keys_section],
        Group::Help => &[|ui, st| help::show(ui, &mut st.help)],
        Group::Advanced => &[symlink_section, data_section, expert_section],
    };
    theme::page_turn(ui, "settings", st.group as usize, st.group as u8, |ui| {
        for (n, section) in sections.iter().enumerate() {
            if n > 0 {
                ui.add_space(theme::GAP);
            }
            section(ui, st);
        }
    });
}

/// «Mover con PathShift» en el clic derecho de las carpetas.
fn explorer_section(ui: &mut egui::Ui, st: &mut SettingsState) {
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

/// Un mensaje, con su «¿Por qué?» si es un error.
fn said((color, text): &(egui::Color32, String)) -> (egui::Color32, &str, bool) {
    (*color, text, *color == red())
}

/// Versión y búsqueda de una nueva. No descarga ni instala: abre la página.
fn about_section(ui: &mut egui::Ui, st: &mut SettingsState) {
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

/// Colores y tamaño.
fn look_section(ui: &mut egui::Ui, st: &mut SettingsState) {
    theme::card(ui, None, |ui| {
        colors_rows(ui, st);
        split_line(ui);
        scale_rows(ui, st);
    });
}

/// Estilos ya hechos. Si Windows no quiere animaciones, manda Windows.
fn style_section(ui: &mut egui::Ui, st: &mut SettingsState) {
    let moves = motion::windows_moves(ui.ctx());
    // Windows puede cambiarlo con esta página delante.
    ui.ctx().request_repaint_after(std::time::Duration::from_secs(1));
    theme::card(ui, Some(t("Estilo", "Style")), |ui| {
        let now = st.settings.effects.preset();
        if moves {
            // En la misma línea: que ajustar a mano no empuje la página bajo el ratón.
            let on = t("Windows tiene las animaciones encendidas.", "Windows has animations turned on.");
            let own = t("Personalizado: lo ajustaste a tu gusto.", "Custom: you adjusted it to your liking.");
            theme::help(ui, &if now.is_none() { format!("{on} {own}") } else { on.to_owned() });
        } else {
            theme::status(ui, yellow(), t(
                "Windows tiene las animaciones apagadas, así que aquí también. Tus ajustes se guardan para cuando las enciendas.",
                "Windows has animations turned off, so they are off here too. Your settings are kept for when you turn them on.",
            ));
        }
        ui.add_space(4.0);
        ui.add_enabled_ui(moves, |ui| {
            let mut new = now;
            theme::choices(ui, &mut new, &[
                (Some(Preset::Off), icon::PROHIBIT, t("Apagado", "Off"), t("Todo cambia al instante", "Everything changes at once")),
                (Some(Preset::Calm), icon::LEAF, t("Tranquilo", "Calm"), t("Corto y sin adornos", "Short and plain")),
                (Some(Preset::Balanced), icon::SCALES, t("Equilibrado", "Balanced"), t("Como viene de fábrica", "The factory setting")),
                (Some(Preset::Lively), icon::SPARKLE, t("Vivo", "Lively"), t("Más luz y más rebote", "More light and more bounce")),
            ], |_| moves);
            if let Some(preset) = new.filter(|_| new != now) {
                st.settings.effects = preset.effects();
                st.persist_or_warn();
            }
        });
    });
}

/// Un trocito de la app para ver cómo queda.
fn sample_section(ui: &mut egui::Ui, st: &mut SettingsState) {
    const HEIGHT: f32 = 168.0;
    let c = theme::colors();
    let moves = motion::windows_moves(ui.ctx());
    theme::card(ui, Some(t("Pruébalo aquí", "Try it here")), |ui| {
        let mut from_button = egui::Pos2::ZERO;
        ui.add_enabled_ui(moves, |ui| {
            ui.horizontal(|ui| {
                if ui.add(theme::button(t("Otra página", "Another page"))).clicked() {
                    st.sample.page = 1 - st.sample.page;
                }
                let size = if st.sample.big { t("Achicar", "Shrink") } else { t("Agrandar", "Enlarge") };
                if ui.add(theme::button(size)).clicked() {
                    st.sample.big = !st.sample.big;
                }
                let window = if st.sample.window { t("Cerrar ventana", "Close window") } else { t("Abrir ventana", "Open window") };
                let button = ui.add(theme::button(window));
                if button.clicked() {
                    st.sample.window = !st.sample.window;
                }
                from_button = button.rect.center();
            });
        });
        let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), HEIGHT), egui::Sense::hover());
        let id = ui.id().with("sample");
        ui.painter().rect(rect, theme::RADIUS, c.bg, egui::Stroke::new(1.0_f32, c.border));
        ui.painter().add(motion::light(ui, id, rect, theme::RADIUS));
        let mut inner = ui.new_child(egui::UiBuilder::new().id_salt("sample").max_rect(rect));
        let ui = &mut inner;
        ui.set_clip_rect(rect.shrink(1.0).intersect(ui.clip_rect()));

        let from = motion::mark(ui);
        motion::turn(ui, "sample", st.sample.page, egui::Vec2::RIGHT, |ui| sample_page(ui, rect, st.sample.page));
        let ctx = ui.ctx().clone();
        let size = motion::follow(&ctx, id.with("size"), if st.sample.big { 1.2 } else { 1.0 }, motion::time(&ctx, Fx::Zoom, 0.2), 0.0);
        motion::bend(ui, from, motion::scale(rect.center(), size, egui::Vec2::ZERO), Some(ui.clip_rect()));

        let play = motion::of(&ctx, Fx::Window);
        let bounce = if st.sample.window { motion::of(&ctx, Fx::Bounce).map_or(0.0, |p| 0.9 * p.strength) } else { 0.0 };
        let open = motion::follow(&ctx, id.with("window"), if st.sample.window { 1.0 } else { 0.0 }, motion::time(&ctx, Fx::Window, 0.24), bounce);
        if open > 0.0 {
            let from = motion::mark(ui);
            ui.scope(|ui| {
                ui.multiply_opacity(open.min(1.0));
                sample_window(ui, egui::Rect::from_center_size(rect.center(), egui::vec2(280.0, 104.0)));
            });
            motion::bend(ui, from, motion::window_pose(rect.center(), open, play.map_or(0.0, |p| p.strength), motion::toward(rect.center(), from_button)), Some(ui.clip_rect()));
        }
    });
}

/// Una página de mentira: título y tres filas.
fn sample_page(ui: &egui::Ui, rect: egui::Rect, page: usize) {
    let c = theme::colors();
    let p = ui.painter();
    let left = rect.left() + theme::PAD;
    let (title, glyph) = if page == 0 { (t("Mover carpeta", "Move folder"), icon::FOLDER) } else { (t("Mis enlaces", "My links"), icon::LINK) };
    p.text(egui::pos2(left, rect.top() + 24.0), egui::Align2::LEFT_CENTER, title, theme::strong_font(theme::SIZE_BODY), c.text);
    for n in 0..3 {
        let row = egui::Rect::from_min_size(egui::pos2(left, rect.top() + 44.0 + n as f32 * 38.0), egui::vec2(rect.width() - 2.0 * theme::PAD, 32.0));
        p.rect(row, theme::RADIUS, c.surface, egui::Stroke::new(1.0_f32, c.border));
        p.text(row.left_center() + egui::vec2(18.0, 0.0), egui::Align2::CENTER_CENTER, glyph, egui::FontId::proportional(theme::ICON), c.teal);
        let part = [0.42, 0.3, 0.36][(n + page) % 3];
        p.rect_filled(egui::Rect::from_center_size(row.left_center() + egui::vec2(36.0 + row.width() * part / 2.0, 0.0), egui::vec2(row.width() * part, 6.0)), 3.0, c.border);
    }
}

fn sample_window(ui: &egui::Ui, rect: egui::Rect) {
    let c = theme::colors();
    let p = ui.painter();
    p.rect(rect, theme::CARD_RADIUS, c.control, egui::Stroke::new(1.0_f32, theme::mix(c.border, c.text_weak, 0.4)));
    p.text(rect.center_top() + egui::vec2(0.0, 26.0), egui::Align2::CENTER_CENTER, t("Una ventana", "A window"), theme::strong_font(theme::SIZE_BODY), c.text);
    p.text(rect.center_top() + egui::vec2(0.0, 52.0), egui::Align2::CENTER_CENTER, t("Se abre y se cierra así.", "It opens and closes like this."), egui::FontId::proportional(theme::SIZE_SMALL), c.text_weak);
    p.rect_filled(egui::Rect::from_center_size(rect.center_bottom() - egui::vec2(0.0, 20.0), egui::vec2(72.0, 14.0)), 7.0, c.accent);
}

fn fx_text(fx: Fx) -> (&'static str, &'static str, &'static str) {
    match fx {
        Fx::Base => (icon::ARROWS_OUT_LINE_VERTICAL, t("Deslizar y desplegar", "Slide and unfold"), t("Lo elegido, las filas que se abren y los pasos", "The selection, rows that open, and the steps")),
        Fx::Scroll => (icon::MOUSE_SCROLL, t("Desplazamiento suave", "Smooth scrolling"), t("La rueda del mouse desliza la página sin saltos", "The mouse wheel glides the page without jumps")),
        Fx::Light => (icon::SUN, t("Luz bajo el mouse", "Light under the mouse"), t("Un brillo tenue en los recuadros grandes", "A faint glow in the big boxes")),
        Fx::Wave => (icon::WAVES, t("Onda al pulsar", "Ripple when pressing"), t("Sale de donde pulsas", "It starts where you press")),
        Fx::Bounce => (icon::BASKETBALL, t("Rebote", "Bounce"), t("Lo que pulsas se hunde un poco y vuelve", "What you press sinks a little and comes back")),
        Fx::Window => (icon::APP_WINDOW, t("Ventanas y listas", "Windows and lists"), t("Las preguntas salen de lo que pulsas y las listas, de lo elegido", "Questions come out of what you press, and lists out of the selection")),
        Fx::Page => (icon::CARDS, t("Zoom entre páginas", "Page zoom"), t("La página se acerca desde el lado de su pestaña", "The page zooms in from the side of its tab")),
        Fx::Zoom => (icon::MAGNIFYING_GLASS_PLUS, t("Zoom de la interfaz", "Interface zoom"), t("Al agrandar o achicar todo", "When you make everything bigger or smaller")),
    }
}

/// Todos, cada uno con su interruptor. Al pulsar la fila salen sus deslizadores.
fn fx_section(ui: &mut egui::Ui, st: &mut SettingsState) {
    let moves = motion::windows_moves(ui.ctx());
    theme::card(ui, Some(t("Uno por uno", "One by one")), |ui| {
        ui.add_enabled_ui(moves, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for (n, fx) in Fx::ALL.into_iter().enumerate() {
                if n > 0 {
                    theme::divider(ui);
                }
                fx_row(ui, st, fx);
            }
        });
    });
}

fn fx_row(ui: &mut egui::Ui, st: &mut SettingsState, fx: Fx) {
    let c = theme::colors();
    let (glyph, name, detail) = fx_text(fx);
    let open = st.fx_open == Some(fx);
    let mut new = st.settings.effects.get(fx);
    let color = if new.on { c.teal } else { c.text_weak };
    let mut save = false;
    let pressed = theme::fold_row(ui, name, Some(open), name, (color, glyph), |ui| {
        if theme::switch(ui, new.on, c.teal, name).clicked() {
            new.on = !new.on;
            save = true;
        }
    }, |ui| {
        theme::slide(ui, name);
        theme::slide(ui, egui::RichText::new(detail).size(theme::SIZE_SMALL).color(c.text_weak));
    });
    if pressed {
        st.fx_open = (!open).then_some(fx);
    }
    theme::unfold(ui, name, open, |ui| {
        ui.add_space(12.0);
        ui.add_enabled_ui(new.on, |ui| {
            // Aquí «intensidad» no diría qué cambia.
            let strength = if fx == Fx::Scroll { t("Avance", "Distance") } else { t("Intensidad", "Strength") };
            save |= fx_slider(ui, strength, &mut new.strength, effects::STRENGTH);
            save |= fx_slider(ui, t("Velocidad", "Speed"), &mut new.speed, effects::SPEED);
        });
    });
    // Se ve al momento; se guarda al soltar.
    *st.settings.effects.get_mut(fx) = new;
    if save {
        st.persist_or_warn();
    }
}

/// Nombre, deslizador y número. Devuelve si toca guardar.
fn fx_slider(ui: &mut egui::Ui, name: &str, value: &mut u16, (min, max): (u16, u16)) -> bool {
    ui.horizontal(|ui| {
        ui.add_space(10.0);
        label_cell(ui, name);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add_space(10.0);
            ui.allocate_ui_with_layout(egui::vec2(52.0, theme::CONTROL_H), egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(egui::RichText::new(format!("{value} %")).color(theme::colors().text_weak));
            });
            ui.spacing_mut().interact_size.y = 20.0;
            ui.spacing_mut().slider_width = ui.available_width().max(80.0);
            let resp = ui.add(egui::Slider::new(value, min..=max).step_by(5.0).show_value(false).trailing_fill(true));
            resp.drag_stopped() || (resp.changed() && !resp.dragged())
        })
        .inner
    })
    .inner
}

fn general_section(ui: &mut egui::Ui, st: &mut SettingsState) {
    theme::card(ui, None, |ui| language_rows(ui, st));
}

/// Qué pasa al cerrar la ventana.
fn closing_section(ui: &mut egui::Ui, st: &mut SettingsState) {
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

/// Dónde va el menú y cómo se ven los atajos y los discos.
fn place_section(ui: &mut egui::Ui, st: &mut SettingsState) {
    let mut new = st.settings.interface.clone();
    theme::card(ui, Some(t("Menú y paneles", "Menu and panels")), |ui| {
        set_row(ui, t("Lugar del menú", "Menu position"), &mut new.menu, &[
            (MenuPlace::Left, t("Izquierda", "Left")),
            (MenuPlace::Top, t("Arriba", "Top")),
            (MenuPlace::Right, t("Derecha", "Right")),
            (MenuPlace::Bottom, t("Abajo", "Bottom")),
        ]);
        set_row(ui, t("Nombres del menú", "Menu names"), &mut new.names, &[
            (false, t("Al pasar el mouse", "On mouse over")),
            (true, t("Siempre a la vista", "Always visible")),
        ]);
        split_line(ui);
        set_row(ui, t("Ver atajos y discos", "Shortcuts and drives"), &mut new.panel, &[
            (PanelView::Hover, t("Al pasar el mouse", "On mouse over")),
            (PanelView::Always, t("Siempre a la vista", "Always visible")),
            (PanelView::Hidden, t("Oculto", "Hidden")),
        ]);
        set_row(ui, t("Lado de la tarjeta", "Card side"), &mut new.panel_right, &[(false, t("Izquierda", "Left")), (true, t("Derecha", "Right"))]);
        let looks = [(false, t("Lista", "List")), (true, t("Cuadrícula", "Grid"))];
        set_row(ui, t("Atajos", "Shortcuts"), &mut new.shortcuts_grid, &looks);
        set_row(ui, t("Discos", "Drives"), &mut new.drives_grid, &looks);
        let note = t(
            "En una ventana estrecha, lo que está siempre a la vista se encoge para no quitarle sitio a la página.",
            "In a narrow window, whatever is always visible shrinks so the page keeps its room.",
        );
        hint(ui, "shrinks", new.names || new.panel == PanelView::Always, note);
        let keys = st.key_text(Act::Panel);
        theme::help(ui, &tr!(
            "{keys} enseña o guarda los atajos y discos. La tarjeta se mueve arrastrando su título; el borde cambia \
             su ancho, y las líneas entre sus partes, el alto de cada una.",
            "{keys} shows or hides the shortcuts and drives. Drag the card by its title to move it; its edge changes \
             its width, and the lines between its parts, the height of each one.",
        ));
        let factory = Interface::default();
        if ui.add_enabled(new != factory, theme::button(t("Restaurar interfaz", "Restore interface"))).clicked() {
            new = factory;
        }
    });
    if new != st.settings.interface {
        st.settings.interface = new;
        st.persist_or_warn();
    }
}

fn set_row<T: PartialEq + Copy>(ui: &mut egui::Ui, label: &str, value: &mut T, options: &[(T, &str)]) {
    let options: Vec<_> = options.iter().map(|(v, name)| Choice::new(*v, *name)).collect();
    if let Some(v) = choice_row(ui, label, *value, &options) {
        *value = v;
    }
}

fn not_that_one() -> String {
    t(
        "Esa no se puede: usa Ctrl o Alt con una letra o un número, o una tecla F. Ctrl + C, Ctrl + V y las demás de escribir se quedan como están.",
        "That one will not work: use Ctrl or Alt with a letter or a number, or an F key. Ctrl + C, Ctrl + V and the other typing keys stay as they are.",
    )
    .to_owned()
}

fn act_name(act: Act) -> &'static str {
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
fn page_keys_section(ui: &mut egui::Ui, st: &mut SettingsState) {
    theme::card(ui, Some(t("Ir a una página", "Go to a page")), |ui| {
        for act in Act::PAGES {
            key_row(ui, st, act);
        }
    });
}

fn view_keys_section(ui: &mut egui::Ui, st: &mut SettingsState) {
    theme::card(ui, Some(t("Vista y ayuda", "View and help")), |ui| {
        for act in Act::VIEW {
            key_row(ui, st, act);
        }
    });
}

/// Las que no se cambian, y volver a las de fábrica.
fn fixed_keys_section(ui: &mut egui::Ui, st: &mut SettingsState) {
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

/// Colores de la app. Se aplican al momento y se guardan.
fn colors_rows(ui: &mut egui::Ui, st: &mut SettingsState) {
    let options = [
        (ColorMode::Windows, t("Según Windows", "Same as Windows")),
        (ColorMode::Abyss, t("Abismo", "Abyss")),
        (ColorMode::Deep, t("Profundo", "Deep blue")),
        (ColorMode::Retro, t("Retro (el original)", "Retro (the original)")),
        (ColorMode::Dark, t("Oscuro", "Dark")),
        (ColorMode::Light, t("Claro", "Light")),
    ]
    .map(|(mode, name)| Choice { value: mode, name: name.to_owned(), sample: Some(theme::sample(mode)) });
    if let Some(new) = choice_row(ui, t("Colores", "Colors"), st.settings.colors, &options) {
        st.settings.colors = new;
        st.persist_or_warn();
    }
    let note = t("Cambia solo cuando cambias Windows entre claro y oscuro.", "Changes by itself when you switch Windows between light and dark.");
    hint(ui, "windows_colors", st.settings.colors == ColorMode::Windows, note);
}

/// Una explicación que solo hace falta con cierta opción puesta.
fn hint(ui: &mut egui::Ui, id: &str, needed: bool, text: &str) {
    motion::swap(ui, id, needed, |ui| {
        if needed {
            theme::help(ui, text);
        }
    });
}

/// Tamaños que se ofrecen, en %.
const SIZES: [i32; 7] = [50, 75, 100, 125, 150, 175, 200];

/// Tamaños a elegir: los de siempre que quepan en la pantalla y el personalizado.
fn size_options(current: i32, custom: Option<i32>, max: i32) -> Vec<Choice<i32>> {
    let mut out: Vec<_> = SIZES
        .into_iter()
        .filter(|p| *p <= max || *p == current)
        .map(|p| {
            Choice::new(p, match p {
                75 => tr!("Chico · {p} %", "Small · {p} %"),
                100 => tr!("Normal · {p} %", "Normal · {p} %"),
                150 => tr!("Grande · {p} %", "Large · {p} %"),
                _ => format!("{p} %"),
            })
        })
        .collect();
    // El que se está usando manda sobre el guardado.
    let own = Some(current).filter(|p| !SIZES.contains(p)).or(custom.filter(|p| !SIZES.contains(p) && *p <= max));
    out.extend(own.map(|p| Choice::new(p, tr!("Personalizado · {p} %", "Custom · {p} %"))));
    out
}

/// Tamaño de la interfaz: los que se ofrecen y un ajuste fino, que se recuerda aparte.
fn scale_rows(ui: &mut egui::Ui, st: &mut SettingsState) {
    let ctx = ui.ctx().clone();
    let current = ctx.zoom_factor();
    let max = theme::max_scale(&ctx);
    let shown = |z: f32| theme::percent(z) as i32;
    let options = size_options(shown(current), st.settings.custom_scale.map(shown), shown(max));
    if let Some(new) = choice_row(ui, t("Tamaño", "Size"), shown(current), &options) {
        st.scale_draft = None;
        ctx.set_zoom_factor(theme::from_percent(new as f32));
    }
    // Abajo el ajuste fino, a todo lo ancho.
    ui.horizontal(|ui| {
        label_cell(ui, t("Ajuste fino", "Fine tuning"));
        let mut pct = theme::percent(st.scale_draft.unwrap_or(current));
        let range = theme::percent(theme::SCALE_MIN)..=theme::percent(max);
        // Al revés: el número pegado al borde derecho y el deslizador llena el resto.
        let resp = ui
            .with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let number = egui::DragValue::new(&mut pct).range(range.clone()).speed(1.0).fixed_decimals(0).suffix(" %");
                let number = ui.add_sized([80.0, theme::CONTROL_H], number);
                // El punto sale del alto de la fila: así queda de 16.
                ui.spacing_mut().interact_size.y = 20.0;
                ui.spacing_mut().slider_width = ui.available_width().max(80.0);
                let slider = egui::Slider::new(&mut pct, range).step_by(5.0).show_value(false).trailing_fill(true);
                number.union(ui.add(slider))
            })
            .inner;
        // Mientras se arrastra solo cambia el número; al soltar se aplica
        // (si cambiara al instante, el deslizador se movería bajo el ratón).
        if resp.dragged() {
            st.scale_draft = Some(theme::from_percent(pct));
        } else if resp.drag_stopped() || resp.changed() {
            st.scale_draft = None;
            ctx.set_zoom_factor(theme::from_percent(pct));
        }
    });
    let [more, less, normal] = [Act::Bigger, Act::Smaller, Act::Normal].map(|a| st.key_text(a));
    theme::help(ui, &tr!(
        "También con {more} y {less} ({normal} vuelve a Normal). Tu tamaño personalizado se recuerda.",
        "Also with {more} and {less} ({normal} goes back to Normal). Your custom size is remembered.",
    ));
}

/// Idioma de la interfaz. Se guarda; lo aplica la app en el siguiente fotograma, o este saldría en dos idiomas.
fn language_rows(ui: &mut egui::Ui, st: &mut SettingsState) {
    let options = Lang::ALL.map(|l| Choice::new(l, l.name()));
    // En los dos idiomas: quien no entienda el actual debe poder encontrarlo.
    if let Some(chosen) = choice_row(ui, "Idioma / Language", st.settings.lang(), &options) {
        st.settings.language = Some(chosen);
        st.persist_or_warn();
    }
    hint(ui, "windows_language", st.settings.language.is_none(), t("Elegido según el idioma de Windows.", "Chosen from the Windows language."));
}

fn defaults_section(ui: &mut egui::Ui, st: &mut SettingsState) {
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
            r"D:\AppData",
        ) {
            if let Some(p) = pick_folder(t("Carpeta de destino por defecto", "Default destination folder"), &st.settings.default_dest) {
                st.settings.default_dest = p.display().to_string();
            }
        }
        // Hardlink no sirve para carpetas: solo sale si ya estaba puesto a mano en el archivo.
        let current = st.settings.default_kind;
        let kinds: Vec<_> =
            LinkKind::ALL.iter().filter(|k| **k != LinkKind::Hardlink || **k == current).map(|k| Choice::new(*k, k.label())).collect();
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

fn symlink_section(ui: &mut egui::Ui, st: &mut SettingsState) {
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

/// Con niñera o sin ella, y lo que solo se puede encender sin ella.
fn expert_section(ui: &mut egui::Ui, st: &mut SettingsState) {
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
                    t("No toca Windows", "Never touches Windows"),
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

/// Dónde guarda PathShift sus archivos. Solo apunta lo que se pide: el cambio lo hace
/// la app, que es quien tiene abierto el historial.
fn data_section(ui: &mut egui::Ui, st: &mut SettingsState) {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::safe_fs::test_util::TempDir;

    #[test]
    fn the_scroll_bar_arrives_with_its_section() {
        let ctx = egui::Context::default();
        theme::apply(&ctx);
        let mut st = SettingsState::with(None, Settings::default());
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 500.0));
        // Dónde está la barrita (y su fondo) y el recuadro grande de arriba.
        let mut look = |time: f64, group: Group| {
            st.group = group;
            let out = ctx.run(egui::RawInput { screen_rect: Some(screen), time: Some(time), ..Default::default() }, |ctx| {
                motion::tests::pretend(ctx, Preset::Balanced, true);
                egui::CentralPanel::default().frame(egui::Frame::none().inner_margin(30.0)).show(ctx, |ui| show(ui, &mut st));
            });
            let rects = || out.shapes.iter().rev().filter_map(|s| if let egui::Shape::Rect(r) = &s.shape { Some(r.rect) } else { None });
            let bar = rects().find(|r| r.width() < 14.0 && r.height() > 100.0).expect("hay barrita");
            let card = rects().find(|r| r.width() > 700.0 && r.width() < 990.0 && r.height() > 60.0).expect("hay recuadro");
            (bar.center().x, card.right())
        };
        look(1.0, Group::Look);
        look(1.01, Group::Look);
        look(1.02, Group::Effects);
        let moving = look(1.08, Group::Effects);
        look(3.0, Group::Effects);
        let still = look(3.01, Group::Effects);
        let (bar, card) = (moving.0 - still.0, moving.1 - still.1);
        assert!(card > 5.0 && (bar - card).abs() < 2.0, "el recuadro se aparta {card} y la barrita {bar}");
    }

    /// La sección «Efectos» en una ventana, con Windows de un modo u otro.
    fn effects_page(st: &mut SettingsState, windows: bool, clicks: &[egui::Pos2]) -> Vec<(String, egui::Pos2)> {
        let ctx = egui::Context::default();
        theme::apply(&ctx);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1100.0, 1400.0));
        let mut texts = Vec::new();
        let mut frame = |events: Vec<egui::Event>| {
            let out = ctx.run(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ctx| {
                motion::tests::pretend(ctx, Preset::Off, windows);
                egui::CentralPanel::default().show(ctx, |ui| show(ui, st));
            });
            texts = out.shapes.iter().filter_map(|s| match &s.shape {
                egui::Shape::Text(t) => Some((t.galley.text().to_owned(), t.pos + t.galley.size() / 2.0)),
                _ => None,
            }).collect();
        };
        frame(vec![]);
        frame(vec![]);
        for at in clicks {
            let button = |pressed| egui::Event::PointerButton { pos: *at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
            frame(vec![egui::Event::PointerMoved(*at)]);
            frame(vec![button(true)]);
            frame(vec![button(false)]);
            frame(vec![]);
        }
        texts
    }

    #[test]
    fn effects_can_be_chosen_only_if_windows_moves() {
        let tmp = TempDir::new();
        let path = tmp.path().join("settings.json");
        let mut st = SettingsState::with(Some(path.clone()), Settings::default());
        st.group = Group::Effects;
        let find = |texts: &[(String, egui::Pos2)], what: &str| texts.iter().find(|t| t.0 == what).unwrap_or_else(|| panic!("falta {what}")).1;
        let texts = effects_page(&mut st, false, &[]);
        assert!(texts.iter().any(|t| t.0.contains("tiene las animaciones apagadas")));
        let calm = find(&texts, "Tranquilo");
        effects_page(&mut st, false, &[calm]);
        assert_eq!(st.settings.effects.preset(), Some(Preset::Balanced), "con Windows apagado no se toca");
        let calm = find(&effects_page(&mut st, true, &[]), "Tranquilo");
        let texts = effects_page(&mut st, true, &[calm]);
        assert_eq!(Settings::load(&path).effects.preset(), Some(Preset::Calm));
        // Al pulsar la fila salen sus deslizadores; el efecto no cambia.
        let texts = effects_page(&mut st, true, &[find(&texts, "Rebote")]);
        find(&texts, "Intensidad");
        find(&texts, "Velocidad");
        assert_eq!(st.settings.effects.preset(), Some(Preset::Calm));
    }

    #[test]
    fn sizes_that_fit_and_the_custom_one() {
        let sizes = |current, custom, max| size_options(current, custom, max).iter().map(|o| o.value).collect::<Vec<_>>();
        assert_eq!(sizes(100, None, 200), SIZES);
        assert_eq!(sizes(100, Some(135), 200), [50, 75, 100, 125, 150, 175, 200, 135]);
        assert_eq!(sizes(90, Some(135), 145), [50, 75, 100, 125, 90], "manda el que se usa");
        assert_eq!(sizes(100, Some(135), 120), [50, 75, 100], "solo lo que cabe");
        assert_eq!(sizes(150, None, 145), [50, 75, 100, 125, 150], "el actual sale siempre");
    }

    #[test]
    fn the_keys_can_be_changed() {
        // Sin archivo detrás: no guarda nada.
        let mut st = SettingsState::with(None, Settings::default());
        let ctx = egui::Context::default();
        let press = |st: &mut SettingsState, key, ctrl| {
            let modifiers = egui::Modifiers { ctrl, command: ctrl, ..Default::default() };
            let events = [true, false].map(|pressed| egui::Event::Key { key, physical_key: None, pressed, repeat: false, modifiers }).to_vec();
            let mut hit = None;
            let _ = ctx.run(egui::RawInput { events, ..Default::default() }, |ctx| hit = hit.or(st.key_pressed(ctx)));
            hit
        };
        let (panel, links) = (Some(Act::Panel), Some(Act::Links));
        assert_eq!(press(&mut st, egui::Key::B, true), panel);
        assert_eq!((press(&mut st, egui::Key::B, false), press(&mut st, egui::Key::Num3, true)), (None, links));
        st.catching = panel;
        assert_eq!(press(&mut st, egui::Key::J, false), None);
        assert!(st.is_catching() && st.key_error.is_some(), "una letra suelta no vale");
        assert_eq!(press(&mut st, egui::Key::Num3, true), None);
        assert!(st.is_catching() && st.key_error.as_ref().unwrap().contains("Mis enlaces"), "dice de quién es");
        assert_eq!(press(&mut st, egui::Key::J, true), None);
        assert!(!st.is_catching() && st.key_error.is_none());
        assert_eq!((press(&mut st, egui::Key::J, true), press(&mut st, egui::Key::B, true)), (panel, None));
        st.catching = panel;
        press(&mut st, egui::Key::Escape, false);
        assert!(!st.is_catching() && press(&mut st, egui::Key::J, true) == panel, "Esc la deja como estaba");
        st.catching = panel;
        st.stop_catching();
        assert_eq!(press(&mut st, egui::Key::J, true), panel, "fuera de Configuración vuelve a ser la tecla de siempre");
    }

    #[test]
    fn the_nanny_turns_every_dangerous_option_off() {
        let mut s = Settings::default();
        Toggle::Expert.set(&mut s, true);
        for danger in Toggle::DANGEROUS {
            assert!(!danger.get(&s), "apagada de inicio");
            danger.set(&mut s, true);
        }
        assert!(s.preflight().no_backups && s.preflight().permanent && s.one_click());
        Toggle::Expert.set(&mut s, false);
        assert!(!Toggle::DANGEROUS.iter().any(|d| d.get(&s)));
    }
}
