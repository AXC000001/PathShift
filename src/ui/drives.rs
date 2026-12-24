//! El espacio de los discos, en filas o en una tira estrecha.

use std::sync::mpsc;
use std::time::{Duration, Instant};

use eframe::egui;

use super::move_visual::Change;
use super::theme;
use crate::core::preflight::SpaceForecast;
use crate::core::{human_bytes, volume::{self, Disk}};
use crate::tr;

/// Cada cuánto se vuelve a medir (solo si la ventana se está dibujando).
const REFRESH: Duration = Duration::from_secs(5);
/// Alto de cada disco en filas y en la tira.
pub const DISK_H: f32 = 64.0;

#[derive(Default)]
pub struct Disks {
    disks: Vec<Disk>,
    /// Medición en segundo plano: un disco dormido puede tardar en contestar.
    job: Option<mpsc::Receiver<Vec<Disk>>>,
    measured: Option<Instant>,
}

impl Disks {
    /// Vuelve a medir si toca. Se llama en cada fotograma.
    pub fn poll(&mut self, ctx: &egui::Context) {
        if let Some(rx) = &self.job {
            match rx.try_recv() {
                Ok(disks) => self.disks = disks,
                Err(mpsc::TryRecvError::Empty) => return,
                Err(mpsc::TryRecvError::Disconnected) => {}
            }
            self.job = None;
            self.measured = Some(Instant::now());
        }
        if self.measured.is_none_or(|m| m.elapsed() > REFRESH) {
            let (tx, rx) = mpsc::channel();
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                let _ = tx.send(volume::disks());
                ctx.request_repaint();
            });
            self.job = Some(rx);
        }
    }

    /// Para los tests: estos discos y ninguno más.
    #[cfg(test)]
    pub fn fixed(disks: Vec<Disk>) -> Self {
        Self { disks, job: None, measured: Some(Instant::now()) }
    }

    /// Última medición (vacía justo al abrir).
    pub fn list(&self) -> &[Disk] {
        &self.disks
    }
}

/// Una fila por disco. `forecast`: lo que cambiará el espacio según la última simulación.
pub fn rows(ui: &mut egui::Ui, disks: &[Disk], forecast: Option<&SpaceForecast>) {
    for d in disks {
        disk_row(ui, d, forecast);
    }
}

/// Los discos con la tarjeta cerrada, cada uno a la misma altura que abierta.
pub fn strip(ui: &mut egui::Ui, disks: &[Disk]) {
    for d in disks {
        let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), DISK_H), egui::Sense::hover());
        let font = egui::FontId::proportional(theme::SIZE_SMALL);
        let write = |y: f32, text: String, color| ui.painter().text(rect.center_top() + egui::vec2(0.0, y), egui::Align2::CENTER_CENTER, text, font.clone(), color);
        write(14.0, d.letter.clone(), theme::colors().text);
        write(48.0, format!("{:.0} %", d.used() * 100.0), theme::level(d.used()));
        let bar = egui::Rect::from_min_size(rect.min + egui::vec2(4.0, 28.0), egui::vec2(rect.width() - 8.0, 6.0));
        theme::inside(ui, bar, egui::Layout::top_down(egui::Align::Min), |ui| theme::meter(ui, &[(d.used(), theme::level(d.used()))]));
    }
}

fn disk_row(ui: &mut egui::Ui, d: &Disk, forecast: Option<&SpaceForecast>) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), DISK_H), egui::Sense::hover());
    let inside = rect.shrink2(egui::vec2(4.0, 4.0));
    let change = forecast.and_then(|f| {
        let leaves = (f.source_drive == d.letter).then_some(Change::Leaves(f.bytes));
        leaves.or_else(|| (f.dest_drive == d.letter).then_some(Change::Arrives(f.bytes)))
    });
    let used = d.used();
    theme::inside(ui, inside, egui::Layout::top_down(egui::Align::Min), |ui| {
        ui.spacing_mut().item_spacing.y = 4.0;
        ui.spacing_mut().interact_size.y = 20.0;
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(&d.letter).color(theme::colors().text));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let text = tr!("{:.0} % lleno", "{:.0} % full", used * 100.0);
                ui.label(egui::RichText::new(text).size(theme::SIZE_SMALL).color(theme::level(used)));
            });
        });
        super::move_visual::space_meter(ui, d, change);
        let (text, color) = match change {
            None => (tr!("{} libres", "{} free", human_bytes(d.free)), theme::colors().text_weak),
            // Corto: el menú es estrecho.
            Some(ch) => (format!("{} → {}", human_bytes(d.free), human_bytes(ch.after(d))), ch.color(d)),
        };
        theme::slide_quiet(ui, egui::RichText::new(text).size(theme::SIZE_SMALL).color(color));
    });
    ui.interact(rect, ui.id().with(&d.letter), egui::Sense::hover()).on_hover_ui(|ui| {
        ui.label(tr!(
            "{} {} libres de {}", "{} {} free of {}",
            d.letter,
            human_bytes(d.free),
            human_bytes(d.total)
        ));
        if let Some(ch) = change {
            theme::help(ui, &tr!("Después de mover: {} libres", "After moving: {} free", human_bytes(ch.after(d))));
        }
    });
}
