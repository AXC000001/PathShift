pub mod copier;
pub mod detector;
pub mod health;
pub mod journal;
pub mod mover;
pub mod preflight;
pub mod safe_fs;
pub mod scan;
pub mod settings;
pub mod symlink;
pub mod volume;

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Código de Windows ERROR_PRIVILEGE_NOT_HELD (falta Developer Mode o admin).
const ERROR_PRIVILEGE_NOT_HELD: i32 = 1314;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub enum LinkKind {
    #[default]
    Symlink,
    Junction,
    Hardlink,
}

impl LinkKind {
    pub const ALL: [LinkKind; 3] = [LinkKind::Symlink, LinkKind::Junction, LinkKind::Hardlink];

    pub fn label(self) -> &'static str {
        match self {
            LinkKind::Symlink => "⭐ Symlink",
            LinkKind::Junction => "Junction",
            LinkKind::Hardlink => "Hardlink",
        }
    }

    /// Nombre en minúsculas, sin icono, para usar dentro de frases.
    pub fn name(self) -> &'static str {
        match self {
            LinkKind::Symlink => "symlink",
            LinkKind::Junction => "junction",
            LinkKind::Hardlink => "hardlink",
        }
    }

    pub fn tooltip(self) -> &'static str {
        match self {
            LinkKind::Symlink => {
                "Enlace simbólico: funciona con archivos y carpetas, incluso en otro disco.\n\
                 Requiere Developer Mode activo o ejecutar como administrador."
            }
            LinkKind::Junction => {
                "Junction: solo carpetas, puede apuntar a otro disco local.\n\
                 No requiere permisos especiales."
            }
            LinkKind::Hardlink => {
                "Hardlink: solo archivos y en el mismo disco.\n\
                 No requiere permisos especiales."
            }
        }
    }
}

#[derive(Debug)]
pub enum LinkError {
    LinkExists(PathBuf),
    LinkParentMissing(PathBuf),
    TargetMissing(PathBuf),
    TargetNotDir(PathBuf),
    PrivilegeNotHeld,
    NotImplemented(LinkKind),
    VerifyFailed(io::Error),
    Io(io::Error),
}

impl fmt::Display for LinkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LinkError::LinkExists(p) => write!(f, "ya existe algo en {}", p.display()),
            LinkError::LinkParentMissing(p) => {
                write!(f, "la carpeta padre {} no existe", p.display())
            }
            LinkError::TargetMissing(p) => write!(f, "el destino {} no existe", p.display()),
            LinkError::TargetNotDir(p) => {
                write!(f, "el destino {} no es una carpeta", p.display())
            }
            LinkError::PrivilegeNotHeld => write!(
                f,
                "Se requiere Developer Mode (o ejecutar como administrador) para crear symlinks"
            ),
            LinkError::NotImplemented(k) => write!(f, "{} todavía no está implementado", k.label()),
            LinkError::VerifyFailed(e) => {
                write!(f, "el enlace se creó pero no se pudo leer a través de él ({e}); se eliminó")
            }
            LinkError::Io(e) => write!(f, "{e}"),
        }
    }
}

impl From<io::Error> for LinkError {
    fn from(e: io::Error) -> Self {
        if e.raw_os_error() == Some(ERROR_PRIVILEGE_NOT_HELD) {
            LinkError::PrivilegeNotHeld
        } else {
            LinkError::Io(e)
        }
    }
}

/// Tamaño legible: 1536 -> "1.5 KB".
pub fn human_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

/// "1 archivo", "3 archivos".
pub fn count(n: u64, singular: &str, plural: &str) -> String {
    if n == 1 {
        format!("1 {singular}")
    } else {
        format!("{n} {plural}")
    }
}

/// Crea un enlace en `link` apuntando a `target` (que ya debe existir).
pub fn create_link(kind: LinkKind, link: &Path, target: &Path) -> Result<(), LinkError> {
    match kind {
        LinkKind::Symlink => symlink::create_dir_symlink(link, target),
        other => Err(LinkError::NotImplemented(other)),
    }
}
