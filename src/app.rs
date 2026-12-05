use std::sync::{mpsc, Arc, Mutex, MutexGuard, PoisonError};

use eframe::egui;

use crate::core::journal::{Journal, Operation, Stage};
use crate::core::i18n::{self, t};
use crate::core::{count, mover};
use crate::tr;
use crate::ui::{self, RED, YELLOW};

/// Journal compartido entre la UI y los hilos que ejecutan operaciones.
pub type SharedJournal = Arc<Mutex<Journal>>;

pub fn lock(journal: &SharedJournal) -> MutexGuard<'_, Journal> {
    journal.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    CreateLink,
    Manager,
    Settings,
}

pub struct PathShiftApp {
    tab: Tab,
    create_link: ui::create_link::CreateLinkState,
    manager: ui::manager::ManagerState,
    settings: ui::settings::SettingsState,
    /// Error en texto si no se pudo abrir (entonces no se permite mover nada).
    journal: Result<SharedJournal, String>,
    /// Reversión de una operación pendiente, corriendo en segundo plano.
    revert: Option<mpsc::Receiver<Result<(), String>>>,
    revert_msg: Option<(egui::Color32, String)>,
    close_blocked: bool,
    /// Idioma con el que se escribieron los mensajes que hay en pantalla.
    lang: i18n::Lang,
}

impl PathShiftApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        ui::theme::apply(&cc.egui_ctx);
        // El idioma primero: hasta los errores al abrir salen en el correcto.
        let settings = ui::settings::SettingsState::load();
        cc.egui_ctx.set_zoom_factor(settings.scale());
        let lang = settings.get().lang();
        i18n::set(lang);
        let journal = Journal::default_path()
            .ok_or_else(|| t("no se encontró la carpeta %LOCALAPPDATA%", "the %LOCALAPPDATA% folder was not found").to_owned())
            .and_then(|path| Journal::open(path).map_err(|e| e.to_string()))
            .map(|j| Arc::new(Mutex::new(j)));
        // Revisar los enlaces al abrir, para avisar si alguno se rompió.
        let mut manager = ui::manager::ManagerState::default();
        if let Ok(j) = &journal {
            manager.refresh(j);
        }
        let mut create_link = ui::create_link::CreateLinkState::default();
        create_link.set_default_kind(settings.get().default_kind);
        Self {
            tab: Tab::CreateLink,
            create_link,
            manager,
            settings,
            journal,
            revert: None,
            revert_msg: None,
            close_blocked: false,
            lang,
        }
    }

    /// Si cambió el idioma, quita los mensajes escritos en el anterior (no se
    /// pueden traducir: ya son texto).
    fn apply_lang(&mut self, lang: i18n::Lang) {
        i18n::set(lang);
        if lang != self.lang {
            self.lang = lang;
            self.revert_msg = None;
            self.create_link.forget_texts();
            self.manager.forget_texts();
            self.settings.forget_texts();
        }
    }

    fn busy(&self) -> bool {
        self.create_link.is_busy() || self.manager.is_busy() || self.revert.is_some()
    }

    /// Aviso de operaciones que quedaron a medias, con botón para revertirlas.
    fn pending_banner(&mut self, ctx: &egui::Context) {
        if let Some(rx) = &self.revert {
            if let Ok(result) = rx.try_recv() {
                self.revert = None;
                self.revert_msg = Some(match result {
                    Ok(()) => (ui::GREEN, t("✅ Operación revertida: todo quedó como al principio.", "✅ Operation reverted: everything is back as it was.").into()),
                    Err(e) => (RED, tr!("❌ No se pudo revertir: {e}. No se borró nada.", "❌ Could not revert: {e}. Nothing was deleted.")),
                });
            }
        }

        let journal = match &self.journal {
            Ok(j) => j.clone(),
            Err(e) => {
                let msg = format!(
                    "❌ No se pudo abrir el registro de operaciones ({e}). \
                     «Mover y enlazar» está desactivado por seguridad."
                );
                egui::TopBottomPanel::top("journal_error").frame(ui::theme::bar_frame()).show(ctx, |ui| {
                    ui.colored_label(RED, msg);
                });
                return;
            }
        };
        // Si hay una operación en marcha el journal está ocupado: no se muestra nada.
        let pending: Vec<Operation> = match journal.try_lock() {
            Ok(j) => j.incomplete().cloned().collect(),
            Err(_) => Vec::new(),
        };
        let show_close_warning = self.close_blocked && self.busy();
        if pending.is_empty() && self.revert_msg.is_none() && !show_close_warning {
            return;
        }

        egui::TopBottomPanel::top("pending").frame(ui::theme::bar_frame()).show(ctx, |ui| {
            ui.add_space(4.0);
            if show_close_warning {
                ui.colored_label(
                    YELLOW,
                    t(
                        "⚠ Hay una operación en curso. Espera a que termine antes de cerrar PathShift.",
                        "⚠ An operation is in progress. Wait for it to finish before closing PathShift.",
                    ),
                );
            }
            for op in &pending {
                ui.horizontal_wrapped(|ui| {
                    ui.colored_label(
                        YELLOW,
                        tr!(
                            "⚠ Operación a medias: {}  ->  {} (se quedó en «{}»).",
                            "⚠ Unfinished operation: {}  ->  {} (stopped at «{}»).",
                            op.source.display(),
                            op.dest.display(),
                            op.stage.label()
                        ),
                    );
                    let can_revert = !self.busy();
                    let button = ui
                        .add_enabled(can_revert, egui::Button::new(t("↩ Revertir", "↩ Revert")))
                        .on_hover_text(t(
                            "Deja todo como estaba antes de empezar. No borra datos originales.",
                            "Puts everything back as it was before starting. Original data is not deleted.",
                        ));
                    if button.clicked() {
                        self.revert_msg = None;
                        self.revert = Some(start_revert(ctx, journal.clone(), op.id));
                    }
                });
                if op.stage == Stage::RollbackFailed {
                    if let Some(err) = &op.error {
                        ui.colored_label(RED, tr!("   La reversión automática falló: {err}", "   The automatic revert failed: {err}"));
                    }
                }
            }
            if self.revert.is_some() {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(t("Revirtiendo…", "Reverting…"));
                });
            }
            let mut dismiss = false;
            if let Some((color, msg)) = &self.revert_msg {
                ui.horizontal(|ui| {
                    ui.colored_label(*color, msg);
                    dismiss = ui.small_button("✖").clicked();
                });
            }
            if dismiss {
                self.revert_msg = None;
            }
            ui.add_space(4.0);
        });
    }
}

