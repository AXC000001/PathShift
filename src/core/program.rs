//! Cerrar el programa que tiene abierta una carpeta. Primero se le pide, como al pulsar su X
//! (puede preguntar si se guarda); de golpe, solo si el usuario lo pide y lo confirma.
//!
//! Nunca se toca Windows ni nada de otra sesión, y se comprueba otra vez justo antes: Windows
//! reutiliza los números de proceso, así que cada uno se reconoce también por cuándo arrancó.

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};

use windows_sys::core::BOOL;
use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_ACCESS_DENIED, ERROR_INVALID_PARAMETER, FILETIME, HANDLE, HWND, INVALID_HANDLE_VALUE, LPARAM,
    STILL_ACTIVE,
};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows_sys::Win32::System::Threading::{
    GetExitCodeProcess, GetProcessTimes, IsProcessCritical, OpenProcess, TerminateProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    PROCESS_TERMINATE,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowThreadProcessId, IsWindowVisible, PostMessageW, WM_CLOSE,
};

use super::{busy, preflight};

/// Un proceso concreto: su número y cuándo arrancó.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Process {
    pid: u32,
    started: u64,
}

/// Un programa que estorba, con todos los procesos suyos que lo hacen.
#[derive(Debug, Clone, PartialEq)]
pub struct Program {
    /// «Google Chrome (chrome.exe)».
    pub name: String,
    /// Vacío si Windows no lo dice.
    exe: PathBuf,
    processes: Vec<Process>,
    /// PathShift puede cerrarlo.
    pub closable: bool,
}

/// Qué pasó al pedirle a un programa que se cierre.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Asked {
    /// Se le pidió: puede tardar, o preguntar si guarda.
    Sent,
    /// No tiene ninguna ventana (suele estar junto al reloj).
    NoWindow,
    /// Se abrió como administrador y PathShift no.
    Denied,
}

impl Program {
    /// Junta los procesos por programa.
    pub fn group(pids: impl IntoIterator<Item = u32>) -> Vec<Program> {
        let mut all: Vec<Program> = Vec::new();
        for pid in pids {
            let one = Program::of(pid);
            merge(&mut all, one);
        }
        all
    }

    fn of(pid: u32) -> Program {
        let exe = busy::exe_of(pid).unwrap_or_default();
        let process = Opened::new(pid, 0).ok().and_then(|p| p.started()).map(|started| Process { pid, started });
        let closable = process.is_some_and(|p| may_close(p, &exe));
        Program { name: busy::program_name(pid), exe, processes: process.into_iter().collect(), closable }
    }

    pub fn same(&self, other: &Program) -> bool {
        self.name == other.name && self.exe == other.exe
    }

    /// ¿Se cerró alguno de sus procesos? (Si no se pueden mirar, no.)
    pub fn changed(&self) -> bool {
        self.processes.iter().any(|p| !p.alive())
    }

    /// Los que hay que cerrar: los que estorban y, si son ayudantes de otro del mismo programa
    /// (como en los navegadores), también ese. Solo los que siguen siendo los mismos.
    fn targets(&self) -> Vec<Process> {
        let parents = parents();
        let mut all: Vec<Process> = Vec::new();
        for first in self.processes.iter().filter(|p| p.alive()) {
            let mut now = *first;
            while !all.contains(&now) {
                all.push(now);
                let Some(&pid) = parents.get(&now.pid) else { break };
                let started = Opened::new(pid, 0).ok().and_then(|p| p.started());
                match started {
                    // Un «padre» más joven es otro proceso con el mismo número.
                    Some(started) if started <= now.started && busy::exe_of(pid).as_ref() == Some(&self.exe) => now = Process { pid, started },
                    _ => break,
                }
            }
        }
        all.retain(|p| may_close(*p, &self.exe));
        all
    }

