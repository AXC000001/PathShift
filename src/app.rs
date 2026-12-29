use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use eframe::egui;

use crate::core::keys::Act;
use crate::core::journal::{Journal, Operation, Stage};
use crate::core::settings::{Settings, WindowPlace};
use crate::core::awake::Awake;
use crate::core::{batch, clipboard, data_dir, instance, power, shell_menu};
use crate::ui::taskbar::Taskbar;
use crate::ui::tray::Tray;
use crate::ui::window_bar::WindowBar;
use crate::core::i18n::{self, t};
use crate::core::{count, mover};
use crate::tr;
use crate::ui::{self, red, yellow};

/// Journal compartido entre la UI y los hilos que ejecutan operaciones.
pub type SharedJournal = Arc<Mutex<Journal>>;

pub fn lock(journal: &SharedJournal) -> MutexGuard<'_, Journal> {
    journal.lock().unwrap_or_else(PoisonError::into_inner)
}

fn open_journal() -> Result<SharedJournal, String> {
    let dir = data_dir::current()?;
    Journal::open(dir.join(data_dir::JOURNAL)).map(|j| Arc::new(Mutex::new(j))).map_err(|e| e.to_string())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Move,
    LinkOnly,
    Links,
    Find,
    Settings,
}

/// Lo que se avisa antes de apagar la PC.
const OFF_AFTER: Duration = Duration::from_secs(60);

/// Lo que cuenta la franja de arriba.
#[derive(Default)]
struct TopNotice {
    closing: bool,
    pending: Vec<Operation>,
    message: Option<(egui::Color32, String)>,
}

/// Una operación a medias. Devuelve si se pidió revertirla.
fn unfinished(ui: &mut egui::Ui, op: &Operation, can_revert: bool) -> bool {
    let mut revert = false;
    ui.horizontal_wrapped(|ui| {
        ui.colored_label(
            yellow(),
            tr!(
                "\u{E4E0} Operación a medias: {}  ->  {} (se quedó en «{}»).",
                "\u{E4E0} Unfinished operation: {}  ->  {} (stopped at «{}»).",
                op.source.display(),
                op.dest.display(),
                op.stage.label()
            ),
        );
        let button = ui
            .add_enabled(can_revert, ui::theme::button(t("\u{E08A} Revertir", "\u{E08A} Revert")))
            .on_hover_text(t(
                "Deja todo como estaba antes de empezar. No borra datos originales.",
                "Puts everything back as it was before starting. Original data is not deleted.",
            ));
        revert = button.clicked();
    });
    if op.stage == Stage::RollbackFailed {
        if let Some(err) = &op.error {
            ui.colored_label(red(), tr!("   La reversión automática falló: {err}", "   The automatic revert failed: {err}"));
            ui::help::why(ui, err);
        }
    }
    revert
}

struct PowerOff {
    at: Instant,
    error: Option<String>,
    /// Que no se duerma durante la cuenta atrás.
    _awake: Awake,
}

/// «La PC se apaga en 42 s». `Some(false)`: no apagar; `Some(true)`: ya.
fn off_window(ctx: &egui::Context, left: Duration, error: Option<&str>) -> Option<bool> {
    let mut choice = ctx.input(|i| i.key_pressed(egui::Key::Escape)).then_some(false);
    let shown = egui::Window::new(t("Terminado", "Finished"))
        .id(egui::Id::new("power_off"))
        .collapsible(false)
        .resizable(false)
        .constrain_to(ui::theme::room(ctx))
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            ui.set_width(360.0);
            if let Some(e) = error {
                ui::theme::status(ui, red(), e);
                ui::help::why(ui, e);
            } else {
                let secs = left.as_secs_f32().ceil() as u32;
                ui::theme::status(ui, ui::theme::colors().text, &tr!("La PC se apaga en {secs} s", "The PC turns off in {secs} s"));
                ui::theme::help(ui, t("Todo se movió bien. Guarda lo que tengas abierto.", "Everything was moved. Save whatever you have open."));
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if error.is_some() {
                    if ui.add(ui::theme::button(t("Cerrar", "Close"))).clicked() {
                        choice = Some(false);
                    }
                    return;
                }
                if ui.add(ui::theme::primary(t("No apagar", "Keep it on"))).clicked() {
                    choice = Some(false);
                }
                if ui.add(ui::theme::button(t("Apagar ya", "Turn off now"))).clicked() {
                    choice = Some(true);
                }
            });
        });
    if let Some(w) = shown {
        ui::motion::window(ctx, w.response.id, w.response.layer_id, w.response.rect, choice.is_some());
    }
    ctx.request_repaint_after(Duration::from_millis(200));
    choice
}

