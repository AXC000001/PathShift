//! Idioma de la interfaz (español / inglés).
//!
//! Los textos van en el código en pareja: `t("español", "english")` para un
//! texto fijo y `tr!("… {x} …", "… {x} …")` para uno con valores. El idioma es
//! global (lo leen también los hilos del motor) y se cambia en Configuración.

use std::sync::atomic::{AtomicBool, Ordering};

use serde::{Deserialize, Serialize};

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

/// Idioma de Windows: español si la interfaz del sistema está en español,
/// inglés en cualquier otro caso.
pub fn system() -> Lang {
    // SAFETY: función sin parámetros que solo lee la configuración del usuario.
    let id = unsafe { windows_sys::Win32::Globalization::GetUserDefaultUILanguage() };
    from_langid(id)
}

/// LANG_SPANISH = 0x0A en los 10 bits bajos del identificador de idioma.
fn from_langid(id: u16) -> Lang {
    if id & 0x3ff == 0x0a {
        Lang::Es
    } else {
        Lang::En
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
    fn picks_by_language_and_detects_spanish_variants() {
        assert_eq!(pick(false, "hola", "hi"), "hola");
        assert_eq!(pick(true, "hola", "hi"), "hi");
        // es-ES (0x0C0A), es-MX (0x080A), es-419 (0x580A): español.
        for id in [0x0C0A, 0x080A, 0x580A] {
            assert_eq!(from_langid(id), Lang::Es);
        }
        // en-US (0x0409), pt-BR (0x0416), fr-FR (0x040C): inglés.
        for id in [0x0409, 0x0416, 0x040C] {
            assert_eq!(from_langid(id), Lang::En);
        }
    }
}
