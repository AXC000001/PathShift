//! Avance de la copia en el icono de la barra de tareas (`ITaskbarList3`).

use std::ffi::c_void;

use windows_sys::core::{GUID, HRESULT};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};

/// Cómo va la operación en curso.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Progress {
    /// Trabajando, sin saber cuánto falta.
    Unknown,
    /// De 0 a 100.
    Percent(u8),
}

impl Progress {
    pub fn of(done: u64, total: u64) -> Self {
        if total == 0 || done >= total {
            Progress::Unknown
        } else {
            Progress::Percent((done as f64 * 100.0 / total as f64) as u8)
        }
    }
}

const CLSID_TASKBAR_LIST: GUID = GUID::from_u128(0x56fdf344_fd6d_11d0_958a_006097c9a090);
const IID_TASKBAR_LIST3: GUID = GUID::from_u128(0xea1afb91_9e28_4b86_90e9_9e9f8a5eefaf);
const NO_PROGRESS: i32 = 0;
const INDETERMINATE: i32 = 1;
const NORMAL: i32 = 2;

/// Tabla de funciones COM hasta `SetProgressState` (el orden es fijo).
#[repr(C)]
struct Vtbl {
    query_interface: usize,
    add_ref: usize,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
    hr_init: unsafe extern "system" fn(*mut c_void) -> HRESULT,
    /// AddTab, DeleteTab, ActivateTab, SetActiveAlt, MarkFullscreenWindow.
    unused: [usize; 5],
    set_progress_value: unsafe extern "system" fn(*mut c_void, HWND, u64, u64) -> HRESULT,
    set_progress_state: unsafe extern "system" fn(*mut c_void, HWND, i32) -> HRESULT,
}

/// Solo se usa en el hilo de la ventana.
pub struct Taskbar {
    list: *mut c_void,
    hwnd: HWND,
    shown: Option<Progress>,
}

impl Taskbar {
    /// `None` si Windows no lo permite: la app funciona igual, sin el avance.
    pub fn new(hwnd: isize) -> Option<Self> {
        let mut list: *mut c_void = std::ptr::null_mut();
        // SAFETY: identificadores y puntero de salida válidos; COM lo inicia winit
        // en este hilo (y si no, la llamada falla sin más).
        let hr = unsafe {
            CoCreateInstance(&CLSID_TASKBAR_LIST, std::ptr::null_mut(), CLSCTX_INPROC_SERVER, &IID_TASKBAR_LIST3, &mut list)
        };
        if hr < 0 || list.is_null() {
            return None;
        }
        let this = Self { list, hwnd: hwnd as HWND, shown: None };
        // SAFETY: `list` es un ITaskbarList3 válido hasta `drop`.
        let hr = unsafe { (this.vtbl().hr_init)(list) };
        (hr >= 0).then_some(this)
    }

    fn vtbl(&self) -> &Vtbl {
        // SAFETY: todo objeto COM empieza por un puntero a su tabla; la de
        // ITaskbarList3 empieza como `Vtbl`.
        unsafe { &**(self.list as *const *const Vtbl) }
    }

    /// Enseña el avance (`None` lo quita). Solo llama a Windows si cambió.
    pub fn set(&mut self, progress: Option<Progress>) {
        if self.shown == progress {
            return;
        }
        self.shown = progress;
        let v = self.vtbl();
        // SAFETY: objeto y ventana válidos mientras vive la app.
        unsafe {
            match progress {
                None => (v.set_progress_state)(self.list, self.hwnd, NO_PROGRESS),
                Some(Progress::Unknown) => (v.set_progress_state)(self.list, self.hwnd, INDETERMINATE),
                Some(Progress::Percent(p)) => {
                    (v.set_progress_state)(self.list, self.hwnd, NORMAL);
                    (v.set_progress_value)(self.list, self.hwnd, u64::from(p), 100)
                }
            };
        }
    }
}

impl Drop for Taskbar {
    fn drop(&mut self) {
        // SAFETY: se suelta una sola vez la referencia que dio CoCreateInstance.
        unsafe { (self.vtbl().release)(self.list) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Pasa por todas las funciones de la tabla: un orden equivocado la haría caer.
    #[test]
    fn windows_accepts_every_call() {
        use windows_sys::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
        // SAFETY: inicia COM en este hilo, que termina con la prueba.
        unsafe { CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32) };
        // Sin ventana: Windows contesta con un error y no enseña nada.
        let mut taskbar = Taskbar::new(0).expect("ITaskbarList3");
        for p in [Some(Progress::Unknown), Some(Progress::Percent(40)), None] {
            taskbar.set(p);
            assert_eq!(taskbar.shown, p);
        }
    }

    #[test]
    fn progress_is_unknown_without_a_total() {
        assert_eq!(Progress::of(5, 0), Progress::Unknown);
        assert_eq!(Progress::of(0, 10), Progress::Percent(0));
        assert_eq!(Progress::of(9, 10), Progress::Percent(90));
        assert_eq!(Progress::of(10, 10), Progress::Unknown); // verificando
    }
}
