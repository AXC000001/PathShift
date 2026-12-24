//! Detección de capacidades del sistema.

use std::fs;
use std::sync::atomic::{AtomicU8, Ordering};

use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD};

use super::safe_fs;

const UNKNOWN: u8 = 0;
const YES: u8 = 1;
const NO: u8 = 2;
static SYMLINKS: AtomicU8 = AtomicU8::new(UNKNOWN);

/// ¿Puede este proceso crear symlinks? (Developer Mode activo o administrador.)
///
/// Se comprueba creando un symlink de prueba en %TEMP%; el resultado se guarda
/// hasta que se llame a `recheck_symlinks`.
pub fn can_create_symlinks() -> bool {
    match SYMLINKS.load(Ordering::Relaxed) {
        UNKNOWN => recheck_symlinks(),
        v => v == YES,
    }
}

/// Vuelve a probar (p. ej. después de activar el Modo de desarrollador).
pub fn recheck_symlinks() -> bool {
    let ok = probe_symlink();
    SYMLINKS.store(if ok { YES } else { NO }, Ordering::Relaxed);
    ok
}

fn probe_symlink() -> bool {
    let base = std::env::temp_dir().join(format!("pathshift-probe-{}", std::process::id()));
    let target = base.join("destino");
    let link = base.join("enlace");
    if fs::create_dir_all(&target).is_err() {
        return false;
    }
    let ok = std::os::windows::fs::symlink_dir(&target, &link).is_ok();
    if ok {
        let _ = safe_fs::remove_link(&link);
    }
    let _ = safe_fs::remove_empty_dir(&target);
    let _ = safe_fs::remove_empty_dir(&base);
    ok
}

/// ¿Está activo el Modo de desarrollador de Windows?
/// (`HKLM\...\AppModelUnlock\AllowDevelopmentWithoutDevLicense` = 1)
pub fn developer_mode() -> bool {
    let key = r"SOFTWARE\Microsoft\Windows\CurrentVersion\AppModelUnlock";
    registry_u32(HKEY_LOCAL_MACHINE, key, "AllowDevelopmentWithoutDevLicense") == Some(1)
}

/// ¿Tiene Windows las aplicaciones en modo claro? (Si no se sabe, no.)
pub fn windows_is_light() -> bool {
    let key = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";
    registry_u32(HKEY_CURRENT_USER, key, "AppsUseLightTheme") == Some(1)
}

/// Lee un número del registro de Windows (solo lectura).
fn registry_u32(root: HKEY, key: &str, value: &str) -> Option<u32> {
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (key, value) = (wide(key), wide(value));
    let mut data: u32 = 0;
    let mut size = std::mem::size_of::<u32>() as u32;
    // SAFETY: cadenas terminadas en 0 y búfer de 4 bytes válidos durante la llamada.
    let rc = unsafe {
        RegGetValueW(
            root,
            key.as_ptr(),
            value.as_ptr(),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            (&raw mut data).cast(),
            &mut size,
        )
    };
    (rc == 0).then_some(data)
}

/// ¿Se está ejecutando PathShift como administrador?
pub fn is_admin() -> bool {
    // SAFETY: sin parámetros; solo consulta el token del proceso.
    unsafe { windows_sys::Win32::UI::Shell::IsUserAnAdmin() != 0 }
}

/// Abre la página de Windows donde se activa el Modo de desarrollador.
pub fn open_developer_settings() -> std::io::Result<()> {
    std::process::Command::new("explorer")
        .arg("ms-settings:developers")
        .spawn()
        .map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn probes_are_consistent() {
        // Si hay Modo de desarrollador o somos admin, los symlinks deben funcionar.
        let can = recheck_symlinks();
        if developer_mode() || is_admin() {
            assert!(can);
        }
        assert_eq!(can_create_symlinks(), can, "el resultado se guarda");
    }
}
