//! Los procesos en marcha: cómo se llaman, cuáles se pueden cerrar y cómo se les pide. Qué se cierra y cuándo lo
//! decide `program`.

use std::collections::HashMap;
use std::io;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};

use windows_sys::core::BOOL;
use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_ACCESS_DENIED, ERROR_INVALID_PARAMETER, FILETIME, HANDLE, HWND, INVALID_HANDLE_VALUE, LPARAM,
    STILL_ACTIVE,
};
use windows_sys::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::ProcessStatus::K32EnumProcesses;
use windows_sys::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows_sys::Win32::System::Threading::{
    GetExitCodeProcess, GetProcessTimes, IsProcessCritical, OpenProcess, QueryFullProcessImageNameW, TerminateProcess,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowThreadProcessId, IsWindowVisible, PostMessageW, WM_CLOSE,
};

use crate::core::preflight::is_inside;
use crate::core::program::{Asked, Process};
use crate::tr;

/// El proceso «System» de Windows siempre tiene este número.
pub const SYSTEM_PID: u32 = 4;

/// Todos los que hay en marcha.
pub fn running() -> Vec<u32> {
    let mut pids = vec![0u32; 8192];
    let mut used = 0u32;
    // SAFETY: el tamaño en bytes corresponde al búfer; `used` es válido.
    let ok = unsafe { K32EnumProcesses(pids.as_mut_ptr(), (pids.len() * 4) as u32, &mut used) };
    pids.truncate(if ok == 0 { 0 } else { used as usize / 4 });
    pids
}

/// El proceso `pid`, con cuándo arrancó.
pub fn process(pid: u32) -> Option<Process> {
    let started = Opened::new(pid, 0).ok()?.started()?;
    Some(Process { pid, started })
}

/// ¿Sigue en marcha, y es el mismo?
pub fn alive(p: Process) -> bool {
    match Opened::new(p.pid, 0) {
        Ok(open) => open.running() && open.started() == Some(p.started),
        // Sin permiso para mirarlo, pero ahí está.
        Err(e) => e.raw_os_error() != Some(ERROR_INVALID_PARAMETER as i32),
    }
}

/// Quién abrió a cada proceso.
pub fn parents() -> HashMap<u32, u32> {
    let mut all = HashMap::new();
    // SAFETY: la foto se comprueba y se cierra; `entry` lleva su tamaño, como pide Windows.
    unsafe {
        let photo = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if photo == INVALID_HANDLE_VALUE {
            return all;
        }
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut more = Process32FirstW(photo, &mut entry);
        while more != 0 {
            all.insert(entry.th32ProcessID, entry.th32ParentProcessID);
            more = Process32NextW(photo, &mut entry);
        }
        CloseHandle(photo);
    }
    all
}

/// Ruta del .exe de un proceso.
pub fn exe_of(pid: u32) -> Option<PathBuf> {
    if pid == 0 {
        return None;
    }
    let mut buf = vec![0u16; 32768];
    let mut len = buf.len() as u32;
    // SAFETY: el handle se comprueba y se cierra; `len` es la capacidad del búfer.
    let ok = unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return None;
        }
        let ok = QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut len);
        CloseHandle(h);
        ok
    };
    (ok != 0).then(|| PathBuf::from(std::ffi::OsString::from_wide(&buf[..len as usize])))
}

pub fn program_name(pid: u32) -> String {
    if pid == SYSTEM_PID {
        return "Windows (System)".to_owned();
    }
    match exe_of(pid) {
        Some(exe) => display_name(&exe),
        None => tr!("un programa protegido (proceso {pid})", "a protected program (process {pid})"),
    }
}

/// «Google Chrome (chrome.exe)», o solo «chrome.exe» si no trae descripción.
fn display_name(exe: &Path) -> String {
    let file = exe.file_name().unwrap_or_default().to_string_lossy().into_owned();
    match description(exe) {
        Some(d) if !d.eq_ignore_ascii_case(&file) => format!("{d} ({file})"),
        _ => file,
    }
}

/// Descripción que el .exe lleva dentro (la que enseña el Administrador de tareas).
fn description(exe: &Path) -> Option<String> {
    let wide: Vec<u16> = exe.as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: `wide` termina en 0 y el búfer tiene el tamaño que pide Windows.
    let data = unsafe {
        let size = GetFileVersionInfoSizeW(wide.as_ptr(), std::ptr::null_mut());
        if size == 0 {
            return None;
        }
        let mut data = vec![0u8; size as usize];
        if GetFileVersionInfoW(wide.as_ptr(), 0, size, data.as_mut_ptr().cast()) == 0 {
            return None;
        }
        data
    };
    // Primer idioma que declara el archivo: dos u16 (idioma y codificación).
    let langs = version_value(&data, r"\VarFileInfo\Translation", 1)?;
    let [a, b, c, d] = *langs.first_chunk::<4>()?;
    let (lang, page) = (u16::from_le_bytes([a, b]), u16::from_le_bytes([c, d]));
    let raw = version_value(&data, &format!(r"\StringFileInfo\{lang:04x}{page:04x}\FileDescription"), 2)?;
    let text: Vec<u16> = raw.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect();
    let text = String::from_utf16_lossy(&text);
    let text = text.trim_matches(['\0', ' ']);
    (!text.is_empty()).then(|| text.to_owned())
}

