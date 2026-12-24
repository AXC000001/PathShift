//! Pestaña «Configuración».

use std::sync::mpsc;
use std::path::PathBuf;

use eframe::egui;
use egui_phosphor::regular as icon;

use super::create_link::{label_cell, path_row, pick_folder, symlink_hint};
use super::dock;
use super::shortcuts::Lists;
use super::stepper::{self, Choice};
use super::{theme, green, red, yellow};
use crate::core::settings::{ColorMode, LinksOrder, MoveView, Settings, WindowPlace};
use crate::core::interface::{Combo, Interface, MenuPlace, PanelView, TrayContent};
use crate::core::{data_dir, shell_menu, update};
use crate::core::i18n::{self, t, Lang};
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
                t("Sin pulsar «Simular» antes. Se comprueba todo igual", "Without pressing «Simulate» first. Everything is still checked"),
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
                    "«Mover y enlazar» comprueba todo y mueve de una vez. Si algo está mal, no se toca nada. \
                     Lo que pierdes es ver el plan antes.",
                    "«Move and link» checks everything and moves in one go. If something is wrong, nothing is touched. \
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
    General,
    Advanced,
}

pub struct SettingsState {
    group: Group,
    /// Esperando la combinación nueva para los atajos y discos.
    catching: bool,
    combo_error: bool,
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
            catching: false,
            combo_error: false,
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

    /// Guarda la vista elegida en la página «Mover».
    pub fn set_move_view(&mut self, view: MoveView) {
        self.settings.move_view = view;
        self.persist_or_warn();
    }

