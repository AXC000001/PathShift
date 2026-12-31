//! Que Linux no suspenda la PC a mitad de una copia. Falta (etapa 4): `systemd-inhibit`.

/// Mientras viva, la PC no se duerme sola. Hay que soltarlo en el hilo que lo crea.
pub struct Awake(std::marker::PhantomData<*const ()>);

impl Awake {
    pub fn new() -> Self {
        Self(std::marker::PhantomData)
    }
}