impl PathShiftApp {
    /// Arrastrar una carpeta desde el Explorador: mientras se arrastra, aviso
    /// encima de todo; al soltarla, va a «Mover y enlazar» como carpeta a mover.
    /// Con una operación en curso no se hace nada.
    fn folder_drop(&mut self, ctx: &egui::Context) {
        if self.busy() {
            return;
        }
        let (hovering, dropped) = ctx.input(|i| {
            (
                !i.raw.hovered_files.is_empty(),
                i.raw.dropped_files.iter().find_map(|f| f.path.clone()),
            )
        });
        if let Some(path) = dropped {
            self.tab = Tab::CreateLink;
            self.create_link.drop_folder(&path);
        } else if hovering {
            let screen = ctx.screen_rect();
            let painter = ctx.layer_painter(egui::LayerId::new(
                egui::Order::Foreground,
                egui::Id::new("folder_drop"),
            ));
            painter.rect_filled(screen, 0.0, egui::Color32::from_black_alpha(190));
            painter.text(
                screen.center(),
                egui::Align2::CENTER_CENTER,
                t("📂 Suelta la carpeta para moverla", "📂 Drop the folder to move it"),
                egui::FontId::proportional(26.0),
                egui::Color32::WHITE,
            );
        }
    }

    /// Aviso si algún enlace registrado está roto (fuera de la pestaña Gestionar).
    fn health_banner(&mut self, ctx: &egui::Context) {
        let problems = self.manager.problems() as u64;
        if problems == 0 || self.tab == Tab::Manager {
            return;
        }
        egui::TopBottomPanel::top("health_alert").frame(ui::theme::bar_frame()).show(ctx, |ui| {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.colored_label(
                    YELLOW,
                    tr!(
                        "⚠ {} con problemas.",
                        "⚠ {} with problems.",
                        count(problems, t("enlace", "link"), t("enlaces", "links"))
                    ),
                );
                if ui.button(t("Ver en Gestionar", "Open Manage")).clicked() {
                    self.tab = Tab::Manager;
                }
            });
            ui.add_space(4.0);
        });
    }
}

