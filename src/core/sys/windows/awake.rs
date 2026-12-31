//! Que Windows no suspenda la PC a mitad de una copia. La pantalla se puede apagar, y cerrar
//! la tapa o suspender a mano sigue funcionando.

use windows_sys::Win32::System::Power::{SetThreadExecutionState, ES_CONTINUOUS, ES_SYSTEM_REQUIRED};

/// Mientras viva, la PC no se duerme sola. Se pide para el hilo que lo crea: hay que soltarlo
/// en el mismo.
pub struct Awake(std::marker::PhantomData<*const ()>);

impl Awake {
    pub fn new() -> Self {
        // SAFETY: sin punteros. Si Windows no lo admite, solo se pierde la comodidad.
        unsafe { SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED) };
        Self(std::marker::PhantomData)
    }
}

impl Drop for Awake {
    fn drop(&mut self) {
        // SAFETY: sin punteros; quita lo pedido en `new`.
        unsafe { SetThreadExecutionState(ES_CONTINUOUS) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Al cambiarlo, Windows dice cómo estaba.
    fn now() -> u32 {
        unsafe { SetThreadExecutionState(ES_CONTINUOUS) }
    }

    #[test]
    fn it_is_asked_only_while_working() {
        let awake = Awake::new();
        assert_eq!(now() & ES_SYSTEM_REQUIRED, ES_SYSTEM_REQUIRED);
        drop(awake);
        drop(Awake::new());
        assert_eq!(now() & ES_SYSTEM_REQUIRED, 0);
    }
}
