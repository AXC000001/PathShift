//! Abrir PathShift como administrador: en Linux no se ofrece.

use std::io;

pub fn possible() -> bool {
    false
}

pub fn window_in_use() -> isize {
    0
}

pub fn open_again(_over: isize) -> io::Result<bool> {
    Err(io::ErrorKind::Unsupported.into())
}