pub struct PathShiftApp {
    tab: Tab,
    dock: ui::dock::Dock,
    create_link: ui::create_link::CreateLinkState,
    manager: ui::manager::ManagerState,
    settings: ui::settings::SettingsState,
    /// Error en texto si no se pudo abrir (entonces no se permite mover nada).
    journal: Result<SharedJournal, String>,
    /// Reversión de una operación pendiente, corriendo en segundo plano.
    revert: Option<mpsc::Receiver<Result<(), String>>>,
    revert_msg: Option<(egui::Color32, String)>,
    /// Lo último que dijo la franja de arriba: es lo que se ve mientras se cierra.
    said: TopNotice,
    /// Los enlaces con problemas de los que habló la de abajo.
    problems_said: u64,
    close_blocked: bool,
    /// Cuenta atrás para apagar la PC.
    off: Option<PowerOff>,
    /// Idioma con el que se escribieron los mensajes que hay en pantalla.
    lang: i18n::Lang,
    /// Dónde quedó el archivo de ajustes si estaba dañado, hasta que se cierre el aviso.
    damaged: Option<PathBuf>,
    /// Lo que dice ese aviso mientras se va.
    damaged_said: String,
    /// Carpetas que llegan de otra ventana que se intentó abrir.
    requests: mpsc::Receiver<Vec<PathBuf>>,
    taskbar: Option<Taskbar>,
    /// `None`: se quedó la barra de título de Windows.
    window_bar: Option<WindowBar>,
    tray: Option<Tray>,
    /// Última posición conocida de la ventana.
    place: Option<WindowPlace>,
}

