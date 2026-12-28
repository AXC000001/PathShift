//! Abrir PathShift otra vez como administrador. La pregunta la hace Windows.

use std::ffi::OsStr;
use std::io;
use std::os::windows::ffi::OsStrExt;

use windows_sys::Win32::Foundation::{CloseHandle, ERROR_CANCELLED, HANDLE, HWND};
use windows_sys::Win32::Security::{GetTokenInformation, TokenElevationType, TokenElevationTypeLimited, TOKEN_QUERY};
use windows_sys::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, SW_SHOWNORMAL};

/// Lo que recibe la ventana nueva: que espere a que se cierre la vieja.
pub const TAKE_OVER: &str = "--take-over";

/// ¿Serviría de algo? Solo si el usuario es administrador y PathShift se abrió sin esos
/// permisos. Con la contraseña de otra cuenta se abrirían los datos de esa otra.
pub fn possible() -> bool {
    let mut token: HANDLE = std::ptr::null_mut();
    let (mut kind, mut size) = (0i32, 0u32);
    // SAFETY: el token se comprueba y se cierra; `kind` mide lo que se dice.
    unsafe {
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return false;
        }
        let len = std::mem::size_of::<i32>() as u32;
        let ok = GetTokenInformation(token, TokenElevationType, (&raw mut kind).cast(), len, &mut size);
        CloseHandle(token);
        ok != 0 && kind == TokenElevationTypeLimited
    }
}

/// La ventana que se está usando, para que la pregunta salga encima.
pub fn window_in_use() -> isize {
    // SAFETY: sin parámetros.
    unsafe { GetForegroundWindow() as isize }
}

/// Pide permiso a Windows y abre la ventana nueva. `false`: el usuario dijo que no.
/// Espera a la respuesta: hay que llamarla desde otro hilo.
pub fn open_again(over: isize) -> io::Result<bool> {
    let wide = |s: &OsStr| s.encode_wide().chain([0]).collect::<Vec<u16>>();
    let (verb, exe, args) = (wide(OsStr::new("runas")), wide(std::env::current_exe()?.as_os_str()), wide(OsStr::new(TAKE_OVER)));
    // SAFETY: cadenas terminadas en 0 y vivas durante la llamada.
    let code = unsafe {
        CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32);
        ShellExecuteW(over as HWND, verb.as_ptr(), exe.as_ptr(), args.as_ptr(), std::ptr::null(), SW_SHOWNORMAL) as isize
    };
    let error = io::Error::last_os_error();
    match code {
        33.. => Ok(true),
        _ if error.raw_os_error() == Some(ERROR_CANCELLED as i32) => Ok(false),
        _ => Err(error),
    }
}
