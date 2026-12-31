//! Las carpetas de Windows y las del usuario: cuáles no se tocan, dónde van los datos y los atajos de fábrica.

use std::path::{Path, PathBuf};

use crate::core::data_dir;
use crate::core::preflight::{is_inside, Options, Protected};
use crate::core::settings::Shortcut;

/// Carpeta de datos (`%LOCALAPPDATA%\PathShift`).
pub fn data_dir() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA").map(|p| PathBuf::from(p).join("PathShift"))
}

/// Las carpetas de OneDrive de este usuario.
pub fn cloud_folders() -> Vec<PathBuf> {
    ["OneDrive", "OneDriveConsumer", "OneDriveCommercial"].iter().filter_map(std::env::var_os).filter(|p| !p.is_empty()).map(PathBuf::from).collect()
}

/// Program Files (las tres variantes) y ProgramData.
pub fn program_roots() -> Vec<PathBuf> {
    ["ProgramFiles", "ProgramFiles(x86)", "ProgramW6432", "ProgramData"]
        .into_iter()
        .filter_map(|k| std::env::var_os(k).map(PathBuf::from))
        .collect()
}

/// Subcarpetas de Program Files / ProgramData que son parte de Windows: siempre
/// bloqueadas, aunque el modo experto permita carpetas de programas.
pub fn windows_component(p: &Path, roots: &[PathBuf]) -> Option<PathBuf> {
    roots.iter().find_map(|root| {
        if !is_inside(p, root) {
            return None;
        }
        // Primera carpeta por debajo de la raíz (is_inside ya compara sin mayúsculas).
        let first = p.components().nth(root.components().count())?;
        let name = first.as_os_str().to_string_lossy().to_lowercase();
        let system = name.starts_with("windows")
            || matches!(
                name.as_str(),
                "common files" | "microsoft" | "internet explorer" | "modifiablewindowsapps" | "packages"
            );
        system.then(|| root.join(first))
    })
}

pub fn protected_paths(opts: Options) -> Vec<Protected> {
    let env = |k: &str| std::env::var_os(k).map(PathBuf::from);
    let mut list = Vec::new();
    if let Some(path) = env("SystemRoot") {
        list.push(Protected { path, tree: true });
    }
    // Modo experto: se permiten subcarpetas de programas, pero nunca la raíz.
    for path in program_roots() {
        list.push(Protected {
            path,
            tree: !opts.allow_program_dirs,
        });
    }
    for k in ["USERPROFILE", "APPDATA", "LOCALAPPDATA", "TEMP"] {
        if let Some(path) = env(k) {
            list.push(Protected { path, tree: false });
        }
    }
    if let Some(local) = env("LOCALAPPDATA") {
        if let Some(appdata) = local.parent() {
            list.push(Protected {
                path: appdata.to_path_buf(),
                tree: false,
            });
            list.push(Protected {
                path: appdata.join("LocalLow"),
                tree: false,
            });
        }
        // Apps de la Microsoft Store: no toleran enlaces.
        list.push(Protected {
            path: local.join("Packages"),
            tree: true,
        });
        list.push(Protected {
            path: local.join("PathShift"),
            tree: true,
        });
    }
    // La carpeta de datos de PathShift, esté donde esté.
    if let Ok(path) = data_dir::current() {
        list.push(Protected { path, tree: true });
    }
    list
}

/// Atajos de fábrica: las dos carpetas de AppData.
pub fn shortcuts() -> Vec<Shortcut> {
    [("Roaming", "APPDATA"), ("Local", "LOCALAPPDATA")]
        .iter()
        .filter_map(|(name, var)| Some(Shortcut { name: (*name).to_owned(), path: std::env::var_os(var)?.into() }))
        .collect()
}