impl PathShiftApp {
    pub fn new(cc: &eframe::CreationContext<'_>, folder: Option<PathBuf>, data_dir: Option<PathBuf>) -> Self {
        ui::theme::apply(&cc.egui_ctx);
        // El idioma primero: hasta los errores al abrir salen en el correcto.
        let damaged = Settings::default_path().and_then(|p| Settings::rescue(&p));
        let settings = ui::settings::SettingsState::load();
        cc.egui_ctx.set_zoom_factor(settings.scale());
        let lang = settings.get().lang();
        i18n::set(lang);
        shell_menu::refresh();
        let journal = open_journal();
        // Revisar los enlaces al abrir, para avisar si alguno se rompió.
        let mut manager = ui::manager::ManagerState::default();
        if let Ok(j) = &journal {
            manager.refresh(j);
        }
        let mut create_link = ui::create_link::CreateLinkState::default();
        create_link.set_default_kind(settings.get().default_kind);
        create_link.remember_in(data_dir::file(batch::PENDING));
        if let Some(folder) = folder {
            create_link.add_folders(&[folder]);
        }
        let place = settings.get().window;
        // Al quitar la barra de Windows, winit olvida que se pidió maximizada.
        if place.is_some_and(|p| p.maximized) {
            cc.egui_ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(true));
        }
        ui::popup::set_owner(window_id(cc));
        Self {
            tab: Tab::Move,
            dock: ui::dock::Dock::new(&settings.get().interface),
            create_link,
            manager,
            settings,
            journal,
            revert: None,
            revert_msg: None,
            said: TopNotice::default(),
            problems_said: 0,
            close_blocked: false,
            off: None,
            lang,
            damaged,
            damaged_said: String::new(),
            requests: watch_requests(&cc.egui_ctx, data_dir),
            taskbar: window_id(cc).and_then(Taskbar::new),
            window_bar: window_id(cc).and_then(|id| WindowBar::new(&cc.egui_ctx, id)),
            tray: window_id(cc).and_then(|id| Tray::new(&cc.egui_ctx, id)),
            place,
        }
    }

    /// Si cambió el idioma, quita los mensajes escritos en el anterior (no se
    /// pueden traducir: ya son texto).
    fn apply_lang(&mut self, lang: i18n::Lang) {
        i18n::set(lang);
        if lang != self.lang {
            self.lang = lang;
            shell_menu::refresh();
            self.forget_texts();
        }
    }

    fn forget_texts(&mut self) {
        self.revert_msg = None;
        self.create_link.forget_texts();
        self.manager.forget_texts();
        self.settings.forget_texts();
    }

    fn busy(&self) -> bool {
        self.create_link.is_busy() || self.manager.is_busy() || self.revert.is_some()
    }

    /// Recoge cómo acabó la reversión.
    fn poll_revert(&mut self) {
        if let Some(rx) = &self.revert {
            if let Ok(result) = rx.try_recv() {
                self.revert = None;
                self.create_link.check_again();
                self.revert_msg = Some(match result {
                    Ok(()) => (ui::green(), t("\u{E184} Operación revertida: todo quedó como al principio.", "\u{E184} Operation reverted: everything is back as it was.").into()),
                    Err(e) => (red(), tr!("\u{E4F8} No se pudo revertir: {e}. No se borró nada.", "\u{E4F8} Could not revert: {e}. Nothing was deleted.")),
                });
            }
        }
    }

    /// Aviso de operaciones que quedaron a medias, con botón para revertirlas.
    fn pending_banner(&mut self, ctx: &egui::Context) {
        self.poll_revert();
        let journal = match &self.journal {
            Ok(j) => j.clone(),
            Err(e) => {
                let msg = tr!(
                    "\u{E4F8} No se pudo abrir el registro de operaciones ({e}). «Mover carpeta» está desactivado por seguridad.",
                    "\u{E4F8} Could not open the operations log ({e}). «Move folder» is disabled for safety."
                );
                ui::theme::strip(ctx, "journal_error", true, true, |ui| {
                    ui.colored_label(red(), &msg);
                    ui::help::why(ui, &msg);
                });
                return;
            }
        };
        // Si hay una operación en marcha el journal está ocupado: no se muestra nada. Al revertir,
        // el aviso se queda como está hasta saber el resultado (si no, se cerraba y se volvía a abrir).
        let reverting = self.revert.is_some();
        let pending: Vec<Operation> = match journal.try_lock() {
            _ if reverting => std::mem::take(&mut self.said.pending),
            Ok(j) => j.incomplete().cloned().collect(),
            Err(_) => Vec::new(),
        };
        let show_close_warning = self.close_blocked && self.busy();
        let open = reverting || !pending.is_empty() || self.revert_msg.is_some() || show_close_warning;
        if open {
            self.said = TopNotice { closing: show_close_warning, pending, message: self.revert_msg.clone() };
        }
        let said = std::mem::take(&mut self.said);
        ui::theme::strip(ctx, "pending", true, open, |ui| {
            if said.closing {
                ui.colored_label(
                    yellow(),
                    t(
                        "\u{E4E0} Hay una operación en curso. Espera a que termine antes de cerrar PathShift.",
                        "\u{E4E0} An operation is in progress. Wait for it to finish before closing PathShift.",
                    ),
                );
            }
            for op in &said.pending {
                if unfinished(ui, op, !self.busy()) && open {
                    self.revert_msg = None;
                    self.revert = Some(start_revert(ctx, journal.clone(), op.id));
                }
            }
            if self.revert.is_some() {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(t("Revirtiendo…", "Reverting…"));
                });
            }
            let mut dismiss = false;
            if let Some((color, msg)) = &said.message {
                ui.horizontal(|ui| {
                    ui.colored_label(*color, msg);
                    dismiss = ui.small_button("\u{E4F6}").clicked();
                });
                if *color == red() {
                    ui::help::why(ui, msg);
                }
            }
            if dismiss {
                self.revert_msg = None;
            }
        });
        self.said = said;
    }
}

impl PathShiftApp {
    /// Los ajustes volvieron a los de fábrica: si no se dice, parece que PathShift los olvidó.
    fn damaged_banner(&mut self, ctx: &egui::Context) {
        if let Some(aside) = &self.damaged {
            self.damaged_said = tr!(
                "\u{E4E0} No se pudieron leer tus ajustes y se usan los de fábrica. Tus carpetas y enlaces están bien. El archivo dañado quedó en {}.",
                "\u{E4E0} Your settings could not be read and the defaults are in use. Your folders and links are fine. The damaged file was kept in {}.",
                aside.display()
            );
        }
        let mut dismiss = false;
        ui::theme::strip(ctx, "damaged_settings", true, self.damaged.is_some(), |ui| {
            ui.colored_label(yellow(), &self.damaged_said);
            ui.horizontal(|ui| dismiss = ui.add(ui::theme::button(t("Entendido", "Got it"))).clicked());
            ui::help::why(ui, &self.damaged_said);
        });
        if dismiss {
            self.damaged = None;
        }
    }

