pub mod create_link;
mod find_links;
mod folder_list;
mod guide;
pub mod help;
mod help_texts;
mod link_groups;
pub mod settings;
pub mod manager;
pub mod shortcuts;
pub mod motion;
mod move_link;
mod move_visual;
mod rate;
pub mod popup;
pub mod dock;
mod drives;
mod stepper;
pub mod taskbar;
pub mod theme;
pub mod tray;
mod unblock;
mod unseen;
pub mod window_bar;

pub use move_link::ToLinks;

use eframe::egui::Color32;

// Colores de estado (alias cortos de los del tema).
pub fn green() -> Color32 {
    theme::colors().ok
}
pub fn yellow() -> Color32 {
    theme::colors().warn
}
pub fn red() -> Color32 {
    theme::colors().error
}

use std::path::Path;

use crate::core::i18n::t;

/// Abre el Explorador con `path` seleccionado (se ve el propio enlace, con su
/// flechita, dentro de su carpeta). No espera a que termine.
pub(crate) fn show_in_explorer(path: &Path) {
    use std::os::windows::process::CommandExt;
    // `raw_arg`: el Explorador quiere `/select,"ruta"` tal cual, con las comillas
    // solo alrededor de la ruta.
    let _ = std::process::Command::new("explorer")
        .raw_arg(format!("/select,\"{}\"", path.display()))
        .spawn();
}

/// Texto de «Abrir en el Explorador» (compartido por las tarjetas de Gestionar).
pub(crate) fn explorer_hint() -> &'static str {
    t("Abre el Explorador con esta carpeta seleccionada.", "Opens File Explorer with this folder selected.")
}
