//! Los programas del sistema que se usan.

use std::process::Command;

pub fn curl() -> Option<Command> {
    Some(Command::new("curl"))
}
