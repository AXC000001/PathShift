//! El Explorador de archivos.

use std::path::Path;

/// Abre el Explorador con `path` seleccionado (se ve el propio enlace, con su
/// flechita, dentro de su carpeta). No espera a que termine.
pub fn show(path: &Path) {
    use std::os::windows::process::CommandExt;
    // `raw_arg`: el Explorador quiere `/select,"ruta"` tal cual, con las comillas
    // solo alrededor de la ruta.
    let _ = std::process::Command::new("explorer")
        .raw_arg(format!("/select,\"{}\"", path.display()))
        .spawn();
}