    pub fn shortcuts(&self) -> Lists {
        Lists { from: self.settings.shortcuts_from.clone(), to: self.settings.shortcuts_to.clone() }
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

    /// Teclas de los atajos y discos: cambia la combinación si se está eligiendo y, si no,
    /// `true` cuando se pulsa la elegida. Va antes que nadie: así no la escribe un campo.
    pub fn combo_pressed(&mut self, ctx: &egui::Context) -> bool {
        let (key, editing) = ctx.input_mut(|i| {
            let wanted = &self.settings.interface.combo;
            let catching = self.catching;
            let mut key = None;
            // Copiar, cortar y pegar no llegan como teclas.
            let editing = i.events.iter().any(|e| matches!(e, egui::Event::Copy | egui::Event::Cut | egui::Event::Paste(_)));
            i.events.retain(|e| {
                let egui::Event::Key { key: k, pressed: true, repeat, modifiers: m, .. } = e else { return true };
                let combo = Combo { ctrl: m.ctrl, alt: m.alt, shift: m.shift, key: k.name().to_owned() };
                if !catching && combo != *wanted {
                    return true;
                }
                if !repeat {
                    key = Some(combo);
                }
                false
            });
            (key, editing)
        });
        if !self.catching {
            return key.is_some();
        }
        match key {
            Some(k) if k.key == "Escape" => (self.catching, self.combo_error) = (false, false),
            Some(k) if k.is_free() => {
                self.settings.interface.combo = k;
                (self.catching, self.combo_error) = (false, false);
                self.persist_or_warn();
            }
            None => self.combo_error |= editing,
            Some(_) => self.combo_error = true,
        }
        false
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
        t("Se guarda sola al cambiar cualquier cosa.", "Saved automatically whenever you change something."),
        |ui| {
            let groups = [
                Choice::new(Group::Look, t("Interfaz", "Interface")),
                Choice::new(Group::General, t("General", "General")),
                Choice::new(Group::Advanced, t("Avanzado", "Advanced")),
            ];
            if let Some(group) = stepper::show(ui, t("Sección", "Section"), stepper::WIDTH, st.group, &groups) {
                st.group = group;
                st.asking = None;
                st.message = None;
            }
        },
    );
    if st.group != Group::Look || !ui.input(|i| i.focused) {
        (st.catching, st.combo_error) = (false, false);
    }
    // En «Avanzado» sale junto a lo que se acaba de tocar.
    if let Some((color, msg)) = st.message.as_ref().filter(|_| st.group != Group::Advanced) {
        theme::status(ui, *color, msg);
        ui.add_space(8.0);
    }
    egui::ScrollArea::vertical()
        .id_salt(st.group as u8)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let sections: &[fn(&mut egui::Ui, &mut SettingsState)] = match st.group {
                Group::Look => &[look_section, place_section],
                Group::General => &[general_section, defaults_section, explorer_section, about_section],
                Group::Advanced => &[symlink_section, data_section, expert_section],
            };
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
            .checkbox(&mut on, t("«Mover con PathShift» al hacer clic derecho en una carpeta", "«Move with PathShift» when you right-click a folder"))
            .changed()
        {
            let result = if on { shell_menu::turn_on() } else { shell_menu::turn_off() };
            st.shell_menu = shell_menu::is_on();
            st.shell_error = result
                .err()
                .map(|e| tr!("No se pudo cambiar el menú del Explorador: {e}", "The Explorer menu could not be changed: {e}"));
        }
        theme::help(ui, t(
            "En Windows 11 sale en «Mostrar más opciones». Solo abre PathShift con esa carpeta puesta: no mueve nada. \
             Apágalo antes de borrar PathShift.",
            "In Windows 11 it is under «Show more options». It only opens PathShift with that folder filled in: nothing is moved. \
             Turn it off before deleting PathShift.",
        ));
        if let Some(e) = &st.shell_error {
            theme::status(ui, red(), e);
        }
    });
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
            if ui.add_enabled(!asking, egui::Button::new(t("Buscar actualizaciones", "Check for updates"))).clicked() {
                let (tx, rx) = mpsc::channel();
                let ctx = ui.ctx().clone();
                std::thread::spawn(move || {
                    let _ = tx.send(update::check());
                    ctx.request_repaint();
                });
                st.update = Update::Asking(rx);
            }
            if ui.button(t("Ver en GitHub", "View on GitHub")).clicked() {
                ui.ctx().open_url(egui::OpenUrl::new_tab(update::REPO_URL));
            }
            if asking {
                ui.spinner();
            }
        });
        match &st.update {
            Update::Answer(Ok(Some(new))) => {
                theme::status(ui, yellow(), &tr!("Hay una versión nueva: {new}", "There is a new version: {new}"));
                if ui.add(theme::suggested(t("Abrir la página de descarga", "Open the download page"))).clicked() {
                    ui.ctx().open_url(egui::OpenUrl::new_tab(update::DOWNLOAD_URL));
                }
            }
            Update::Answer(Ok(None)) => theme::status(ui, green(), t("Tienes la última versión.", "You have the latest version.")),
            Update::Answer(Err(e)) => theme::status(ui, red(), &tr!("No se pudo buscar: {e}", "The check failed: {e}")),
            _ => {}
        }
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

