//! Los programas que trae Windows, por su ruta completa y sin abrir ninguna ventana negra.

use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::Command;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn tool(name: &str) -> Option<Command> {
    let root = std::env::var_os("SystemRoot")?;
    let mut tool = Command::new(Path::new(&root).join("System32").join(name));
    tool.creation_flags(CREATE_NO_WINDOW);
    Some(tool)
}

pub fn curl() -> Option<Command> {
    tool("curl.exe")
}

pub fn shutdown() -> Option<Command> {
    tool("shutdown.exe")
}
