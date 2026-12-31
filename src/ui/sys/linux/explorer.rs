//! El gestor de archivos.

use std::path::Path;
use std::process::{Command, Stdio};

/// Abre la carpeta donde está `path`. No espera a que termine.
pub fn show(path: &Path) {
    let opened = Command::new("xdg-open").arg(path.parent().unwrap_or(path)).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
    if let Ok(mut child) = opened {
        // Alguien tiene que recogerlo al acabar, o se quedaría en la lista de procesos.
        std::thread::spawn(move || child.wait());
    }
}
