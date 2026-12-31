//! Un informe de error que se puede pegar en internet: la causa y los códigos del sistema. Nunca
//! lleva el mensaje tal cual, porque dentro van rutas y nombres.

use super::cause::codes_in;
use super::detector;
use super::i18n::{is_en, t, SYSTEM};
use super::sys::desktop;
use super::update::VERSION;
use crate::tr;

pub fn text(cause: &str, msgs: &[&str]) -> String {
    let mut codes: Vec<i32> = msgs.iter().flat_map(|m| codes_in(m)).collect();
    codes.sort_unstable();
    codes.dedup();
    let codes = if codes.is_empty() { "-".to_owned() } else { codes.iter().map(i32::to_string).collect::<Vec<_>>().join(", ") };
    let admin = if detector::is_admin() { t("sí", "yes") } else { "no" };
    tr!(
        "PathShift {VERSION}\n{} ({})\nAdministrador: {admin}\nProblema: {cause}\nCódigo de {SYSTEM}: {codes}\n",
        "PathShift {VERSION}\n{} ({})\nAdministrator: {admin}\nProblem: {cause}\n{SYSTEM} code: {codes}\n",
        desktop::version(),
        if is_en() { "en" } else { "es" }
    )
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
        assert!(out.contains(&format!("Código de {SYSTEM}: 5, 32\n")) && out.contains("Problema: Una causa\n"), "{out}");
        let system = desktop::version();
        assert!(system.starts_with("Windows 1") || cfg!(not(windows)) && !system.is_empty(), "{system}");
        assert!(out.starts_with(&format!("PathShift {VERSION}\n{system}")), "{out}");
        assert!(text("x", &["sin código"]).contains(&format!("{SYSTEM}: -\n")));
    }
}