/// Un valor del bloque de versión. `unit`: bytes por unidad de la longitud que
/// da Windows (los textos se cuentan en caracteres de 2 bytes).
fn version_value<'a>(data: &'a [u8], key: &str, unit: usize) -> Option<&'a [u8]> {
    let key: Vec<u16> = key.encode_utf16().chain([0]).collect();
    let (mut ptr, mut len) = (std::ptr::null_mut(), 0u32);
    // SAFETY: `data` es un bloque de GetFileVersionInfoW y `key` termina en 0.
    let ok = unsafe { VerQueryValueW(data.as_ptr().cast(), key.as_ptr(), &mut ptr, &mut len) };
    if ok == 0 || ptr.is_null() {
        return None;
    }
    // El puntero cae dentro de `data`: se pasa a un trozo comprobado.
    let start = (ptr as usize).checked_sub(data.as_ptr() as usize)?;
    data.get(start..start + len as usize * unit)
}

/// ¿Se puede cerrar sin peligro para Windows? Solo programas de esta sesión, que no sean de
/// Windows, ni vitales para él, ni PathShift.
pub fn may_close(p: Process, exe: &Path) -> bool {
    let me = std::process::id();
    // Tampoco otra ventana de PathShift: puede estar a mitad de mover algo.
    let my_name = std::env::current_exe().ok().and_then(|e| e.file_name().map(|n| n.to_ascii_lowercase()));
    let Some(windows) = std::env::var_os("SystemRoot").map(PathBuf::from) else { return false };
    let (mut mine, mut theirs) = (0, 0);
    // SAFETY: los dos números son válidos para escribir.
    let session = unsafe { ProcessIdToSessionId(me, &mut mine) != 0 && ProcessIdToSessionId(p.pid, &mut theirs) != 0 };
    p.pid != me
        && exe.file_name().map(|n| n.to_ascii_lowercase()) != my_name
        && session
        && mine == theirs
        && !exe.as_os_str().is_empty()
        && !is_inside(exe, &windows)
        && Opened::new(p.pid, 0).is_ok_and(|open| !open.critical())
}

/// Les pide que se cierren, como al pulsar la X de sus ventanas.
pub fn ask_to_close(pids: Vec<u32>) -> Asked {
    struct Search {
        pids: Vec<u32>,
        found: Vec<HWND>,
    }
    unsafe extern "system" fn look(window: HWND, search: LPARAM) -> BOOL {
        // SAFETY: `search` es el `Search` de abajo, vivo mientras dura EnumWindows.
        let search = unsafe { &mut *(search as *mut Search) };
        let mut pid = 0;
        // SAFETY: la ventana viene de Windows y `pid` es válido.
        unsafe {
            GetWindowThreadProcessId(window, &mut pid);
            if search.pids.contains(&pid) && IsWindowVisible(window) != 0 {
                search.found.push(window);
            }
        }
        1
    }
    let mut search = Search { pids, found: Vec::new() };
    // SAFETY: `look` solo usa `search`, que vive hasta después de la llamada.
    unsafe { EnumWindows(Some(look), &raw mut search as LPARAM) };
    if search.found.is_empty() {
        return Asked::NoWindow;
    }
    let mut denied = false;
    for window in search.found {
        // Desactivada: tiene una pregunta abierta. Se deja que el usuario la responda.
        // SAFETY: solo deja un mensaje en la cola de la ventana.
        unsafe {
            if IsWindowEnabled(window) != 0 && PostMessageW(window, WM_CLOSE, 0, 0) == 0 {
                denied |= GetLastError() == ERROR_ACCESS_DENIED;
            }
        }
    }
    if denied { Asked::Denied } else { Asked::Sent }
}

/// Lo cierra de golpe, si sigue siendo el mismo.
pub fn stop(p: Process) -> io::Result<()> {
    match Opened::new(p.pid, PROCESS_TERMINATE) {
        // SAFETY: `open` sigue abierto y es el mismo proceso que se comprobó.
        Ok(open) if open.started() == Some(p.started) && !open.critical() => unsafe {
            if TerminateProcess(open.0, 1) == 0 && alive(p) {
                Err(io::Error::last_os_error())
            } else {
                Ok(())
            }
        },
        Ok(_) => Ok(()),
        Err(_) if !alive(p) => Ok(()),
        Err(e) => Err(e),
    }
}

