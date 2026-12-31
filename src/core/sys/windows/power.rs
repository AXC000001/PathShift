//! La batería, y apagar la PC al terminar una copia larga. Lo segundo, solo si el usuario lo pidió para esa copia.

use std::io;

use windows_sys::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};

use super::tools;

/// Apaga como el menú Inicio: sin forzar, así que un programa con algo sin guardar puede pararlo.
/// (Con una espera mayor que cero, `shutdown` cerraría todo a la fuerza.)
pub fn off() -> io::Result<()> {
    let mut shutdown = tools::shutdown().ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
    let done = shutdown.args(["/s", "/t", "0"]).status()?;
    if done.success() { Ok(()) } else { Err(io::Error::from_raw_os_error(done.code().unwrap_or(1))) }
}

/// Lo que queda de batería, en %, si la PC no está enchufada.
pub fn battery() -> Option<u8> {
    let mut now = SYSTEM_POWER_STATUS::default();
    // SAFETY: estructura de salida válida durante la llamada.
    let ok = unsafe { GetSystemPowerStatus(&mut now) } != 0;
    // 255: no se sabe.
    (ok && now.ACLineStatus == 0 && now.BatteryLifePercent <= 100).then_some(now.BatteryLifePercent)
}
