//! El espacio de los discos: en lista, en cuadrícula o en la tira de la tarjeta cerrada.

use std::sync::mpsc;
use std::time::{Duration, Instant};

use eframe::egui;

use super::move_visual::Change;
use super::shortcuts::columns;
use super::theme;
use crate::core::preflight::SpaceForecast;
use crate::core::{human_bytes, volume::{self, Disk}};
use crate::tr;

/// Cada cuánto se vuelve a medir (solo si la ventana se está dibujando).
const REFRESH: Duration = Duration::from_secs(5);
/// Alto de cada disco en lista y de cada fila de la cuadrícula.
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

/// Cómo se dibujan.
#[derive(Debug, Clone, Copy)]
pub enum Look {
    Rows,
    Grid,
    /// La tarjeta cerrada, con el alto de cada disco.
    Strip(f32),
}

/// `forecast`: lo que cambiará el espacio con cada carpeta, según la última revisión.
pub fn show(ui: &mut egui::Ui, disks: &[Disk], forecast: &[SpaceForecast], look: Look) {
    match look {
        Look::Rows => disks.iter().for_each(|d| disk_row(ui, d, change(d, forecast))),
        Look::Strip(height) => disks.iter().for_each(|d| narrow(ui, d, height)),
        Look::Grid => {
            let width = ui.available_width();
            let columns = columns(width);
            let cell = egui::vec2(width / columns as f32, DISK_H);
            for row in disks.chunks(columns) {
                let (_, rect) = ui.allocate_space(egui::vec2(width, DISK_H));
                for (i, d) in row.iter().enumerate() {
                    let at = rect.min + egui::vec2(i as f32 * cell.x, 0.0);
                    tile(ui, egui::Rect::from_min_size(at, cell), d, change(d, forecast));
                }
            }
        }
    }
}

/// Lo que llega menos lo que se va.
fn change(d: &Disk, forecast: &[SpaceForecast]) -> Option<Change> {
    let sum = |drive: fn(&SpaceForecast) -> &String| forecast.iter().filter(|f| *drive(f) == d.label).map(|f| f.bytes).sum::<u64>();
    let (leaves, arrives) = (sum(|f| &f.source_drive), sum(|f| &f.dest_drive));
    match arrives.cmp(&leaves) {
        std::cmp::Ordering::Greater => Some(Change::Arrives(arrives - leaves)),
        std::cmp::Ordering::Less => Some(Change::Leaves(leaves - arrives)),
        std::cmp::Ordering::Equal => None,
    }
}

fn write(ui: &egui::Ui, at: egui::Pos2, text: String, color: egui::Color32) {
    ui.painter().text(at, egui::Align2::CENTER_CENTER, text, egui::FontId::proportional(theme::SIZE_SMALL), color);
}

/// Con la tarjeta cerrada: letra, barra y, si cabe, lo lleno que está.
fn narrow(ui: &mut egui::Ui, d: &Disk, height: f32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), height), egui::Sense::hover());
    let at = |y: f32| rect.center_top() + egui::vec2(0.0, y);
    let full = height >= 60.0;
    write(ui, at(if full { 14.0 } else { 7.0 }), super::shortcuts::letters(&d.name()), theme::colors().text);
    let (bar, thick) = if full { (28.0, 6.0) } else { (16.5, 2.5) };
    if full {
        write(ui, at(48.0), format!("{:.0} %", d.used() * 100.0), theme::level(d.used()));
    }
    let bar = egui::Rect::from_min_size(rect.min + egui::vec2(4.0, bar), egui::vec2(rect.width() - 8.0, thick));
    theme::meter_in(ui, bar, &[(d.used(), theme::level(d.used()))]);
}

/// Casilla de la cuadrícula: letra, lo lleno que está y su barra.
fn tile(ui: &mut egui::Ui, rect: egui::Rect, d: &Disk, change: Option<Change>) {
    let at = |y: f32| rect.center_top() + egui::vec2(0.0, y);
    centered_name(ui, at(14.0), rect.width() - 8.0, d.name());
    write(ui, at(34.0), format!("{:.0} %", d.used() * 100.0), theme::level(d.used()));
    let bar = egui::Rect::from_min_size(rect.min + egui::vec2(8.0, 48.0), egui::vec2(rect.width() - 16.0, 6.0));
    theme::inside(ui, bar, egui::Layout::top_down(egui::Align::Min), |ui| super::move_visual::space_meter(ui, d, change));
    help(ui, rect, d, change);
}

/// El nombre del disco. Si no cabe, se corta y se desliza bajo el mouse.
fn centered_name(ui: &mut egui::Ui, center: egui::Pos2, width: f32, name: String) {
    let whole = ui.painter().layout_no_wrap(name.clone(), egui::FontId::proportional(theme::SIZE_BODY), theme::colors().text);
    if whole.size().x <= width {
        ui.painter().galley(center - whole.size() / 2.0, whole, theme::colors().text);
    } else {
        let room = egui::Rect::from_center_size(center, egui::vec2(width, whole.size().y));
        theme::inside(ui, room, egui::Layout::left_to_right(egui::Align::Center), |ui| theme::slide_quiet(ui, name));
    }
}

/// Al pasar el ratón: los números completos.
fn help(ui: &egui::Ui, rect: egui::Rect, d: &Disk, change: Option<Change>) {
    ui.interact(rect, ui.id().with(&d.label), egui::Sense::hover()).on_hover_ui(|ui| {
        ui.label(tr!(
            "{} {} libres de {}", "{} {} free of {}",
            d.label,
            human_bytes(d.free),
            human_bytes(d.total)
        ));
        if let Some(ch) = change {
            theme::help(ui, &tr!("Después de mover: {} libres", "After moving: {} free", human_bytes(ch.after(d))));
        }
    });
}

fn disk_row(ui: &mut egui::Ui, d: &Disk, change: Option<Change>) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), DISK_H), egui::Sense::hover());
    let inside = rect.shrink2(egui::vec2(4.0, 4.0));
    let used = d.used();
    theme::inside(ui, inside, egui::Layout::top_down(egui::Align::Min), |ui| {
        ui.spacing_mut().item_spacing.y = 4.0;
        ui.spacing_mut().interact_size.y = 20.0;
        ui.horizontal(|ui| {
            // Lo que deja «100 % lleno», a la derecha.
            const FULL_W: f32 = 80.0;
            ui.scope(|ui| {
                ui.set_max_width(ui.available_width() - FULL_W);
                theme::slide_quiet(ui, egui::RichText::new(d.name()).color(theme::colors().text));
            });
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
    help(ui, rect, d, change);
}