/// Un proceso abierto; se suelta solo.
struct Opened(HANDLE);

impl Opened {
    /// `extra`: permisos además de consultar.
    fn new(pid: u32, extra: u32) -> io::Result<Self> {
        // SAFETY: sin punteros; el resultado se comprueba.
        let h = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | extra, 0, pid) };
        if h.is_null() { Err(io::Error::last_os_error()) } else { Ok(Self(h)) }
    }

    fn started(&self) -> Option<u64> {
        let zero = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
        let [mut start, mut end, mut kernel, mut user] = [zero; 4];
        // SAFETY: los cuatro son válidos para escribir.
        let ok = unsafe { GetProcessTimes(self.0, &mut start, &mut end, &mut kernel, &mut user) };
        (ok != 0).then_some(u64::from(start.dwHighDateTime) << 32 | u64::from(start.dwLowDateTime))
    }

    fn running(&self) -> bool {
        let mut code = 0;
        // SAFETY: `code` es válido para escribir.
        unsafe { GetExitCodeProcess(self.0, &mut code) == 0 || code == STILL_ACTIVE as u32 }
    }

    /// Si se cierra, Windows se cae. Si no se sabe, cuenta como que sí.
    fn critical(&self) -> bool {
        let mut critical = 0;
        // SAFETY: `critical` es válido para escribir.
        unsafe { IsProcessCritical(self.0, &mut critical) == 0 || critical != 0 }
    }
}

impl Drop for Opened {
    fn drop(&mut self) {
        // SAFETY: lo abrió `new` y no se usa más.
        unsafe { CloseHandle(self.0) };
    }
}

#[cfg(test)]
pub mod test_util {
    use super::*;
    use std::process::{Child, Command, Stdio};

    /// Un programa de mentira (una copia de cmd.exe) que se queda esperando dentro de `dir`.
    pub fn run_inside(dir: &Path, name: &str) -> Child {
        use std::os::windows::process::CommandExt;
        use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;
        let exe = dir.join(name);
        std::fs::copy(PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join(r"System32\cmd.exe"), &exe).unwrap();
        Command::new(exe).creation_flags(CREATE_NO_WINDOW).current_dir(dir).stdin(Stdio::piped()).stdout(Stdio::null()).spawn().unwrap()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::program::Program;
    use crate::core::safe_fs::test_util::{precious_dir, TempDir};

    /// No es una prueba: es el programa con ventana (fuera de la pantalla) que cierra la de abajo.
    #[test]
    #[ignore]
    fn window_until_closed() {
        use windows_sys::Win32::UI::WindowsAndMessaging::*;
        let class: Vec<u16> = "STATIC".encode_utf16().chain([0]).collect();
        let limit = std::time::Instant::now() + std::time::Duration::from_secs(20);
        // SAFETY: la clase termina en 0 y `msg` es válido; la ventana es de este hilo.
        unsafe {
            let style = WS_POPUP | WS_VISIBLE;
            let none = std::ptr::null_mut();
            let window = CreateWindowExW(WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW, class.as_ptr(), class.as_ptr(), style, -9000, -9000, 50, 50, none, none, none, std::ptr::null());
            let mut msg: MSG = std::mem::zeroed();
            while IsWindow(window) != 0 && std::time::Instant::now() < limit {
                while PeekMessageW(&mut msg, none, 0, 0, PM_REMOVE) != 0 {
                    DispatchMessageW(&msg);
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        }
    }

    #[test]
    fn a_window_is_asked_to_close() {
        let tmp = TempDir::new();
        let (dir, _) = precious_dir(tmp.path());
        let exe = dir.join("ventana.exe");
        std::fs::copy(std::env::current_exe().unwrap(), &exe).unwrap();
        let args = ["--ignored", "--exact", "core::sys::windows::processes::tests::window_until_closed"];
        let mut child = std::process::Command::new(exe).args(args).stdout(std::process::Stdio::null()).spawn().unwrap();
        let program = Program::group([child.id()]).remove(0);
        let start = std::time::Instant::now();
        while program.ask_to_close() != Asked::Sent {
            assert!(start.elapsed().as_secs() < 15, "no llega a tener ventana");
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        assert!(child.wait().unwrap().success(), "se cerró por las buenas");
        assert!(start.elapsed().as_secs() < 18);
    }

    #[test]
    fn reads_the_description_of_an_exe() {
        let windir = PathBuf::from(std::env::var_os("SystemRoot").unwrap());
        let name = display_name(&windir.join("explorer.exe"));
        assert!(name.ends_with("(explorer.exe)"), "{name}");
    }
}
