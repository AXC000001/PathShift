// En release no abrimos consola junto a la ventana.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod core;
mod ui;

use std::path::{Path, PathBuf};

use eframe::egui;

use crate::core::{alert, elevate, i18n};
use crate::core::instance::{self, Instance};
use crate::core::settings::{Settings, WindowPlace};

fn main() -> eframe::Result {
    // Desde el principio: si algo falla antes de haber ventana, hay que poder decirlo.
    let settings = Settings::default_path().map(|p| Settings::load(&p)).unwrap_or_default();
    i18n::set(settings.lang());
    alert::on_crash();
    // Carpeta que llega del clic derecho del Explorador.
    let folder = std::env::args_os().nth(1).map(PathBuf::from);
    // O se abre como administrador para seguir con lo de la otra ventana, que se está cerrando.
    let take_over = folder.as_deref() == Some(Path::new(elevate::TAKE_OVER));
    let folder = folder.filter(|_| !take_over);
    let data_dir = instance::data_dir();
    // Se conserva hasta cerrar: mientras exista, no se abre otra ventana.
    let _lock = match data_dir.as_deref().map(if take_over { instance::take_over } else { instance::acquire }) {
        Some(Instance::AlreadyOpen) => {
            if let Some(dir) = &data_dir {
                // SAFETY: sin punteros; deja que la ventana abierta se ponga delante.
                unsafe {
                    use windows_sys::Win32::UI::WindowsAndMessaging::{AllowSetForegroundWindow, ASFW_ANY};
                    AllowSetForegroundWindow(ASFW_ANY);
                }
                let _ = instance::ask_open(dir, folder.as_deref());
            }
            return Ok(());
        }
        first => first,
    };

    let mut viewport = egui::ViewportBuilder::default()
        .with_title("PathShift")
        .with_inner_size([1000.0, 680.0])
        .with_min_inner_size([760.0, 480.0]);
    // Icono de la ventana y la barra de tareas (el del .exe lo pone build.rs).
    if let Ok(icon) = eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon.png")) {
        viewport = viewport.with_icon(icon);
    }
    if let Some(place) = settings.window {
        viewport = viewport.with_inner_size(place.size).with_maximized(place.maximized);
        if on_a_monitor(&place) {
            viewport = viewport.with_position(place.pos);
        }
    }
    let options = eframe::NativeOptions { viewport, ..Default::default() };

    eframe::run_native(
        "PathShift",
        options,
        Box::new(|cc| Ok(Box::new(app::PathShiftApp::new(cc, folder, data_dir)))),
    )
    .inspect_err(|e| alert::no_window(&e.to_string()))
}

/// RTSS (el de MSI Afterburner) mira esta marca y no se mete en la ventana: su límite de FPS, puesto para los juegos,
/// frenaba también las animaciones. `build.rs` la deja a la vista en el .exe.
#[cfg(windows)]
#[no_mangle]
#[used]
#[allow(non_upper_case_globals)]
pub static RTSSHooksCompatibility: u32 = 0;

/// ¿Sigue conectado el monitor donde estaba la barra de título? Si no, la ventana
/// se abriría donde no se ve.
fn on_a_monitor(place: &WindowPlace) -> bool {
    use windows_sys::Win32::Foundation::POINT;
    use windows_sys::Win32::Graphics::Gdi::{MonitorFromPoint, MONITOR_DEFAULTTONULL};
    let [x, y] = place.title_px;
    // SAFETY: se pasa por valor; solo consulta.
    !unsafe { MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONULL) }.is_null()
}