fn start_revert(
    ctx: &egui::Context,
    journal: SharedJournal,
    id: u64,
) -> mpsc::Receiver<Result<(), String>> {
    let (tx, rx) = mpsc::channel();
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let result = mover::rollback_incomplete(&mut lock(&journal), id).map_err(|e| e.to_string());
        let _ = tx.send(result);
        ctx.request_repaint();
    });
    rx
}

impl PathShiftApp {
    /// Ctrl + / Ctrl − cambian el tamaño de la interfaz y Ctrl 0 vuelve a Normal.
    /// Cualquier cambio de tamaño (teclas, botones, deslizador) se guarda.
    fn zoom(&mut self, ctx: &egui::Context) {
        use egui::{Key, Modifiers};
        let step = ctx.input_mut(|i| {
            if i.consume_key(Modifiers::COMMAND, Key::Num0) {
                Some(None)
            } else if i.consume_key(Modifiers::COMMAND, Key::Plus) || i.consume_key(Modifiers::COMMAND, Key::Equals) {
                Some(Some(0.1))
            } else if i.consume_key(Modifiers::COMMAND, Key::Minus) {
                Some(Some(-0.1))
            } else {
                None
            }
        });
        if let Some(step) = step {
            let z = match step {
                None => ui::theme::SCALE_DEFAULT,
                Some(d) => ui::theme::clamp_scale(ctx.zoom_factor() + d),
            };
            ctx.set_zoom_factor(z);
        }
        let z = ctx.zoom_factor();
        if (z - self.settings.scale()).abs() > 0.001 {
            self.settings.set_scale(z);
        }
    }
}

impl eframe::App for PathShiftApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let lang = self.settings.get().lang();
        self.apply_lang(lang);
        self.zoom(ctx);
        // No dejar cerrar la ventana a mitad de una operación.
        if ctx.input(|i| i.viewport().close_requested()) && self.busy() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.close_blocked = true;
        }

        egui::TopBottomPanel::top("tabs")
            .frame(ui::theme::bar_frame())
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 22.0;
                    for (tab, label) in [
                        (Tab::CreateLink, t("🔗 Crear enlace", "🔗 Create link")),
                        (Tab::Manager, t("🗂 Gestionar", "🗂 Manage")),
                        (Tab::Settings, t("⚙ Configuración", "⚙ Settings")),
                    ] {
                        if ui::theme::tab(ui, self.tab == tab, label).clicked() {
                            self.tab = tab;
                        }
                    }
                    if self.settings.expert() {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.colored_label(YELLOW, t("⚡ Modo experto", "⚡ Expert mode"))
                                .on_hover_text(t(
                                    "Sin confirmaciones. Se cambia en Configuración.",
                                    "No confirmations. Change it in Settings.",
                                ));
                        });
                    }
                });
            });
        self.pending_banner(ctx);
        self.health_banner(ctx);
        self.folder_drop(ctx);

        let journal = self.journal.as_ref().ok();
        if self.settings.take_kind_changed() {
            self.create_link.set_default_kind(self.settings.get().default_kind);
        }
        let cfg = self.settings.get().clone();
        egui::CentralPanel::default()
            .frame(ui::theme::page_frame())
            .show(ctx, |ui| match self.tab {
                Tab::CreateLink => ui::create_link::show(ui, &mut self.create_link, journal, &cfg),
                Tab::Manager => ui::manager::show(ui, &mut self.manager, journal, &cfg),
                Tab::Settings => ui::settings::show(ui, &mut self.settings),
            });
    }
}