    /// Arrastrar carpetas desde el Explorador: mientras se arrastran, aviso encima de todo;
    /// al soltarlas se añaden a «Mover carpeta», o a «Solo enlazar» si es la página abierta.
    /// Con una operación en curso no se hace nada.
    fn folder_drop(&mut self, ctx: &egui::Context) {
        if self.busy() {
            return;
        }
        let (hovering, dropped) = ctx.input(|i| {
            (
                !i.raw.hovered_files.is_empty(),
                i.raw.dropped_files.iter().filter_map(|f| f.path.clone()).collect::<Vec<_>>(),
            )
        });
        let linking = self.tab == Tab::LinkOnly;
        // Mientras se arrastra desde el Explorador, Windows no le cuenta a la ventana dónde va el ratón.
        let at = (hovering || !dropped.is_empty()).then(|| mouse_in(ctx)).flatten();
        let onto = at.filter(|_| self.tab == Tab::Move).and_then(|at| self.create_link.master_at(at));
        if !dropped.is_empty() {
            if linking {
                self.create_link.link_folders(&dropped);
            } else {
                self.tab = Tab::Move;
                self.create_link.drop_folders(&dropped, at.filter(|_| onto.is_some()));
            }
        } else if hovering {
            // Sin sucesos del ratón hay que mirar cada poco por dónde va.
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
            let screen = ctx.screen_rect();
            let painter = ctx.layer_painter(egui::LayerId::new(
                egui::Order::Foreground,
                egui::Id::new("folder_drop"),
            ));
            painter.rect_filled(screen, 0.0, egui::Color32::from_black_alpha(190));
            let into = onto.as_ref().map(|(_, name)| tr!("\u{E256} Suéltalas para meterlas en «{name}»", "\u{E256} Drop them to put them in «{name}»"));
            if let Some((rect, _)) = &onto {
                let c = ui::theme::colors();
                painter.rect(*rect, ui::theme::RADIUS, c.accent.gamma_multiply(0.35), egui::Stroke::new(2.0_f32, c.accent_hover));
            }
            painter.text(
                screen.center(),
                egui::Align2::CENTER_CENTER,
                if let Some(into) = &into {
                    into
                } else if linking {
                    t("\u{E256} Suelta aquí las carpetas que quieres enlazar", "\u{E256} Drop here the folders you want to link")
                } else {
                    t("\u{E256} Suelta aquí las carpetas que quieres mover", "\u{E256} Drop here the folders you want to move")
                },
                egui::FontId::proportional(26.0),
                egui::Color32::WHITE,
            );
        }
    }

    /// Ctrl + V: las carpetas copiadas en el Explorador (o sus rutas) se añaden igual que al
    /// soltarlas. Escribiendo en un campo, un texto se pega ahí como siempre.
    fn paste(&mut self, ctx: &egui::Context) {
        let pressed = self.window_bar.as_ref().is_some_and(WindowBar::take_paste);
        if self.busy() || self.settings.is_catching() {
            return;
        }
        let linking = self.tab == Tab::LinkOnly;
        let mut paths = if pressed { clipboard::files() } else { Vec::new() };
        let writing = ctx.memory(|m| m.focused()).is_some_and(|id| egui::TextEdit::load_state(ctx, id).is_some());
        if paths.is_empty() && !writing && (linking || self.tab == Tab::Move) {
            let text = ctx.input(|i| i.events.iter().find_map(|e| if let egui::Event::Paste(t) = e { Some(t.clone()) } else { None }));
            paths = text.map_or_else(Vec::new, |t| clipboard::paths_in(&t));
        }
        if paths.is_empty() {
            return;
        }
        if linking {
            self.create_link.link_folders(&paths);
        } else {
            self.tab = Tab::Move;
            self.create_link.add_folders(&paths);
        }
    }

