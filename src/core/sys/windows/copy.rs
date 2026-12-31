//! Copiar un archivo como lo hace Windows, contando lo que lleva y pudiendo cortarlo a la mitad.

use std::ffi::c_void;
use std::fs;
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::Storage::FileSystem::{CopyFileExW, LPPROGRESS_ROUTINE_CALLBACK_REASON, PROGRESS_CANCEL, PROGRESS_CONTINUE};

use super::paths::verbatim;
use crate::core::copier::Cancel;

/// La copia de una carpeta, en marcha. `CopyFileEx` ya lleva todo lo de cada archivo: no queda nada para el final.
pub struct Copying;

impl Copying {
    /// Empieza a copiar en `to`, que no debe existir.
    pub fn start(_from: &Path, to: &Path) -> io::Result<Self> {
        fs::create_dir(to).map(|()| Self)
    }

    pub fn folder(&mut self, _from: &Path, to: &Path) -> io::Result<()> {
        fs::create_dir(to)
    }

    /// Copia un archivo y dice cuánto ocupa.
    pub fn file(&mut self, from: &Path, to: &Path, copied_bytes: &AtomicU64, cancel: &Cancel) -> io::Result<u64> {
        copy_file(from, to, copied_bytes, cancel)
    }

    pub fn finish(self) -> io::Result<()> {
        Ok(())
    }
}

/// Lo que `CopyFileEx` va contando de un archivo.
struct Going<'a> {
    copied_bytes: &'a AtomicU64,
    cancel: &'a Cancel,
    /// Bytes copiados del contenido principal.
    done: u64,
}

/// Copia un archivo con `CopyFileEx`, como `fs::copy`: conserva atributos y fecha de modificación.
fn copy_file(from: &Path, to: &Path, copied_bytes: &AtomicU64, cancel: &Cancel) -> io::Result<u64> {
    unsafe extern "system" fn going(
        _size: i64, _moved: i64, _stream_size: i64, stream_moved: i64, stream: u32, _why: LPPROGRESS_ROUTINE_CALLBACK_REASON, _from: HANDLE, _to: HANDLE, data: *const c_void,
    ) -> u32 {
        let going = &mut *data.cast_mut().cast::<Going>();
        // Los demás son datos sueltos que Windows guarda junto al archivo.
        if stream == 1 {
            let now = u64::try_from(stream_moved).unwrap_or(0);
            going.copied_bytes.fetch_add(now.saturating_sub(going.done), Ordering::Relaxed);
            going.done = now;
        }
        if going.cancel.asked() { PROGRESS_CANCEL } else { PROGRESS_CONTINUE }
    }
    let (from, to) = (long(from), long(to));
    let mut state = Going { copied_bytes, cancel, done: 0 };
    // SAFETY: rutas acabadas en cero y `state` viven hasta que vuelve la llamada, que no devuelve antes
    // de la última llamada a `going`.
    let ok = unsafe { CopyFileExW(from.as_ptr(), to.as_ptr(), Some(going), (&raw mut state).cast::<c_void>(), std::ptr::null_mut(), 0) };
    if ok == 0 { Err(io::Error::last_os_error()) } else { Ok(state.done) }
}

/// La ruta para Windows, acabada en cero.
fn long(path: &Path) -> Vec<u16> {
    verbatim(path).as_os_str().encode_wide().chain([0]).collect()
}
