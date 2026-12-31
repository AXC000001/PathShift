//! Un mensaje de Windows, sin ventana de PathShift.

use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK, MB_SETFOREGROUND};

/// Muestra el aviso y espera a que se cierre.
pub fn show(text: &str) {
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (text, title) = (wide(text), wide("PathShift"));
    // SAFETY: cadenas terminadas en 0, válidas durante la llamada; sin ventana dueña.
    unsafe { MessageBoxW(std::ptr::null_mut(), text.as_ptr(), title.as_ptr(), MB_OK | MB_ICONERROR | MB_SETFOREGROUND) };
}
