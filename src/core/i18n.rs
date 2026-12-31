//! Idioma de la interfaz (español / inglés).
//!
//! Los textos van en el código en pareja: `t("español", "english")` para un
//! texto fijo y `tr!("… {x} …", "… {x} …")` para uno con valores. El idioma es
//! global (lo leen también los hilos del motor) y se cambia en Configuración.
//!
//! Lo que se dice distinto en cada sistema: `{SYSTEM}` y `{BIN}` si es solo el nombre y, si es otra frase,
//! `os!(la de Windows, la de Linux)`.

use std::sync::atomic::{AtomicBool, Ordering};

use serde::{Deserialize, Serialize};

pub use super::sys::desktop::language as system;

pub const SYSTEM: &str = os!("Windows", "Linux");
/// La Papelera, en inglés. En español se llama igual en los dos.
pub const BIN: &str = os!("Recycle Bin", "trash");

/// Lo de este sistema: `os!(Windows, Linux)`. Los dos se compilan siempre.
#[macro_export]
macro_rules! os {
    ($windows:expr, $linux:expr $(,)?) => {
        if cfg!(windows) {
            $windows
        } else {
            $linux
        }
    };
}
pub use crate::os;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Lang {
    Es,
    En,
}

impl Lang {
    pub const ALL: [Lang; 2] = [Lang::Es, Lang::En];

    /// Nombre del idioma en su propio idioma.
    pub fn name(self) -> &'static str {
        match self {
            Lang::Es => "Español",
            Lang::En => "English",
        }
    }
}

/// `false` = español (por defecto, también en los tests).
static ENGLISH: AtomicBool = AtomicBool::new(false);

pub fn set(lang: Lang) {
    ENGLISH.store(lang == Lang::En, Ordering::Relaxed);
}

pub fn is_en() -> bool {
    ENGLISH.load(Ordering::Relaxed)
}

/// Texto fijo en el idioma actual.
pub fn t(es: &'static str, en: &'static str) -> &'static str {
    pick(is_en(), es, en)
}

fn pick<T>(english: bool, es: T, en: T) -> T {
    if english {
        en
    } else {
        es
    }
}

/// Texto con valores en el idioma actual: `tr!("Hola {name}", "Hi {name}")`.
/// Las dos plantillas deben usar los mismos valores.
#[macro_export]
macro_rules! tr {
    ($es:literal, $en:literal $(, $arg:expr)* $(,)?) => {
        if $crate::core::i18n::is_en() {
            format!($en $(, $arg)*)
        } else {
            format!($es $(, $arg)*)
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_by_language() {
        assert_eq!(pick(false, "hola", "hi"), "hola");
        assert_eq!(pick(true, "hola", "hi"), "hi");
    }
}
