//! Lo copiado en el Explorador con Ctrl + C, para pegarlo en PathShift.

use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;
use std::time::Duration;

use windows_sys::Win32::System::DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard};
use windows_sys::Win32::UI::Shell::{DragQueryFileW, HDROP};

use super::preflight::clean_path;

const CF_HDROP: u32 = 15;

/// Archivos y carpetas copiados. Vacío si lo copiado es otra cosa.
pub fn files() -> Vec<PathBuf> {
    // Otro programa puede tenerlo ocupado un instante.
    for _ in 0..5 {
        // SAFETY: se abre sin ventana; si se abrió, se cierra siempre. Lo que devuelve
        // `GetClipboardData` es de Windows y solo se lee con el portapapeles abierto.
        unsafe {
            if OpenClipboard(std::ptr::null_mut()) != 0 {
                let data = GetClipboardData(CF_HDROP);
                let files = if data.is_null() { Vec::new() } else { names(data as HDROP) };
                CloseClipboard();
                return files;
            }
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    Vec::new()
}

/// Las rutas de una lista de archivos de Windows.
///
/// # Safety
/// `drop` tiene que ser una lista válida (`CF_HDROP`).
unsafe fn names(drop: HDROP) -> Vec<PathBuf> {
    let count = DragQueryFileW(drop, u32::MAX, std::ptr::null_mut(), 0);
    let name = |n| {
        let mut buf = vec![0u16; DragQueryFileW(drop, n, std::ptr::null_mut(), 0) as usize + 1];
        let len = DragQueryFileW(drop, n, buf.as_mut_ptr(), buf.len() as u32) as usize;
        PathBuf::from(OsString::from_wide(&buf[..len]))
    };
    (0..count).map(name).filter(|p| !p.as_os_str().is_empty()).collect()
}

/// Las rutas que existen de un texto, una por línea («Copiar como ruta de acceso» les pone comillas).
pub fn paths_in(text: &str) -> Vec<PathBuf> {
    text.lines().map(|l| PathBuf::from(clean_path(l))).filter(|p| p.is_absolute() && p.exists()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::safe_fs::test_util::TempDir;

    /// La lista como la deja el Explorador, sin tocar el portapapeles de verdad.
    #[test]
    fn copied_files_are_read() {
        use windows_sys::Win32::Foundation::GlobalFree;
        use windows_sys::Win32::System::Memory::{GlobalAlloc, GMEM_FIXED};
        // DROPFILES: dónde empiezan los nombres, un punto, y si son Unicode.
        let mut list: Vec<u8> = [20u32, 0, 0, 0, 1].iter().flat_map(|n| n.to_le_bytes()).collect();
        list.extend("C:\\Año\\Uno\0D:\\Dos\0\0".encode_utf16().flat_map(u16::to_le_bytes));
        unsafe {
            let data = GlobalAlloc(GMEM_FIXED, list.len());
            std::ptr::copy_nonoverlapping(list.as_ptr(), data.cast(), list.len());
            assert_eq!(names(data as HDROP), [PathBuf::from(r"C:\Año\Uno"), PathBuf::from(r"D:\Dos")]);
            GlobalFree(data);
        }
    }

    #[test]
    fn a_text_gives_only_paths_that_exist() {
        let tmp = TempDir::new();
        let dir = tmp.path().display();
        assert_eq!(paths_in(&format!("\"{dir}\"\r\nhola\n{dir}\\nada\n.\n  {dir}  ")), [tmp.path(), tmp.path()]);
        assert!(paths_in("un texto cualquiera").is_empty());
    }
}
