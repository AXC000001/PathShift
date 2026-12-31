//! Que Linux no suspenda la PC a mitad de una copia.

use std::process::{Child, Command, Stdio};

use crate::core::i18n::t;

/// Mientras viva, la PC no se duerme sola; la pantalla sí se puede apagar. Hay que soltarlo en el hilo que lo crea.
///
/// Se le pide a `systemd-inhibit`, que lo mantiene mientras siga abierto el programa que se le da: uno que espera a que
/// le hablemos. Si PathShift se cierra de golpe, ese programa acaba y todo vuelve a ser como siempre.
pub struct Awake(Option<Child>, std::marker::PhantomData<*const ()>);

impl Awake {
    pub fn new() -> Self {
        let why = format!("--why={}", t("Está moviendo una carpeta", "It is moving a folder"));
        let hold = Command::new("systemd-inhibit")
            .args(["--what=sleep", "--mode=block", "--who=PathShift", &why, "cat"])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        // Sin systemd solo se pierde esta comodidad.
        Self(hold.ok(), std::marker::PhantomData)
    }
}

impl Drop for Awake {
    fn drop(&mut self) {
        if let Some(mut hold) = self.0.take() {
            drop(hold.stdin.take());
            let _ = hold.kill();
            let _ = hold.wait();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letting_go_does_not_wait() {
        let start = std::time::Instant::now();
        drop(Awake::new());
        assert!(start.elapsed().as_secs() < 5);
    }
}
