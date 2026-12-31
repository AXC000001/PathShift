//! El clic derecho del gestor de archivos: en Linux cada escritorio tiene el suyo, y no se ofrece.

use std::io;

pub const OFFERED: bool = false;

pub fn is_on() -> bool {
    false
}

pub fn turn_on() -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

pub fn turn_off() -> io::Result<()> {
    Ok(())
}

pub fn refresh() {}
