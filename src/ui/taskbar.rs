//! Cómo va lo que se está haciendo, para enseñarlo en el icono de la barra de tareas.

/// Cómo va la operación en curso.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Progress {
    /// Trabajando, sin saber cuánto falta.
    Unknown,
    /// De 0 a 100.
    Percent(u8),
}

impl Progress {
    pub fn of(done: u64, total: u64) -> Self {
        if total == 0 || done >= total {
            Progress::Unknown
        } else {
            Progress::Percent((done as f64 * 100.0 / total as f64) as u8)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_is_unknown_without_a_total() {
        assert_eq!(Progress::of(5, 0), Progress::Unknown);
        assert_eq!(Progress::of(0, 10), Progress::Percent(0));
        assert_eq!(Progress::of(9, 10), Progress::Percent(90));
        assert_eq!(Progress::of(10, 10), Progress::Unknown); // verificando
    }
}
