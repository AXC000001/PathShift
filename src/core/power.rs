//! Apagar la PC al terminar una copia larga. Solo si el usuario lo pidió para esa copia.

use std::io;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::Command;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Apaga como el menú Inicio: sin forzar, así que un programa con algo sin guardar puede pararlo.
/// (Con una espera mayor que cero, `shutdown` cerraría todo a la fuerza.)
pub fn off() -> io::Result<()> {
    let root = std::env::var_os("SystemRoot").ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
    // El de Windows, por su ruta completa.
    let done = Command::new(Path::new(&root).join(r"System32\shutdown.exe"))
        .args(["/s", "/t", "0"])
        .creation_flags(CREATE_NO_WINDOW)
        .status()?;
    if done.success() { Ok(()) } else { Err(io::Error::from_raw_os_error(done.code().unwrap_or(1))) }
}
