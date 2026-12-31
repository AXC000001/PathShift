//! Los programas del sistema que se usan.

use std::io;
use std::process::Command;

pub fn curl() -> Option<Command> {
    Some(Command::new("curl"))
}

/// La hora de aquí, como la pide la Papelera: `2026-12-31T23:59:59`.
pub fn local_time() -> io::Result<String> {
    let out = Command::new("date").arg("+%Y-%m-%dT%H:%M:%S").output()?;
    let text = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    let shape: String = text.chars().map(|c| if c.is_ascii_digit() { '0' } else { c }).collect();
    if shape == "0000-00-00T00:00:00" { Ok(text) } else { Err(io::Error::other(format!("date: {text}"))) }
}