fn general_section(ui: &mut egui::Ui, st: &mut SettingsState) {
    theme::card(ui, None, |ui| language_rows(ui, st));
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
            (PanelView::Tray, t("En bandeja", "In a tray")),
            (PanelView::Hidden, t("Oculto", "Hidden")),
        ]);
        if new.panel == PanelView::Tray {
            set_row(ui, t("La bandeja muestra", "The tray shows"), &mut new.tray, &[
                (TrayContent::Both, t("Atajos y discos", "Shortcuts and drives")),
                (TrayContent::Shortcuts, t("Solo atajos", "Only shortcuts")),
                (TrayContent::Drives, t("Solo discos", "Only drives")),
            ]);
            if new.tray != TrayContent::Drives {
                set_row(ui, t("Atajos en la bandeja", "Shortcuts in the tray"), &mut new.tray_list, &[(false, t("Iconos", "Icons")), (true, t("Lista", "List"))]);
            }
            set_row(ui, t("La bandeja se abre", "The tray opens"), &mut new.tray_hover, &[
                (false, t("Con un clic", "With a click")),
                (true, t("Al pasar el mouse", "On mouse over")),
            ]);
        } else {
            set_row(ui, t("Lado de la tarjeta", "Card side"), &mut new.panel_right, &[(false, t("Izquierda", "Left")), (true, t("Derecha", "Right"))]);
        }
        combo_row(ui, st);
        if new.names || new.panel == PanelView::Always {
            theme::help(ui, t(
                "En una ventana estrecha, lo que está siempre a la vista se encoge para no quitarle sitio a la página.",
                "In a narrow window, whatever is always visible shrinks so the page keeps its room.",
            ));
        }
        let shown = if new.panel == PanelView::Tray {
            t("La bandeja está en la flecha del menú. Su ancho se cambia arrastrando el borde.", "The tray is behind the arrow in the menu. Drag its edge to change its width.")
        } else {
            t("La tarjeta se mueve arrastrando su título, y su ancho se cambia desde el borde.", "Drag the card by its title to move it, and by its edge to change its width.")
        };
        theme::help(ui, shown);
        let factory = Interface::default();
        if ui.add_enabled(new != factory, egui::Button::new(t("Restaurar interfaz", "Restore interface"))).clicked() {
            new = factory;
        }
    });
    // La combinación ya se guardó aparte.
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

/// La combinación de teclas de los atajos y discos: se pulsa y se teclea la nueva.
fn combo_row(ui: &mut egui::Ui, st: &mut SettingsState) {
    let label = t("Tecla para verlos", "Key to show them");
    ui.horizontal(|ui| {
        ui.label(label);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let text = if st.catching { t("Pulsa las teclas…", "Press the keys…").to_owned() } else { st.settings.interface.combo.text(dock::shift()) };
            let button = egui::Button::new(text).fill(if st.catching { theme::colors().selected } else { theme::colors().field });
            let resp = ui.add_sized([stepper::WIDTH, theme::CONTROL_H], button);
            let hint = t("Púlsalo y teclea la combinación nueva.", "Press it and type the new combination.");
            if resp.on_hover_text(hint).clicked() {
                (st.catching, st.combo_error) = (!st.catching, false);
            }
        });
    });
    if st.combo_error {
        theme::status(ui, yellow(), t(
            "Esa no se puede: usa Ctrl o Alt con una letra, o una tecla F, que no se use ya (como Ctrl + C).",
            "That one will not work: use Ctrl or Alt with a letter, or an F key, not already in use (like Ctrl + C).",
        ));
    } else if st.catching {
        theme::help(ui, t("Esc cancela.", "Esc cancels."));
    }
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
        (ColorMode::PathShift, t("PathShift", "PathShift")),
        (ColorMode::Dark, t("Oscuro", "Dark")),
        (ColorMode::Light, t("Claro", "Light")),
        (ColorMode::Windows, t("Según Windows", "Same as Windows")),
    ]
    .map(|(mode, name)| Choice { value: mode, name: name.to_owned(), sample: Some(theme::sample(mode)) });
    if let Some(new) = choice_row(ui, t("Colores", "Colors"), st.settings.colors, &options) {
        st.settings.colors = new;
        st.persist_or_warn();
    }
    if st.settings.colors == ColorMode::Windows {
        theme::help(ui, t("Cambia solo cuando cambias Windows entre claro y oscuro.", "Changes by itself when you switch Windows between light and dark."));
    }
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
    theme::help(
        ui,
        t(
            "También con Ctrl + y Ctrl − (Ctrl 0 vuelve a Normal). Tu tamaño personalizado se recuerda.",
            "Also with Ctrl + and Ctrl − (Ctrl 0 goes back to Normal). Your custom size is remembered.",
        ),
    );
}

