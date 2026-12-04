// En release no abrimos consola junto a la ventana.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod core;
mod ui;

use eframe::egui;

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("PathShift")
            .with_inner_size([900.0, 650.0])
            .with_min_inner_size([640.0, 480.0]),
        ..Default::default()
    };

    eframe::run_native(
        "PathShift",
        options,
        Box::new(|cc| Ok(Box::new(app::PathShiftApp::new(cc)))),
    )
}
