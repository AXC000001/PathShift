//! Detección de capacidades del sistema.

use std::fs;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Mutex, PoisonError};

use super::safe_fs;
pub use super::sys::desktop::{developer_mode, is_admin, is_light, open_developer_settings};
use super::sys::links;

const UNKNOWN: u8 = 0;
const YES: u8 = 1;
const NO: u8 = 2;
static SYMLINKS: AtomicU8 = AtomicU8::new(UNKNOWN);

/// ¿Puede este proceso crear symlinks? (Developer Mode activo o administrador; en Linux, siempre.)
///
/// Se comprueba creando un symlink de prueba en %TEMP%; el resultado se guarda
/// hasta que se llame a `recheck_symlinks`.
pub fn can_create_symlinks() -> bool {
    !links::ASKS_PERMISSION
        || match SYMLINKS.load(Ordering::Relaxed) {
            UNKNOWN => recheck_symlinks(),
            v => v == YES,
        }
}

/// Vuelve a probar (p. ej. después de activar el Modo de desarrollador).
pub fn recheck_symlinks() -> bool {
    // De una en una: dos a la vez se quitarían la carpeta de prueba y darían un «no» falso.
    static TURN: Mutex<()> = Mutex::new(());
    let _turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
    let ok = probe_symlink();
    SYMLINKS.store(if ok { YES } else { NO }, Ordering::Relaxed);
    ok
}

fn probe_symlink() -> bool {
    let base = std::env::temp_dir().join(format!("pathshift-probe-{}", std::process::id()));
    let target = base.join("destino");
    let link = base.join("enlace");
    if fs::create_dir_all(&target).is_err() {
        return false;
    }
    let ok = links::symlink_dir(&target, &link).is_ok();
    if ok {
        let _ = safe_fs::remove_link(&link);
    }
    let _ = safe_fs::remove_empty_dir(&target);
    let _ = safe_fs::remove_empty_dir(&base);
    ok
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn probes_are_consistent() {
        // Si hay Modo de desarrollador o somos admin, los symlinks deben funcionar.
        let can = recheck_symlinks();
        if developer_mode() || is_admin() {
            assert!(can);
        }
        assert_eq!(can_create_symlinks(), can, "el resultado se guarda");
    }

    /// La ventana y la revisión pueden preguntar a la vez: un «no» falso se quedaría guardado y no dejaría mover nada.
    #[test]
    fn asking_at_the_same_time_gives_the_same_answer() {
        let can = recheck_symlinks();
        let start = std::sync::Barrier::new(8);
        let ask = || {
            start.wait();
            (0..20).all(|_| recheck_symlinks() == can)
        };
        let same = std::thread::scope(|s| [(); 8].map(|()| s.spawn(ask)).map(|t| t.join().unwrap()));
        assert_eq!(same, [true; 8]);
    }
}
