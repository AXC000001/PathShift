//! Cerrar PathShift del todo, aunque cerrar la ventana lo deje junto al reloj (`sys::tray`).

use eframe::egui;

/// Cierra PathShift del todo, aunque al cerrar la ventana vaya a la bandeja.
pub fn quit(ctx: &egui::Context) {
    ctx.data_mut(|d| d.insert_temp(quit_id(), true));
    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
}

/// Se pidió cerrarlo del todo. Solo cuenta para este intento.
pub fn quitting(ctx: &egui::Context) -> bool {
    ctx.data_mut(|d| d.remove_temp::<bool>(quit_id())).is_some()
}

fn quit_id() -> egui::Id {
    egui::Id::new("quit")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quitting_counts_once() {
        let ctx = egui::Context::default();
        assert!(!quitting(&ctx));
        quit(&ctx);
        assert!(quitting(&ctx) && !quitting(&ctx));
    }
}
