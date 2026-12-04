use eframe::egui;

use crate::ui;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    CreateLink,
    Analyzer,
    Manager,
    Settings,
}

pub struct PathShiftApp {
    tab: Tab,
    create_link: ui::create_link::CreateLinkState,
}

impl PathShiftApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        cc.egui_ctx.set_theme(egui::Theme::Dark);
        Self {
            tab: Tab::CreateLink,
            create_link: Default::default(),
        }
    }
}

impl eframe::App for PathShiftApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        egui::TopBottomPanel::top("tabs").show(ctx, |ui| {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.tab, Tab::CreateLink, "🔗 Crear enlace");
                ui.selectable_value(&mut self.tab, Tab::Analyzer, "📊 Analizar");
                ui.selectable_value(&mut self.tab, Tab::Manager, "🗂 Gestionar");
                ui.selectable_value(&mut self.tab, Tab::Settings, "⚙ Configuración");
            });
            ui.add_space(4.0);
        });

        egui::CentralPanel::default().show(ctx, |ui| match self.tab {
            Tab::CreateLink => ui::create_link::show(ui, &mut self.create_link),
            Tab::Analyzer => placeholder(ui, "Analizar"),
            Tab::Manager => placeholder(ui, "Gestionar"),
            Tab::Settings => placeholder(ui, "Configuración"),
        });
    }
}

fn placeholder(ui: &mut egui::Ui, title: &str) {
    ui.heading(title);
    ui.add_space(8.0);
    ui.weak("Próximamente.");
}
