//! Un informe de error que se puede pegar en internet: la causa y los códigos de Windows. Nunca
//! lleva el mensaje tal cual, porque dentro van rutas y nombres.

use windows_sys::Wdk::System::SystemServices::RtlGetVersion;
use windows_sys::Win32::System::SystemInformation::OSVERSIONINFOW;

use super::detector;
use super::i18n::{is_en, t};
use super::update::VERSION;
use crate::tr;

pub fn text(cause: &str, msgs: &[&str]) -> String {
    let mut codes: Vec<u32> = msgs.iter().flat_map(|m| codes(m)).collect();
    codes.sort_unstable();
    codes.dedup();
    let codes = if codes.is_empty() { "-".to_owned() } else { codes.iter().map(u32::to_string).collect::<Vec<_>>().join(", ") };
    let admin = if detector::is_admin() { t("sí", "yes") } else { "no" };
    tr!(
        "PathShift {VERSION}\n{} ({})\nAdministrador: {admin}\nProblema: {cause}\nCódigo de Windows: {codes}\n",
        "PathShift {VERSION}\n{} ({})\nAdministrator: {admin}\nProblem: {cause}\nWindows code: {codes}\n",
        windows(),
        if is_en() { "en" } else { "es" }
    )
}

/// Los «(os error 5)» de un mensaje.
fn codes(msg: &str) -> impl Iterator<Item = u32> + '_ {
    msg.split("(os error ").skip(1).filter_map(|rest| rest.split(')').next()?.parse().ok())
}

fn windows() -> String {
    // SAFETY: estructura de solo datos, válida a ceros; Windows pide su tamaño.
    let mut v: OSVERSIONINFOW = unsafe { std::mem::zeroed() };
    v.dwOSVersionInfoSize = std::mem::size_of::<OSVERSIONINFOW>() as u32;
    // SAFETY: puntero válido a la estructura de arriba.
    unsafe { RtlGetVersion(&mut v) };
    // Windows 11 sigue diciendo que es el 10: se distingue por la compilación.
    let name = if v.dwBuildNumber >= 22000 { 11 } else { v.dwMajorVersion };
    format!("Windows {name} ({})", v.dwBuildNumber)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_report_never_carries_paths_or_names() {
        let msg = r"Windows no dejó copiar C:\Users\Alguien\Privado (1).txt: Acceso denegado. (os error 5). Notas.exe lo tiene abierto (os error 32) (os error 5)";
        let out = text("Una causa", &[msg]);
        for secret in ["Alguien", "Privado", "Notas", r":\"] {
            assert!(!out.contains(secret), "{out}");
        }
        assert!(out.contains("Código de Windows: 5, 32\n") && out.contains("Problema: Una causa\n"), "{out}");
        assert!(out.starts_with(&format!("PathShift {VERSION}\nWindows 1")), "{out}");
        assert!(text("x", &["sin código"]).contains("Windows: -\n"));
    }
}