    /// Aviso, abajo, si algún enlace registrado está roto (fuera de Mis enlaces).
    fn health_banner(&mut self, ctx: &egui::Context) {
        let problems = self.manager.problems() as u64;
        if problems > 0 {
            self.problems_said = problems;
        }
        let problems_said = self.problems_said;
        ui::theme::strip(ctx, "health_alert", false, problems > 0 && self.tab != Tab::Links, |ui| {
            ui.horizontal(|ui| {
                ui.colored_label(
                    yellow(),
                    tr!(
                        "\u{E4E0} {} con problemas.",
                        "\u{E4E0} {} with problems.",
                        count(problems_said, t("enlace", "link"), t("enlaces", "links"))
                    ),
                );
                if ui.add(ui::theme::button(t("Ver en Mis enlaces", "Open My links"))).clicked() {
                    self.tab = Tab::Links;
                }
            });
        });
    }
}

/// Dónde está el ratón dentro de la ventana, preguntado a Windows.
fn mouse_in(ctx: &egui::Context) -> Option<egui::Pos2> {
    use windows_sys::Win32::{Foundation::POINT, UI::WindowsAndMessaging::GetCursorPos};
    let mut p = POINT { x: 0, y: 0 };
    // SAFETY: Windows escribe el punto en `p`, que vive toda la llamada.
    if unsafe { GetCursorPos(&raw mut p) } == 0 {
        return None;
    }
    let window = ctx.input(|i| i.viewport().inner_rect)?;
    let scale = ctx.pixels_per_point();
    Some((egui::pos2(p.x as f32 / scale, p.y as f32 / scale) - window.min).to_pos2())
}

fn start_revert(
    ctx: &egui::Context,
    journal: SharedJournal,
    id: u64,
) -> mpsc::Receiver<Result<(), String>> {
    let (tx, rx) = mpsc::channel();
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let _awake = Awake::new();
        let result = mover::rollback_incomplete(&mut lock(&journal), id).map_err(|e| e.to_string());
        let _ = tx.send(result);
        ctx.request_repaint();
    });
    rx
}

impl PathShiftApp {
    /// Un paso más, uno menos o el tamaño normal.
    fn zoom_to(ctx: &egui::Context, act: Act) {
        let by = |step| ui::theme::clamp_scale(ctx.zoom_factor() + step).min(ui::theme::max_scale(ctx));
        ctx.set_zoom_factor(match act {
            Act::Bigger => by(ui::theme::SCALE_STEP),
            Act::Smaller => by(-ui::theme::SCALE_STEP),
            _ => ui::theme::SCALE_DEFAULT,
        });
    }

    /// Cualquier cambio de tamaño (teclas, botones, deslizador) se guarda.
    fn keep_zoom(&mut self, ctx: &egui::Context) {
        let z = ctx.zoom_factor();
        if (z - self.settings.scale()).abs() > 0.001 {
            self.settings.set_scale(z);
        }
    }
}

