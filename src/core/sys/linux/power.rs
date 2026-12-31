//! La batería, y apagar la PC al terminar una copia larga.

use std::fs;
use std::io;
use std::path::Path;
use std::process::Command;

/// Apaga la PC, sin forzar: si algo lo impide (otro usuario dentro, una actualización), lo dice y no se apaga.
pub fn off() -> io::Result<()> {
    let out = Command::new("systemctl").args(["--no-ask-password", "poweroff"]).output()?;
    if out.status.success() {
        return Ok(());
    }
    let why = String::from_utf8_lossy(&out.stderr);
    Err(io::Error::other(why.lines().next().unwrap_or("systemctl").trim().to_owned()))
}

/// Lo que queda de batería, en %, si la PC no está enchufada.
pub fn battery() -> Option<u8> {
    left(Path::new("/sys/class/power_supply"))
}

/// Con dos baterías, la media. Las de un mouse o unos auriculares también salen en la lista, y no cuentan.
fn left(list: &Path) -> Option<u8> {
    let (mut sum, mut many, mut draining) = (0, 0, false);
    for one in fs::read_dir(list).ok()?.flatten() {
        let read = |what: &str| fs::read_to_string(one.path().join(what)).map(|t| t.trim().to_owned()).unwrap_or_default();
        if read("type") != "Battery" || read("scope") == "Device" {
            continue;
        }
        let Ok(percent) = read("capacity").parse::<u32>() else { continue };
        sum += percent;
        many += 1;
        draining |= read("status") == "Discharging";
    }
    (draining && many > 0).then(|| (sum / many).min(100) as u8)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::safe_fs::test_util::TempDir;

    #[test]
    fn only_the_battery_of_the_computer_counts() {
        let tmp = TempDir::new();
        let set = |name: &str, all: &[(&str, &str)]| {
            fs::create_dir_all(tmp.path().join(name)).unwrap();
            for (what, value) in all {
                fs::write(tmp.path().join(name).join(what), format!("{value}\n")).unwrap();
            }
        };
        set("AC", &[("type", "Mains"), ("online", "0")]);
        set("mouse", &[("type", "Battery"), ("scope", "Device"), ("status", "Discharging"), ("capacity", "3")]);
        assert_eq!(left(tmp.path()), None);
        set("BAT0", &[("type", "Battery"), ("status", "Discharging"), ("capacity", "40")]);
        assert_eq!(left(tmp.path()), Some(40));
        set("BAT1", &[("type", "Battery"), ("status", "Not charging"), ("capacity", "80")]);
        assert_eq!(left(tmp.path()), Some(60));
        set("BAT0", &[("status", "Charging")]);
        assert_eq!(left(tmp.path()), None, "enchufada");
        assert_eq!(left(&tmp.path().join("no hay")), None);
    }
}
