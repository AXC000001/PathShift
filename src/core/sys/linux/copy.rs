//! Copiar un archivo con todo lo que lleva. Falta (etapa 4).

use std::io;
use std::path::Path;
use std::sync::atomic::AtomicU64;

use super::not_yet;
use crate::core::copier::Cancel;

pub fn copy_file(_from: &Path, _to: &Path, _copied_bytes: &AtomicU64, _cancel: &Cancel) -> io::Result<u64> {
    Err(not_yet())
}
