//! La batería, y apagar la PC al terminar una copia larga. Falta (etapa 4).

use std::io;

use super::not_yet;

pub fn off() -> io::Result<()> {
    Err(not_yet())
}

/// Lo que queda de batería, en %, si la PC no está enchufada.
pub fn battery() -> Option<u8> {
    None
}
