//! Los procesos en marcha. Falta (etapa 4): mientras, no se ve ninguno y no se cierra nada.

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};

use super::not_yet;
use crate::core::program::{Asked, Process};
use crate::tr;

/// El primero de todos, el que arranca Linux.
pub const SYSTEM_PID: u32 = 1;

pub fn running() -> Vec<u32> {
    Vec::new()
}

pub fn process(_pid: u32) -> Option<Process> {
    None
}

pub fn alive(_p: Process) -> bool {
    false
}

pub fn parents() -> HashMap<u32, u32> {
    HashMap::new()
}

pub fn exe_of(_pid: u32) -> Option<PathBuf> {
    None
}

pub fn program_name(pid: u32) -> String {
    tr!("un programa protegido (proceso {pid})", "a protected program (process {pid})")
}

pub fn may_close(_p: Process, _exe: &Path) -> bool {
    false
}

pub fn ask_to_close(_pids: Vec<u32>) -> Asked {
    Asked::NoWindow
}

pub fn stop(_p: Process) -> io::Result<()> {
    Err(not_yet())
}

#[cfg(test)]
pub mod test_util {
    use std::path::Path;
    use std::process::{Child, Command, Stdio};

    /// Un programa de mentira que se queda esperando dentro de `dir`.
    pub fn run_inside(dir: &Path, name: &str) -> Child {
        let exe = dir.join(name);
        std::fs::copy("/bin/cat", &exe).unwrap();
        Command::new(exe).current_dir(dir).stdin(Stdio::piped()).stdout(Stdio::null()).spawn().unwrap()
    }
}
