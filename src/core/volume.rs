//! Identificar discos (volúmenes) aunque cambien de letra.

use serde::{Deserialize, Serialize};

pub use super::sys::disks::{disks, mounted, volume_of};
pub use super::sys::paths::{drive_root, strip_root};

/// Identidad de un volumen: el nº de serie no cambia al cambiar la letra o el nombre.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct VolumeId {
    pub serial: u32,
    pub label: String,
}

/// Espacio de un disco, para el menú lateral.
#[derive(Clone, Debug, PartialEq)]
pub struct Disk {
    /// `C:`
    pub letter: String,
    pub free: u64,
    pub total: u64,
}

impl Disk {
    /// Parte ocupada, de 0.0 a 1.0.
    pub fn used(&self) -> f32 {
        if self.total == 0 { 0.0 } else { self.total.saturating_sub(self.free) as f32 / self.total as f32 }
    }
}
