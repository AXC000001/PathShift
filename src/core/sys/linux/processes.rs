//! Los procesos en marcha y cómo se llaman, leídos de `/proc`. En la 0.4.0 solo se dice cuál estorba: no se cierra ninguno.

use std::collections::HashMap;
use std::ffi::OsStr;
use std::fs;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use crate::core::program::{Asked, Process};
use crate::tr;

/// El propio Linux, que no es un proceso: ninguno tiene este número.
pub const SYSTEM_PID: u32 = 0;

pub fn running() -> Vec<u32> {
    fs::read_dir("/proc").into_iter().flatten().flatten().filter_map(|e| e.file_name().to_str()?.parse().ok()).collect()
}

/// Lo que dice `/proc` de un proceso.
struct Stat {
    /// Terminó, y solo falta que lo recoja quien lo abrió.
    over: bool,
    parent: u32,
    started: u64,
}

fn stat(pid: u32) -> Option<Stat> {
    read_stat(&fs::read(format!("/proc/{pid}/stat")).ok()?)
}

/// `1234 (nombre) S 1 …`. El nombre puede llevar espacios y paréntesis: se cuenta desde el último.
fn read_stat(text: &[u8]) -> Option<Stat> {
    let end = text.iter().rposition(|b| *b == b')')?;
    let mut words = std::str::from_utf8(&text[end + 1..]).ok()?.split_ascii_whitespace();
    let over = matches!(words.next()?, "Z" | "X");
    let parent = words.next()?.parse().ok()?;
    Some(Stat { over, parent, started: words.nth(17)?.parse().ok()? })
}

pub fn process(pid: u32) -> Option<Process> {
    stat(pid).map(|s| Process { pid, started: s.started })
}

/// ¿Sigue en marcha, y es el mismo?
pub fn alive(p: Process) -> bool {
    stat(p.pid).is_some_and(|s| !s.over && s.started == p.started)
}

/// Quién abrió a cada proceso.
pub fn parents() -> HashMap<u32, u32> {
    running().into_iter().filter_map(|pid| Some((pid, stat(pid)?.parent))).collect()
}

/// El programa de un proceso. De los de otro usuario no se sabe.
pub fn exe_of(pid: u32) -> Option<PathBuf> {
    let exe = fs::read_link(format!("/proc/{pid}/exe")).ok()?;
    // Se actualizó mientras estaba abierto.
    let bytes = exe.as_os_str().as_bytes();
    Some(bytes.strip_suffix(b" (deleted)").map_or_else(|| exe.clone(), |name| OsStr::from_bytes(name).into()))
}

pub fn program_name(pid: u32) -> String {
    if pid == SYSTEM_PID {
        return "Linux".to_owned();
    }
    let own = fs::read_to_string(format!("/proc/{pid}/comm")).unwrap_or_default();
    let exe = exe_of(pid).and_then(|exe| Some(exe.file_name()?.to_string_lossy().into_owned()));
    display_name(own.trim_end(), exe).unwrap_or_else(|| tr!("un programa protegido (proceso {pid})", "a protected program (process {pid})"))
}

/// «firefox», o «juego.exe (wine64-preloader)» si se llama de otra forma. El nombre propio viene cortado a 15 letras.
fn display_name(own: &str, exe: Option<String>) -> Option<String> {
    match exe {
        Some(exe) if own.is_empty() || exe.starts_with(own) => Some(exe),
        Some(exe) => Some(format!("{own} ({exe})")),
        None => (!own.is_empty()).then(|| own.to_owned()),
    }
}

pub fn may_close(_p: Process, _exe: &Path) -> bool {
    false
}

pub fn ask_to_close(_pids: Vec<u32>) -> Asked {
    Asked::NoWindow
}

pub fn stop(_p: Process) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

#[cfg(test)]
pub mod test_util {
    use std::path::Path;
    use std::process::{Child, Command, Stdio};

    /// Un programa de mentira (una copia de `sh`) que se queda esperando dentro de `dir`.
    pub fn run_inside(dir: &Path, name: &str) -> Child {
        let exe = dir.join(name);
        std::fs::copy("/bin/sh", &exe).unwrap();
        loop {
            match Command::new(&exe).current_dir(dir).stdin(Stdio::piped()).stdout(Stdio::null()).spawn() {
                // Otra prueba abrió un programa justo al copiar, y por un instante también tiene esta copia abierta.
                Err(e) if e.kind() == std::io::ErrorKind::ExecutableFileBusy => std::thread::sleep(std::time::Duration::from_millis(5)),
                child => return child.unwrap(),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::safe_fs::test_util::TempDir;

    #[test]
    fn a_process_is_the_same_only_if_it_started_at_the_same_time() {
        let tmp = TempDir::new();
        let mut child = test_util::run_inside(tmp.path(), "un programa) raro");
        let pid = child.id();
        let it = process(pid).unwrap();
        assert!(alive(it) && !alive(Process { started: it.started + 1, ..it }));
        assert!(running().contains(&pid));
        assert_eq!(parents().get(&pid), Some(&std::process::id()));
        assert!(program_name(pid).contains("un programa) raro"), "{}", program_name(pid));
        child.kill().unwrap();
        // Muerto pero sin recoger ya no cuenta.
        let start = std::time::Instant::now();
        while alive(it) && start.elapsed().as_secs() < 10 {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(!alive(it));
        child.wait().unwrap();
        assert!(process(pid).is_none() && process(SYSTEM_PID).is_none());
    }

    #[test]
    fn names_say_what_the_user_knows() {
        let name = |own: &str, exe: Option<&str>| display_name(own, exe.map(Into::into));
        assert_eq!(name("firefox", Some("firefox")).unwrap(), "firefox");
        assert_eq!(name("plasma-discover", Some("plasma-discover-notifier")).unwrap(), "plasma-discover-notifier", "venía cortado");
        assert_eq!(name("Juego.exe", Some("wine64-preloader")).unwrap(), "Juego.exe (wine64-preloader)");
        assert_eq!(name("dockerd", None).unwrap(), "dockerd");
        assert!(name("", None).is_none());
        assert_eq!(program_name(SYSTEM_PID), "Linux");
    }

    #[test]
    fn the_line_of_a_process_is_read_whatever_its_name() {
        let line = b"77 (a) b (c) Z 5 77 77 0 -1 4194304 1 0 0 0 0 0 0 0 20 0 1 0 98765 1000 1";
        let s = read_stat(line).unwrap();
        assert!(s.over && s.parent == 5 && s.started == 98765);
        assert!(read_stat(b"").is_none() && read_stat(b"1 (x) S 1").is_none());
    }
}
