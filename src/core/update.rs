//! Buscar una versión nueva en GitHub. Solo se conecta si el usuario lo pide.

use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::Command;

use super::i18n::t;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const REPO_URL: &str = "https://github.com/AXC000001/PathShift";
/// Página de la última versión: se abre en el navegador, la app no descarga nada.
pub const DOWNLOAD_URL: &str = "https://github.com/AXC000001/PathShift/releases/latest";
const API_URL: &str = "https://api.github.com/repos/AXC000001/PathShift/releases/latest";
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// `Some("0.5.0")` si hay una más nueva que esta. Tarda: llamar en otro hilo.
pub fn check() -> Result<Option<String>, String> {
    let no_answer = || t("no se pudo consultar GitHub; ¿hay internet?", "GitHub could not be reached; is there an internet connection?").to_owned();
    // El `curl` que trae Windows, por su ruta completa.
    let root = std::env::var_os("SystemRoot").ok_or_else(no_answer)?;
    let out = Command::new(Path::new(&root).join(r"System32\curl.exe"))
        .args(["--silent", "--fail", "--proto", "=https", "--max-time", "15", API_URL])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|_| no_answer())?;
    if !out.status.success() {
        return Err(no_answer());
    }
    let release: serde_json::Value = serde_json::from_slice(&out.stdout).map_err(|_| no_answer())?;
    let latest = release["tag_name"].as_str().and_then(parse).ok_or_else(no_answer)?;
    Ok(is_newer(latest, VERSION).then(|| format!("{}.{}.{}", latest.0, latest.1, latest.2)))
}

/// Una beta es anterior a su versión final: «0.4.0» es más nueva que «0.4.0-beta».
fn is_newer(latest: (u32, u32, u32), own: &str) -> bool {
    let (number, beta) = own.split_once('-').map_or((own, false), |(n, _)| (n, true));
    parse(number).is_some_and(|own| latest > own || beta && latest == own)
}

/// «v0.4.0» -> (0, 4, 0).
fn parse(tag: &str) -> Option<(u32, u32, u32)> {
    let mut parts = tag.trim().trim_start_matches(['v', 'V']).split('.').map(|p| p.parse().ok());
    let version = (parts.next()??, parts.next()??, parts.next()??);
    parts.next().is_none().then_some(version)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_are_compared_as_numbers() {
        assert_eq!(parse("v0.4.0"), Some((0, 4, 0)));
        assert!(parse("0.10.0") > parse("v0.9.9"));
        assert_eq!(parse("v1.0"), None);
        assert_eq!(parse("v1.0.0-beta"), None);
        assert!(is_newer((u32::MAX, 0, 0), VERSION));
    }

    #[test]
    fn a_beta_is_older_than_its_final_version() {
        assert!(is_newer((0, 4, 0), "0.4.0-beta"));
        assert!(!is_newer((0, 3, 0), "0.4.0-beta"));
        assert!(!is_newer((0, 4, 0), "0.4.0"));
        assert!(is_newer((0, 4, 1), "0.4.0"));
    }
}
