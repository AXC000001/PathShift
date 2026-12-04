pub mod create_link;
mod find_links;
pub mod settings;
pub mod manager;
mod move_link;

use eframe::egui::Color32;

pub const GREEN: Color32 = Color32::from_rgb(110, 200, 120);
pub const YELLOW: Color32 = Color32::from_rgb(230, 190, 80);
pub const RED: Color32 = Color32::from_rgb(230, 100, 100);