impl PathShiftApp {
    /// Dibuja la página con todo lo que la rodea. `page` va entre las barras y lo que flota.
    fn around(&mut self, ctx: &egui::Context, page: impl FnOnce(&mut Self)) {
        use egui_phosphor::regular as icon;
        // Primero lo que crea enlaces; después, lo que los enseña.
        let tabs = [Tab::Move, Tab::LinkOnly, Tab::Links, Tab::Find, Tab::Settings];
        let item = |n: usize, icon, name, badge| ui::dock::Item { icon, name, badge, keys: self.settings.key_text(Act::PAGES[n]) };
        let items = [
            item(0, icon::ARROW_RIGHT, t("Mover carpeta", "Move folder"), 0),
            item(1, icon::PLUS, t("Solo enlazar", "Link only"), 0),
            item(2, icon::LINK, t("Mis enlaces", "My links"), self.manager.problems()),
            item(3, icon::MAGNIFYING_GLASS, t("Buscar enlaces", "Find links"), 0),
            item(4, icon::GEAR, t("Configuración", "Settings"), 0),
        ];
        let at = |tab| tabs.iter().position(|t| *t == tab).unwrap_or(0);
        if self.tab != Tab::Settings {
            self.settings.stop_catching();
        }
        match self.settings.key_pressed(ctx) {
            Some(Act::Panel) => self.dock.toggle(&self.settings.get().interface),
            Some(act @ (Act::Bigger | Act::Smaller | Act::Normal)) => Self::zoom_to(ctx, act),
            // Con una pregunta delante, primero se contesta.
            Some(_) if self.manager.is_asking() => {}
            Some(Act::Help) => {
                self.tab = Tab::Settings;
                self.settings.open_help();
            }
            Some(page) => self.tab = Act::PAGES.iter().position(|a| *a == page).map_or(self.tab, |n| tabs[n]),
            None => {}
        }
        let note = self.settings.expert().then(|| t("Modo experto", "Expert mode"));
        if let Some(n) = self.dock.bars(ctx, self.window_bar.as_ref(), note, &items, at(self.tab), &self.settings.get().interface) {
            self.tab = tabs[n];
        }
        let before = self.settings.get().interface.clone();
        page(self);

        // Si la página acaba de cambiarla, la tarjeta sigue como estaba en este fotograma, igual que el menú y la
        // página: así cambia todo a la vez.
        let chosen = Some(self.settings.get().interface.clone()).filter(|now| *now != before);
        let mut interface = before;
        let mut lists = self.settings.shortcuts();
        lists.temp = self.create_link.temp_shortcuts(&lists.to);
        // Solo mientras se ve de qué movimiento se habla.
        let forecast = if self.tab == Tab::Move { self.create_link.forecast() } else { Vec::new() };
        let out = self.dock.float(ctx, &items, at(self.tab), &mut interface, &mut lists, &forecast);
        self.create_link.set_temp_shortcuts(std::mem::take(&mut lists.temp));
        self.settings.set_dock(chosen.unwrap_or(interface), lists, out.save);
        if let Some(n) = out.page {
            self.tab = tabs[n];
        }
        if let Some((side, path)) = out.shortcut {
            self.use_shortcut(side, &path);
        }
    }

    /// Un atajo del menú: rellena la página que se está viendo (o «Mover»).
    fn use_shortcut(&mut self, side: ui::shortcuts::Side, path: &Path) {
        match self.tab {
            Tab::Find => self.manager.search_in(path),
            Tab::LinkOnly => self.create_link.link_shortcut(side, path),
            Tab::Move | Tab::Links | Tab::Settings => {
                self.tab = Tab::Move;
                self.create_link.move_shortcut(side, path);
            }
        }
    }

    /// Cambia la carpeta de datos si se pidió. Nunca con algo en marcha: el historial
    /// se está escribiendo.
    fn data_folder(&mut self, ctx: &egui::Context) {
        if self.busy() {
            return;
        }
        let Some(request) = self.settings.take_data_request() else { return };
        if self.settings.change_data(request) {
            self.journal = open_journal();
            self.create_link.remember_in(data_dir::file(batch::PENDING));
            self.manager = ui::manager::ManagerState::default();
            if let Ok(j) = &self.journal {
                self.manager.refresh(j);
            }
            ctx.set_zoom_factor(self.settings.scale());
        }
    }
}

/// Identificador de la ventana para Windows.
fn window_id(cc: &eframe::CreationContext<'_>) -> Option<isize> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match cc.window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(w) => Some(w.hwnd.get()),
        _ => None,
    }
}

/// Atiende a otra ventana de PathShift que se intentó abrir (p. ej. clic derecho).
fn watch_requests(ctx: &egui::Context, dir: Option<PathBuf>) -> mpsc::Receiver<Vec<PathBuf>> {
    let (tx, rx) = mpsc::channel();
    let ctx = ctx.clone();
    if let Some(dir) = dir {
        std::thread::spawn(move || loop {
            std::thread::sleep(Duration::from_millis(300));
            if let Some(folders) = instance::take_requests(&dir) {
                if tx.send(folders).is_err() {
                    return;
                }
                ctx.request_repaint();
            }
        });
    }
    rx
}

impl PathShiftApp {
    fn open_requests(&mut self, ctx: &egui::Context) {
        while let Ok(folders) = self.requests.try_recv() {
            self.come_back();
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            if !folders.is_empty() && !self.busy() {
                self.tab = Tab::Move;
                self.create_link.add_folders(&folders);
            }
        }
    }

