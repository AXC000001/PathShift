//! Un mensaje sin ventana de PathShift: con el programa del escritorio que haya y, además, en la terminal.

use std::process::{Command, Stdio};

use super::taste::is_kde;

/// Espera a que se cierre.
pub fn show(text: &str) {
    eprintln!("PathShift: {text}");
    if ["WAYLAND_DISPLAY", "DISPLAY"].iter().all(|v| std::env::var_os(v).is_none()) {
        return;
    }
    for (program, args) in ways(text, is_kde()) {
        if Command::new(program).args(args).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok() {
            return;
        }
    }
}

/// El de KDE, el de GNOME y, si no hay ninguno, un aviso de los que se van solos. Primero, el del escritorio en uso.
fn ways(text: &str, kde: bool) -> [(&'static str, Vec<&str>); 3] {
    let kdialog = ("kdialog", vec!["--title", "PathShift", "--error", text]);
    let zenity = ("zenity", vec!["--error", "--title", "PathShift", "--no-markup", "--width=480", "--text", text]);
    let (first, second) = if kde { (kdialog, zenity) } else { (zenity, kdialog) };
    [first, second, ("notify-send", vec!["--app-name=PathShift", "PathShift", text])]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_desktops_own_goes_first_and_all_carry_the_text() {
        let names = |kde| ways("hola", kde).map(|w| w.0);
        assert_eq!((names(true), names(false)), (["kdialog", "zenity", "notify-send"], ["zenity", "kdialog", "notify-send"]));
        assert!(ways("hola", true).iter().all(|w| w.1.last() == Some(&"hola")));
    }
}
