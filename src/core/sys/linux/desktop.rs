//! Cómo tiene puesto Linux el usuario: idioma, colores, animaciones, permisos y versión.

use std::io;

use super::taste::taste;
use crate::core::i18n::Lang;

/// Idioma del escritorio: español si está en español, inglés en cualquier otro caso.
pub fn language() -> Lang {
    // En el orden en que mandan; una vacía es como si no estuviera.
    let chosen = ["LC_ALL", "LC_MESSAGES", "LANG"].iter().filter_map(|v| std::env::var(v).ok()).find(|v| !v.is_empty());
    from_locale(&chosen.unwrap_or_default())
}

/// `es_MX.UTF-8`, `es`…
fn from_locale(name: &str) -> Lang {
    if name.split(['_', '.', '@']).next() == Some("es") { Lang::Es } else { Lang::En }
}

/// ¿Tiene el escritorio en modo claro? (Si no se sabe, no.)
pub fn is_light() -> bool {
    taste().light
}

/// Tiene puestas las animaciones.
pub fn animations() -> bool {
    taste().moves
}

/// Líneas por giro. `None`: una pantalla entera.
pub fn wheel_lines() -> Option<f32> {
    Some(taste().lines)
}

/// Para las letras que no tenga la de PathShift.
pub fn spare_font() -> Option<Vec<u8>> {
    None
}

/// ¿Se está ejecutando PathShift como administrador (root)?
pub fn is_admin() -> bool {
    rustix::process::geteuid().is_root()
}

/// En Linux los symlinks no piden ningún modo especial.
pub fn developer_mode() -> bool {
    true
}

pub fn open_developer_settings() -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

/// Para el informe: `CachyOS (6.12.1)`.
pub fn version() -> String {
    let release = std::fs::read_to_string("/etc/os-release").unwrap_or_default();
    let kernel = std::fs::read_to_string("/proc/sys/kernel/osrelease").unwrap_or_default();
    format!("{} ({})", name_in(&release).unwrap_or("Linux"), kernel.trim())
}

fn name_in(release: &str) -> Option<&str> {
    release.lines().find_map(|l| l.strip_prefix("PRETTY_NAME=")).map(|n| n.trim_matches(['"', '\'']))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_spanish_is_spanish() {
        for name in ["es_MX.UTF-8", "es", "es_ES@euro"] {
            assert_eq!(from_locale(name), Lang::Es);
        }
        for name in ["", "C.UTF-8", "en_US.UTF-8", "est_EE"] {
            assert_eq!(from_locale(name), Lang::En);
        }
    }

    #[test]
    fn the_report_says_which_linux() {
        assert_eq!(name_in("NAME=x\nPRETTY_NAME=\"CachyOS\"\n"), Some("CachyOS"));
        assert!(version().contains('('));
    }
}