    /// Recoge lo que haya terminado y lo enseña en la barra de tareas. Al acabar, si
    /// la ventana no está delante, su icono parpadea.
    fn progress(&mut self, ctx: &egui::Context) {
        let was_busy = self.create_link.is_busy() || self.manager.is_busy();
        self.create_link.poll();
        self.manager.poll();
        if !self.create_link.set_freeing(self.manager.freeing()) {
            self.manager.stop_telling();
        }
        if self.create_link.take_off_due() {
            self.off = Some(PowerOff { at: Instant::now() + OFF_AFTER, error: None, _awake: Awake::new() });
            // Que se vea: es lo único que puede pararlo.
            self.come_back();
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::RequestUserAttention(egui::UserAttentionType::Critical));
        }
        let progress = self.create_link.progress().or_else(|| self.manager.progress());
        if let Some(taskbar) = &mut self.taskbar {
            taskbar.set(progress);
        }
        if progress.is_some() {
            // Aunque se esté viendo otra página.
            ctx.request_repaint_after(Duration::from_millis(250));
        } else if was_busy && !ctx.input(|i| i.focused) {
            if let Some(tray) = &self.tray {
                tray.tell(t("Terminó. Ábrelo para ver cómo quedó.", "It finished. Open it to see how it went."));
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::RequestUserAttention(egui::UserAttentionType::Informational));
        }
    }

    /// Si estaba junto al reloj, la ventana vuelve.
    fn come_back(&self) {
        if let Some(tray) = &self.tray {
            tray.show();
        }
    }

    /// Al cerrar: a la bandeja si se eligió. Con una operación a medias, nunca se cierra del todo.
    fn closing(&mut self, ctx: &egui::Context) {
        if self.tray.as_ref().is_some_and(Tray::take_quit) {
            if self.busy() {
                self.come_back();
                self.close_blocked = true;
            } else {
                ui::tray::quit(ctx);
            }
        }
        if !ctx.input(|i| i.viewport().close_requested()) {
            return;
        }
        // La cuenta atrás para apagar no se esconde: cerrar la ventana la para.
        let stays = !ui::tray::quitting(ctx) && self.settings.get().close_to_tray && self.off.is_none();
        if stays && self.tray.as_ref().is_some_and(Tray::hide) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        } else if self.busy() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.close_blocked = true;
        }
    }

    /// Recuerda dónde está la ventana. Maximizada o minimizada, conserva el sitio
    /// que tenía antes.
    fn track_window(&mut self, ctx: &egui::Context) {
        // Al abrir, las medidas llegan aún sin la escala de la app ni maximizar.
        if ctx.cumulative_pass_nr() < 5 {
            return;
        }
        let (zoom, ppp) = (ctx.zoom_factor(), ctx.pixels_per_point());
        ctx.input(|i| {
            let v = i.viewport();
            if v.minimized == Some(true) {
                return;
            }
            if v.maximized == Some(true) {
                if let Some(place) = &mut self.place {
                    place.maximized = true;
                }
                return;
            }
            if let (Some(outer), Some(inner)) = (v.outer_rect, v.inner_rect) {
                let title = outer.center_top() + egui::vec2(0.0, 15.0);
                self.place = Some(WindowPlace {
                    pos: [outer.min.x * zoom, outer.min.y * zoom],
                    size: [inner.width() * zoom, inner.height() * zoom],
                    maximized: false,
                    title_px: [(title.x * ppp) as i32, (title.y * ppp) as i32],
                });
            }
        });
    }

    /// Lo que, al cambiar, recoloca o reescribe la ventana entera.
    fn places(&self) -> impl PartialEq {
        let s = self.settings.get();
        (s.lang() as u8, s.interface.menu, s.interface.panel, s.interface.panel_right)
    }
}