/// Idioma de la interfaz. Se aplica al momento y se guarda.
fn language_rows(ui: &mut egui::Ui, st: &mut SettingsState) {
    let options = Lang::ALL.map(|l| Choice::new(l, l.name()));
    // En los dos idiomas: quien no entienda el actual debe poder encontrarlo.
    if let Some(chosen) = choice_row(ui, "Idioma / Language", st.settings.lang(), &options) {
        st.settings.language = Some(chosen);
        i18n::set(chosen);
        st.persist_or_warn();
    }
    if st.settings.language.is_none() {
        theme::help(ui, t("Elegido según el idioma de Windows.", "Chosen from the Windows language."));
    }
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
            if ui.button(t("\u{E094} Volver a comprobar", "\u{E094} Check again")).clicked() {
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
        if leaving {
            ui.add_space(theme::GAP);
            warning_panel(ui, st, Toggle::Expert);
        }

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
                if st.asking == Some(toggle) {
                    warning_panel(ui, st, toggle);
                    ui.add_space(8.0);
                }
            }
        });
        if expert && st.settings.no_backups && st.settings.permanent_delete {
            ui.add_space(4.0);
            theme::status(ui, red(), t(
                "Con las dos últimas encendidas, el original se borra al terminar y no hay vuelta atrás.",
                "With the last two on, the original is deleted at the end and there is no going back.",
            ));
        }
        if let Some((color, msg)) = &st.message {
            ui.add_space(8.0);
            theme::status(ui, *color, msg);
        }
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
            if theme::switch(ui, on || st.asking == Some(toggle), name).clicked() {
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
                    t("Mover y enlazar", "Move and link"),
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
            cancel = ui.button(if expert { t("Que se quede", "Let her stay") } else { t("Cancelar", "Cancel") }).clicked();
            go = ui.add(theme::primary(if expert { t("Despedirla", "Fire her") } else { t("Activar", "Turn on") })).clicked();
        });
    });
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
    theme::card_frame(theme::colors().border).show(ui, |ui| {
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
                    if ui.button(t("Cambiar", "Change")).clicked() {
                        if let Some(p) = pick_folder(t("Carpeta para los datos de PathShift", "Folder for PathShift's data"), "") {
                            st.data_request = Some(DataRequest::MoveTo(p));
                        }
                    }
                    if ui.add_enabled(!at_home, egui::Button::new(t("Volver al original", "Back to the original"))).clicked() {
                        st.data_request = home.map(DataRequest::MoveTo);
                    }
                });
            }
            Err(e) => {
                theme::status(ui, red(), &tr!("No se pueden leer los datos: {e}.", "The data cannot be read: {e}."));
                ui.horizontal(|ui| {
                    if ui.add(theme::suggested(t("Volver a probar", "Try again"))).clicked() {
                        st.data_request = Some(DataRequest::Retry);
                    }
                    let fresh = ui.button(t("Usar la carpeta original", "Use the original folder")).on_hover_text(t(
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
                if ui.button(t("Usar esos datos", "Use that data")).on_hover_text(hint).clicked() {
                    st.data_request = Some(DataRequest::Adopt(dir));
                }
                if ui.button(t("Dejarlo como está", "Leave it as it is")).clicked() {
                    st.data_found = None;
                }
            });
        }
        if let Some((color, msg)) = &st.data_message {
            theme::status(ui, *color, msg);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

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
            let mut hit = false;
            let _ = ctx.run(egui::RawInput { events, ..Default::default() }, |ctx| hit |= st.combo_pressed(ctx));
            hit
        };
        assert!(press(&mut st, egui::Key::B, true));
        assert!(!press(&mut st, egui::Key::B, false));
        st.catching = true;
        assert!(!press(&mut st, egui::Key::J, false));
        assert!(st.catching && st.combo_error, "una letra suelta no vale");
        assert!(!press(&mut st, egui::Key::J, true));
        assert!(!st.catching && !st.combo_error);
        assert!(press(&mut st, egui::Key::J, true) && !press(&mut st, egui::Key::B, true));
        st.catching = true;
        press(&mut st, egui::Key::Escape, false);
        assert!(!st.catching && press(&mut st, egui::Key::J, true), "Esc la deja como estaba");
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
