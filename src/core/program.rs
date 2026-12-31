//! Cerrar el programa que tiene abierta una carpeta. Primero se le pide, como al pulsar su X
//! (puede preguntar si se guarda); de golpe, solo si el usuario lo pide y lo confirma.
//!
//! Nunca se toca Windows ni nada de otra sesión, y se comprueba otra vez justo antes: Windows
//! reutiliza los números de proceso, así que cada uno se reconoce también por cuándo arrancó.

use std::io;
use std::path::PathBuf;

use super::sys::processes::{self, alive, exe_of, may_close, parents, process, program_name};

/// Un proceso concreto: su número y cuándo arrancó.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Process {
    pub pid: u32,
    pub started: u64,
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
    #[cfg_attr(not(windows), allow(dead_code))] // en Linux no se cierra ninguno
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
        let exe = exe_of(pid).unwrap_or_default();
        let process = process(pid);
        let closable = process.is_some_and(|p| may_close(p, &exe));
        Program { name: program_name(pid), exe, processes: process.into_iter().collect(), closable }
    }

    pub fn same(&self, other: &Program) -> bool {
        self.name == other.name && self.exe == other.exe
    }

    pub fn pids(&self) -> impl Iterator<Item = u32> + '_ {
        self.processes.iter().map(|p| p.pid)
    }

    /// ¿Se cerró alguno de sus procesos? (Si no se pueden mirar, no.)
    pub fn changed(&self) -> bool {
        self.processes.iter().any(|p| !alive(*p))
    }

    /// Los que hay que cerrar: los que estorban y, si son ayudantes de otro del mismo programa
    /// (como en los navegadores), también ese. Solo los que siguen siendo los mismos.
    fn targets(&self) -> Vec<Process> {
        let parents = parents();
        let mut all: Vec<Process> = Vec::new();
        for first in self.processes.iter().filter(|p| alive(**p)) {
            let mut now = *first;
            while !all.contains(&now) {
                all.push(now);
                let Some(&pid) = parents.get(&now.pid) else { break };
                match process(pid) {
                    // Un «padre» más joven es otro proceso con el mismo número.
                    Some(parent) if parent.started <= now.started && exe_of(pid).as_ref() == Some(&self.exe) => now = parent,
                    _ => break,
                }
            }
        }
        all.retain(|p| may_close(*p, &self.exe));
        all
    }

    /// Le pide que se cierre, como al pulsar la X de sus ventanas.
    pub fn ask_to_close(&self) -> Asked {
        processes::ask_to_close(self.targets().iter().map(|p| p.pid).collect())
    }

    /// Lo cierra de golpe: lo que no se haya guardado se pierde.
    pub fn force_close(&self) -> io::Result<()> {
        // Primero el principal, para que no vuelva a abrir a sus ayudantes.
        for p in self.targets().iter().rev() {
            processes::stop(*p)?;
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::safe_fs::test_util::{precious_dir, TempDir};
    use crate::core::sys::processes::test_util::run_inside;

    #[test]
    #[cfg_attr(not(windows), ignore = "comprueba cosas de Windows")]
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
    #[cfg_attr(not(windows), ignore = "comprueba cosas de Windows")]
    fn a_program_is_closed_only_if_it_is_still_the_same() {
        let tmp = TempDir::new();
        let (dir, _) = precious_dir(tmp.path());
        let mut child = run_inside(&dir, "estorba.exe");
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

    #[test]
    #[cfg_attr(not(windows), ignore = "comprueba cosas de Windows")]
    fn another_pathshift_is_left_alone() {
        let tmp = TempDir::new();
        let (dir, _) = precious_dir(tmp.path());
        let me = std::env::current_exe().unwrap();
        let mut child = run_inside(&dir, &me.file_name().unwrap().to_string_lossy());
        let program = Program::of(child.id());
        child.kill().unwrap();
        child.wait().unwrap();
        assert!(!program.closable, "{program:?}");
    }

    #[test]
    fn processes_of_one_program_are_grouped() {
        let tmp = TempDir::new();
        let (dir, _) = precious_dir(tmp.path());
        let mut both = [run_inside(&dir, "uno.exe"), std::process::Command::new(dir.join("uno.exe")).stdin(std::process::Stdio::piped()).spawn().unwrap()];
        let all = Program::group(both.iter().map(|c| c.id()));
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].processes.len(), 2);
        all[0].force_close().unwrap();
        for child in &mut both {
            if cfg!(not(windows)) {
                assert!(child.try_wait().unwrap().is_none(), "en Linux no se cierra nada");
                child.kill().unwrap();
            }
            child.wait().unwrap();
        }
        assert!(all[0].changed());
    }
}