impl eframe::App for PathShiftApp {
    /// El fondo, del color de la página: si no, asoma como una raya entre dos paneles
    /// cuando su borde cae a medio píxel.
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        ui::theme::colors().bg.to_normalized_gamma_f32()
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if let Some(tray) = &self.tray {
            tray.remove();
        }
        if let Some(place) = self.place {
            self.settings.set_window(place);
        }
    }

    fn raw_input_hook(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        ui::motion::tick(ctx);
        // La lista que se sale de la ventana no se desplaza.
        if raw.viewport_id == egui::ViewportId::ROOT {
            ui::motion::wheel(ctx, raw);
        }
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let lang = self.settings.get().lang();
        self.apply_lang(lang);
        let places = self.places();
        // Los mensajes guardan su color: con otros colores podrían no leerse.
        if ui::theme::set_colors(ctx, self.settings.get().colors) {
            self.forget_texts();
        }
        ui::motion::begin(ctx, &self.settings.get().effects);
        self.keep_zoom(ctx);
        self.open_requests(ctx);
        self.progress(ctx);
        self.track_window(ctx);
        self.closing(ctx);
        if let Some(tray) = &self.tray {
            tray.arrive();
        }

        if let Some(bar) = &self.window_bar {
            bar.keep_min_size(ctx);
        }
        self.paste(ctx);
        self.around(ctx, |app| app.page(ctx));
        self.power_off(ctx);
        // Otros colores, otro idioma u otro sitio para el menú o la tarjeta: de una cosa a la otra, sin golpe.
        let turns = ui::theme::colors_change(self.settings.get().colors) || self.places() != places;
        ui::motion::finish(ctx, turns);
        self.data_folder(ctx);
    }
}

impl PathShiftApp {
    /// La cuenta atrás, en cualquier página. Si se empieza otra cosa, ya no se apaga.
    fn power_off(&mut self, ctx: &egui::Context) {
        if self.busy() {
            self.off = None;
        }
        let Some(off) = &mut self.off else { return };
        let left = off.at.saturating_duration_since(Instant::now());
        let choice = off_window(ctx, left, off.error.as_deref());
        if choice == Some(false) {
            self.off = None;
        } else if off.error.is_none() && (choice == Some(true) || left.is_zero()) {
            match power::off() {
                Ok(()) => self.off = None,
                Err(e) => off.error = Some(tr!("No se pudo apagar la PC: {e}", "The PC could not be turned off: {e}")),
            }
        }
    }

    fn page(&mut self, ctx: &egui::Context) {
        self.damaged_banner(ctx);
        self.pending_banner(ctx);
        self.health_banner(ctx);
        self.folder_drop(ctx);

        let journal = self.journal.as_ref().ok();
        if self.settings.take_kind_changed() {
            self.create_link.set_default_kind(self.settings.get().default_kind);
        }
        let cfg = self.settings.get().clone();
        let mut to_links = None;
        let mut go = None;
        let mut order = cfg.links_order;
        let next = if cfg.interface.menu.beside() { egui::Vec2::DOWN } else { egui::Vec2::RIGHT };
        egui::CentralPanel::default()
            .frame(ui::theme::page_frame())
            .show(ctx, |ui| {
                ui::motion::turn(ui, "page", self.tab as usize, next, |ui| match self.tab {
                Tab::Move => ui::theme::centered(ui, |ui| {
                    to_links = ui::create_link::show_move(ui, &mut self.create_link, journal, &cfg, self.dock.disks.list());
                }),
                Tab::LinkOnly => ui::theme::centered(ui, |ui| ui::create_link::show_link_only(ui, &mut self.create_link, &cfg, self.dock.disks.list())),
                Tab::Links => ui::theme::centered(ui, |ui| {
                    go = ui::theme::middle(ui, "links", |ui| ui::manager::show(ui, &mut self.manager, journal, &cfg, &mut order));
                }),
                Tab::Find => ui::theme::centered(ui, |ui| {
                    ui::theme::middle(ui, "find", |ui| ui::manager::show_search(ui, &mut self.manager, journal))
                }),
                // Una sola medida para los tres grupos: las flechas de arriba solo suben si el grupo no cabe.
                Tab::Settings => ui::theme::centered(ui, |ui| {
                    ui::theme::middle(ui, "settings", |ui| ui::settings::show(ui, &mut self.settings))
                }),
            })});
        if order != cfg.links_order {
            self.settings.set_links_order(order);
        }
        match go {
            Some(ui::manager::Go::Move) => self.tab = Tab::Move,
            Some(ui::manager::Go::Find) => self.tab = Tab::Find,
            None => {}
        }
        if let Some(asked) = to_links {
            match (asked, journal) {
                (ui::ToLinks::Free(ids), Some(journal)) if self.manager.ask_release(journal, &ids) => {}
                _ => self.tab = Tab::Links,
            }
        }
        if self.tab == Tab::Move {
            if let Some(journal) = journal {
                ui::manager::confirm_window(ctx, &mut self.manager, journal, &cfg);
            }
        }
    }
}