    /// Le pide que se cierre, como al pulsar la X de sus ventanas.
    pub fn ask_to_close(&self) -> Asked {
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
        let mut search = Search { pids: self.targets().iter().map(|p| p.pid).collect(), found: Vec::new() };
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

    /// Lo cierra de golpe: lo que no se haya guardado se pierde.
    pub fn force_close(&self) -> io::Result<()> {
        // Primero el principal, para que no vuelva a abrir a sus ayudantes.
        for p in self.targets().iter().rev() {
            match Opened::new(p.pid, PROCESS_TERMINATE) {
                // SAFETY: `open` sigue abierto y es el mismo proceso que se comprobó.
                Ok(open) if open.started() == Some(p.started) && !open.critical() => unsafe {
                    if TerminateProcess(open.0, 1) == 0 && p.alive() {
                        return Err(io::Error::last_os_error());
                    }
                },
                Ok(_) => {}
                Err(_) if !p.alive() => {}
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }
}

/// Añade un programa a una lista sin repetirlo.
pub fn merge(all: &mut Vec<Program>, one: Program) {
    let Some(old) = all.iter_mut().find(|p| p.same(&one)) else {
        all.push(one);
        return;
    };
    old.closable |= one.closable;
    for p in one.processes {
        if !old.processes.contains(&p) {
            old.processes.push(p);
        }
    }
}

impl Process {
    fn alive(self) -> bool {
        match Opened::new(self.pid, 0) {
            Ok(open) => open.running() && open.started() == Some(self.started),
            // Sin permiso para mirarlo, pero ahí está.
            Err(e) => e.raw_os_error() != Some(ERROR_INVALID_PARAMETER as i32),
        }
    }
}

/// ¿Se puede cerrar sin peligro para Windows? Solo programas de esta sesión, que no sean de
/// Windows, ni vitales para él, ni PathShift.
fn may_close(p: Process, exe: &Path) -> bool {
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
        && !preflight::is_inside(exe, &windows)
        && Opened::new(p.pid, 0).is_ok_and(|open| !open.critical())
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

/// Quién abrió a cada proceso.
fn parents() -> HashMap<u32, u32> {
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
    use crate::core::safe_fs::test_util::{precious_dir, TempDir};

    #[test]
    fn windows_and_pathshift_are_never_closable() {
        // 4: «System». Y uno propio de Windows en esta misma sesión.
        let mut child = std::process::Command::new("cmd").stdin(std::process::Stdio::piped()).spawn().unwrap();
        for pid in [0, 4, std::process::id(), child.id()] {
            let program = Program::of(pid);
            assert!(!program.closable, "{program:?}");
            assert!(program.targets().is_empty(), "{program:?}");
            program.force_close().unwrap();
        }
        assert!(child.try_wait().unwrap().is_none(), "el de Windows sigue abierto");
        child.kill().unwrap();
        child.wait().unwrap();
    }

    #[test]
    fn a_program_is_closed_only_if_it_is_still_the_same() {
        let tmp = TempDir::new();
        let (dir, _) = precious_dir(tmp.path());
        let mut child = test_util::run_inside(&dir, "estorba.exe");
        let program = Program::of(child.id());
        assert!(program.closable && !program.changed(), "{program:?}");
        // El mismo número, pero arrancado en otro momento: es otro programa.
        let mut other = program.clone();
        other.processes[0].started += 1;
        assert!(other.changed());
        other.force_close().unwrap();
        assert!(child.try_wait().unwrap().is_none(), "no se toca");
        program.force_close().unwrap();
        child.wait().unwrap();
        assert!(program.changed());
        assert_eq!(program.ask_to_close(), Asked::NoWindow);
    }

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
        let args = ["--ignored", "--exact", "core::program::tests::window_until_closed"];
        let mut child = std::process::Command::new(exe).args(args).stdout(std::process::Stdio::null()).spawn().unwrap();
        let program = Program::of(child.id());
        let start = std::time::Instant::now();
        while program.ask_to_close() != Asked::Sent {
            assert!(start.elapsed().as_secs() < 15, "no llega a tener ventana");
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        assert!(child.wait().unwrap().success(), "se cerró por las buenas");
        assert!(start.elapsed().as_secs() < 18);
    }

    #[test]
    fn another_pathshift_is_left_alone() {
        let tmp = TempDir::new();
        let (dir, _) = precious_dir(tmp.path());
        let me = std::env::current_exe().unwrap();
        let mut child = test_util::run_inside(&dir, &me.file_name().unwrap().to_string_lossy());
        let program = Program::of(child.id());
        child.kill().unwrap();
        child.wait().unwrap();
        assert!(!program.closable, "{program:?}");
    }

    #[test]
    fn processes_of_one_program_are_grouped() {
        let tmp = TempDir::new();
        let (dir, _) = precious_dir(tmp.path());
        let mut both = [test_util::run_inside(&dir, "uno.exe"), std::process::Command::new(dir.join("uno.exe")).stdin(std::process::Stdio::piped()).spawn().unwrap()];
        let all = Program::group(both.iter().map(|c| c.id()));
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].processes.len(), 2);
        all[0].force_close().unwrap();
        for child in &mut both {
            child.wait().unwrap();
        }
    }
}
