//! Las piezas de Linux.

pub mod alert;
pub mod awake;
pub mod causes;
pub mod clipboard;
pub mod copy;
pub mod desktop;
pub mod disks;
pub mod elevate;
pub mod files;
pub mod in_use;
pub mod links;
mod mounts;
pub mod paths;
pub mod places;
pub mod power;
pub mod processes;
pub mod shell_menu;
pub mod tools;

use std::io;

use crate::core::i18n::t;

/// ¿Ya sabe mover carpetas en este sistema? Aún no: faltan copiar, ver qué está en uso y la Papelera (etapa 4 de
/// `docs/linux.md`). Hasta entonces la revisión previa bloquea siempre.
pub const MOVES: bool = false;

/// Lo que aún no está hecho aquí. Falla sin tocar nada.
pub(in crate::core) fn not_yet() -> io::Error {
    io::Error::new(io::ErrorKind::Unsupported, t("PathShift todavía no sabe hacer esto en Linux", "PathShift cannot do this on Linux yet"))
}
