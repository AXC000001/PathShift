//! Cómo tiene puesto Windows el usuario: idioma, colores, animaciones, permisos y versión.

use windows_sys::Wdk::System::SystemServices::RtlGetVersion;
use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD};
use windows_sys::Win32::System::SystemInformation::OSVERSIONINFOW;
use windows_sys::Win32::UI::WindowsAndMessaging::{SystemParametersInfoW, SPI_GETCLIENTAREAANIMATION, SPI_GETWHEELSCROLLLINES};

use crate::core::i18n::Lang;

/// Idioma de Windows: español si la interfaz del sistema está en español,
/// inglés en cualquier otro caso.
pub fn language() -> Lang {
    // SAFETY: función sin parámetros que solo lee la configuración del usuario.
    let id = unsafe { windows_sys::Win32::Globalization::GetUserDefaultUILanguage() };
    from_langid(id)
}

/// LANG_SPANISH = 0x0A en los 10 bits bajos del identificador de idioma.
fn from_langid(id: u16) -> Lang {
    if id & 0x3ff == 0x0a {
        Lang::Es
    } else {
        Lang::En
    }
}

/// ¿Tiene Windows las aplicaciones en modo claro? (Si no se sabe, no.)
pub fn windows_is_light() -> bool {
    let key = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";
    registry_u32(HKEY_CURRENT_USER, key, "AppsUseLightTheme") == Some(1)
}

/// Tiene puestas las animaciones (Accesibilidad > Efectos visuales).
pub fn animations() -> bool {
    let mut on: i32 = 1;
    // SAFETY: Windows escribe un BOOL (32 bits) en `on`, que vive toda la llamada.
    let read = unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&raw mut on).cast(), 0) };
    read == 0 || on != 0
}

/// Líneas por giro elegidas en Windows. `None`: una pantalla entera.
pub fn wheel_lines() -> Option<f32> {
    let mut lines: u32 = 3;
    // SAFETY: Windows escribe un UINT (32 bits) en `lines`, que vive toda la llamada.
    let read = unsafe { SystemParametersInfoW(SPI_GETWHEELSCROLLLINES, 0, (&raw mut lines).cast(), 0) };
    match lines {
        _ if read == 0 => Some(3.0),
        u32::MAX => None,
        n => Some(n.min(100) as f32),
    }
}

/// Segoe UI, para las letras que no tenga la de PathShift.
pub fn spare_font() -> Option<Vec<u8>> {
    let root = std::env::var_os("SystemRoot")?;
    std::fs::read(std::path::Path::new(&root).join(r"Fonts\segoeui.ttf")).ok()
}

/// ¿Se está ejecutando PathShift como administrador?
pub fn is_admin() -> bool {
    // SAFETY: sin parámetros; solo consulta el token del proceso.
    unsafe { windows_sys::Win32::UI::Shell::IsUserAnAdmin() != 0 }
}

/// ¿Está activo el Modo de desarrollador de Windows?
/// (`HKLM\...\AppModelUnlock\AllowDevelopmentWithoutDevLicense` = 1)
pub fn developer_mode() -> bool {
    let key = r"SOFTWARE\Microsoft\Windows\CurrentVersion\AppModelUnlock";
    registry_u32(HKEY_LOCAL_MACHINE, key, "AllowDevelopmentWithoutDevLicense") == Some(1)
}

/// Abre la página de Windows donde se activa el Modo de desarrollador.
pub fn open_developer_settings() -> std::io::Result<()> {
    std::process::Command::new("explorer")
        .arg("ms-settings:developers")
        .spawn()
        .map(|_| ())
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

/// Para el informe: `Windows 11 (26100)`.
pub fn version() -> String {
    // SAFETY: estructura de solo datos, válida a ceros; Windows pide su tamaño.
    let mut v: OSVERSIONINFOW = unsafe { std::mem::zeroed() };
    v.dwOSVersionInfoSize = std::mem::size_of::<OSVERSIONINFOW>() as u32;
    // SAFETY: puntero válido a la estructura de arriba.
    unsafe { RtlGetVersion(&mut v) };
    // Windows 11 sigue diciendo que es el 10: se distingue por la compilación.
    let name = if v.dwBuildNumber >= 22000 { 11 } else { v.dwMajorVersion };
    format!("Windows {name} ({})", v.dwBuildNumber)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_spanish_is_spanish() {
        // es-ES (0x0C0A), es-MX (0x080A), es-419 (0x580A): español.
        for id in [0x0C0A, 0x080A, 0x580A] {
            assert_eq!(from_langid(id), Lang::Es);
        }
        // en-US (0x0409), pt-BR (0x0416), fr-FR (0x040C): inglés.
        for id in [0x0409, 0x0416, 0x040C] {
            assert_eq!(from_langid(id), Lang::En);
        }
    }
}
