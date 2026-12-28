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
pub mod popup;
pub mod dock;
mod drives;
mod stepper;
pub mod taskbar;
pub mod theme;
mod unblock;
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
use std::time::Duration;

use crate::core::human_bytes;
use crate::core::i18n::t;
use crate::tr;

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

/// « · 85.3 MB/s · quedan ~2 min» para las barras de copia. Vacío durante los
/// primeros segundos, cuando la velocidad todavía no es fiable.
pub(crate) fn rate_text(copied: u64, total: u64, elapsed: Duration) -> String {
    let secs = elapsed.as_secs_f64();
    if secs < 2.0 || copied == 0 {
        return String::new();
    }
    let speed = copied as f64 / secs;
    let left = (total.saturating_sub(copied) as f64 / speed).ceil() as u64;
    tr!(
        " · {}/s · quedan {}", " · {}/s · {} left",
        human_bytes(speed as u64),
        human_duration(left)
    )
}

/// «~45 s», «~3 min», «~1 h 20 min» (redondeando hacia arriba).
fn human_duration(secs: u64) -> String {
    if secs < 60 {
        format!("~{} s", secs.max(1))
    } else if secs < 3600 {
        format!("~{} min", secs.div_ceil(60))
    } else {
        let mins = secs.div_ceil(60);
        format!("~{} h {} min", mins / 60, mins % 60)
    }
}

/// Texto de «Abrir en el Explorador» (compartido por las tarjetas de Gestionar).
pub(crate) fn explorer_hint() -> &'static str {
    t("Abre el Explorador con esta carpeta seleccionada.", "Opens File Explorer with this folder selected.")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rate_waits_a_moment_then_estimates_time_left() {
        assert_eq!(rate_text(500, 1000, Duration::from_secs(1)), "");
        assert_eq!(rate_text(0, 1000, Duration::from_secs(5)), "");
        // 100 MB en 10 s = 10 MB/s; quedan 900 MB = 90 s = ~2 min.
        let mb = 1024 * 1024;
        assert_eq!(
            rate_text(100 * mb, 1000 * mb, Duration::from_secs(10)),
            " · 10.0 MB/s · quedan ~2 min"
        );
        assert_eq!(human_duration(0), "~1 s");
        assert_eq!(human_duration(59), "~59 s");
        assert_eq!(human_duration(61), "~2 min");
        assert_eq!(human_duration(3600), "~1 h 0 min");
        assert_eq!(human_duration(4801), "~1 h 21 min");
    }
}
