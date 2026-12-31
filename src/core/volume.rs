//! Identificar discos (volúmenes) aunque cambien de letra.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

pub use super::sys::disks::{disks, is_here, mounted, volume_of};
pub use super::sys::paths::{drive_name, drive_root, strip_root};

/// Identidad de un volumen: el nº de serie no cambia al cambiar la letra o el nombre.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct VolumeId {
    pub serial: u32,
    pub label: String,
    /// Dónde estaba conectado. En Windows no se guarda: la ruta ya lleva la letra.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root: Option<PathBuf>,
}

/// ¿Está conectado ese disco donde estaba, y no otro en su lugar?
pub fn is_connected(path: &Path, disk: &VolumeId) -> bool {
    is_here(path, Some(disk)) && volume_of(path).is_some_and(|now| now.serial == disk.serial)
}

/// Espacio de un disco, para el menú lateral.
#[derive(Clone, Debug, PartialEq)]
pub struct Disk {
    /// `C:` o `/mnt/datos`: el que contesta `drive_label` para lo que hay en él.
    pub label: String,
    /// Su primera carpeta: `C:\` o `/mnt/datos`.
    pub root: PathBuf,
    /// Se puede guardar ahí sin ser administrador.
    pub open: bool,
    pub free: u64,
    pub total: u64,
}

impl Disk {
    /// Como se le enseña al usuario: `C:`, `datos`, «Sistema»…
    pub fn name(&self) -> String {
        drive_name(&self.label)
    }

    /// Parte ocupada, de 0.0 a 1.0.
    pub fn used(&self) -> f32 {
        if self.total == 0 { 0.0 } else { self.total.saturating_sub(self.free) as f32 / self.total as f32 }
    }
}
