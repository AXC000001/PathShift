//! «Mover con PathShift» en el clic derecho de las carpetas del Explorador. Con varias elegidas,
//! Windows lo abre una vez por carpeta y `instance` las junta en la misma ventana.
//!
//! Solo para el usuario actual (HKCU) y solo si lo activa en Configuración.

use std::io;
use std::path::Path;

use windows_sys::Win32::System::Registry::{
    RegDeleteTreeW, RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ,
};

use crate::core::i18n::t;

/// Se puede encender en Configuración.
pub const OFFERED: bool = true;

/// Única clave que se crea o se quita (con sus subclaves).
const KEY: &str = r"Software\Classes\Directory\shell\PathShift";
const COMMAND: &str = r"Software\Classes\Directory\shell\PathShift\command";

pub fn is_on() -> bool {
    read(COMMAND, "").is_some()
}

pub fn turn_on() -> io::Result<()> {
    let exe = std::env::current_exe()?;
    let result = write(KEY, "", t("Mover con PathShift", "Move with PathShift"))
        .and_then(|()| write(KEY, "Icon", &format!("\"{}\"", exe.display())))
        // Con más de 15 carpetas elegidas, el Explorador esconde lo que no lleva esto.
        .and_then(|()| write(KEY, "MultiSelectModel", "Player"))
        .and_then(|()| write(COMMAND, "", &command(&exe)));
    if result.is_err() {
        // Mejor nada que una opción que no funciona.
        let _ = turn_off();
    }
    result
}

pub fn turn_off() -> io::Result<()> {
    let key = wide(KEY);
    // SAFETY: cadena terminada en 0, válida durante la llamada.
    check(unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, key.as_ptr()) })
}

/// Si está activa, la pone al día: el .exe pudo cambiar de carpeta, o la app de idioma.
pub fn refresh() {
    if is_on() {
        let _ = turn_on();
    }
}

fn command(exe: &Path) -> String {
    format!("\"{}\" \"%1\"", exe.display())
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

fn check(code: u32) -> io::Result<()> {
    if code == 0 { Ok(()) } else { Err(io::Error::from_raw_os_error(code as i32)) }
}

fn write(key: &str, name: &str, value: &str) -> io::Result<()> {
    let (key, name, value) = (wide(key), wide(name), wide(value));
    // SAFETY: cadenas terminadas en 0; el tamaño (en bytes) es el del búfer.
    check(unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            name.as_ptr(),
            REG_SZ,
            value.as_ptr().cast(),
            std::mem::size_of_val(value.as_slice()) as u32,
        )
    })
}

fn read(key: &str, name: &str) -> Option<String> {
    let (key, name) = (wide(key), wide(name));
    let mut buf = [0u16; 2048];
    let mut size = std::mem::size_of_val(&buf) as u32;
    // SAFETY: cadenas terminadas en 0 y búfer válido de `size` bytes.
    let code = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            buf.as_mut_ptr().cast(),
            &mut size,
        )
    };
    let len = (size as usize / 2).saturating_sub(1);
    (code == 0).then(|| String::from_utf16_lossy(&buf[..len]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_quotes_both_paths() {
        assert_eq!(command(Path::new(r"D:\Mis cosas\pathshift.exe")), r#""D:\Mis cosas\pathshift.exe" "%1""#);
    }
}
