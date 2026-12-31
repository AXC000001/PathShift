//! El motor. No sabe nada de la interfaz; lo que cambia de un sistema a otro está en `sys`.

pub mod alert;
pub mod batch;
pub mod busy;
pub mod clipboard;
pub mod copier;
pub mod data_dir;
pub mod detector;
pub mod durable;
pub mod effects;
pub mod health;
pub mod i18n;
pub mod instance;
pub mod interface;
pub mod journal;
pub mod keys;
pub mod mover;
pub mod place;
pub mod preflight;
pub mod program;
pub mod report;
pub mod safe_fs;
pub mod scan;
pub mod settings;
pub mod symlink;
pub mod sys;
pub mod update;
pub mod volume;

pub use sys::{awake, elevate, power, shell_menu};

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::tr;
use i18n::t;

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
            LinkKind::Symlink => "Symlink",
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

    /// Para qué sirve, en pocas palabras.
    pub fn summary(self) -> &'static str {
        use i18n::t;
        match self {
            LinkKind::Symlink => t("Flexible; puede pedir permiso", "Flexible; may need permission"),
            LinkKind::Junction => t("La recomendada para carpetas", "Recommended for folders"),
            LinkKind::Hardlink => t("Solo archivos del mismo disco", "Only files on the same drive"),
        }
    }

    pub fn tooltip(self) -> &'static str {
        use i18n::t;
        match self {
            LinkKind::Symlink => t(
                "Enlace simbólico: funciona con archivos y carpetas, incluso en otro disco.\n\
                 Requiere el Modo de desarrollador o abrir PathShift como administrador.",
                "Symbolic link: works with files and folders, even on another drive.\n\
                 Needs Developer Mode or running PathShift as administrator.",
            ),
            LinkKind::Junction => t(
                "Junction: solo carpetas, puede apuntar a otro disco local.\n\
                 No requiere permisos especiales.",
                "Junction: folders only, can point to another local drive.\n\
                 Needs no special permissions.",
            ),
            LinkKind::Hardlink => t(
                "Hardlink: solo archivos y en el mismo disco.\n\
                 No requiere permisos especiales.",
                "Hardlink: files only and on the same drive.\n\
                 Needs no special permissions.",
            ),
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
            LinkError::LinkExists(p) => {
                f.write_str(&tr!("ya existe algo en {}", "something already exists at {}", p.display()))
            }
            LinkError::LinkParentMissing(p) => {
                f.write_str(&tr!("la carpeta padre {} no existe", "the parent folder {} does not exist", p.display()))
            }
            LinkError::TargetMissing(p) => {
                f.write_str(&tr!("el destino {} no existe", "the target {} does not exist", p.display()))
            }
            LinkError::TargetNotDir(p) => {
                f.write_str(&tr!("el destino {} no es una carpeta", "the target {} is not a folder", p.display()))
            }
            LinkError::PrivilegeNotHeld => f.write_str(t(
                "Se requiere Developer Mode (o ejecutar como administrador) para crear symlinks",
                "Creating symlinks needs Developer Mode (or running as administrator)",
            )),
            LinkError::NotImplemented(k) => {
                f.write_str(&tr!("{} todavía no está implementado", "{} is not implemented yet", k.label()))
            }
            LinkError::VerifyFailed(e) => {
                f.write_str(&tr!(
                    "el enlace se creó pero no se pudo leer a través de él ({e}); se eliminó",
                    "the link was created but could not be read through ({e}); it was removed"
                ))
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
