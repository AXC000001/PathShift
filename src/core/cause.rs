//! Por qué falló algo, dicho igual en todos los sistemas. Cada uno tiene sus números: en `sys::causes` está qué
//! significa cada cual, y el resto del programa solo pregunta por la causa.

use std::io;

use super::sys::causes::CODES;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cause {
    /// No hay permiso.
    Denied,
    /// Lo tiene abierto un programa.
    InUse,
    /// No queda sitio en el disco.
    Full,
    /// Se cortó la copia.
    Cancelled,
    /// Se dijo que no a una pregunta del sistema.
    Declined,
    /// Falta el permiso para crear symlinks.
    NoSymlinks,
    /// El disco no está, no está listo o no responde.
    NoDrive,
    /// El disco falla o no deja escribir.
    BadDrive,
    /// El nombre no vale o es demasiado largo.
    BadName,
    NotAFolder,
    Exists,
    Missing,
}

impl Cause {
    /// `None`: una que no se distingue.
    pub fn of(e: &io::Error) -> Option<Self> {
        Self::of_code(e.raw_os_error()?)
    }

    pub fn of_code(code: i32) -> Option<Self> {
        CODES.iter().find(|(_, codes)| codes.contains(&code)).map(|(cause, _)| *cause)
    }

    /// Los números que la dicen en este sistema.
    pub fn codes(self) -> impl Iterator<Item = i32> {
        CODES.iter().filter(move |(cause, _)| *cause == self).flat_map(|(_, codes)| codes.iter().copied())
    }
}

/// Un error con esa causa, como el que daría el sistema.
impl From<Cause> for io::Error {
    fn from(cause: Cause) -> Self {
        cause.codes().next().map_or_else(|| io::Error::other(format!("{cause:?}")), io::Error::from_raw_os_error)
    }
}

/// Los «(os error 5)» de un mensaje.
pub fn codes_in(msg: &str) -> impl Iterator<Item = i32> + '_ {
    msg.split("os error ").skip(1).filter_map(|rest| rest.split(')').next()?.parse().ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_number_says_one_cause_and_comes_back() {
        for (cause, codes) in CODES {
            for code in *codes {
                assert_eq!(Cause::of_code(*code), Some(*cause), "{code}");
            }
            assert_eq!(Cause::of(&io::Error::from(*cause)), Some(*cause));
        }
        assert_eq!(Cause::of(&io::Error::other("otra cosa")), None);
    }

    #[test]
    fn the_numbers_of_a_message_are_read() {
        assert_eq!(codes_in("a (os error 5). b (os error 32)").collect::<Vec<_>>(), [5, 32]);
        assert_eq!(codes_in("nada").count(), 0);
    }
}
