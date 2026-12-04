//! Detección de capacidades del sistema.

use std::fs;
use std::sync::OnceLock;

use super::safe_fs;

/// ¿Puede este proceso crear symlinks? (Developer Mode activo o administrador.)
///
/// Se comprueba creando un symlink de prueba en %TEMP%; el resultado se guarda.
pub fn can_create_symlinks() -> bool {
    static RESULT: OnceLock<bool> = OnceLock::new();
    *RESULT.get_or_init(probe_symlink)
}

fn probe_symlink() -> bool {
    let base = std::env::temp_dir().join(format!("pathshift-probe-{}", std::process::id()));
    let target = base.join("destino");
    let link = base.join("enlace");
    if fs::create_dir_all(&target).is_err() {
        return false;
    }
    let ok = std::os::windows::fs::symlink_dir(&target, &link).is_ok();
    if ok {
        let _ = safe_fs::remove_link(&link);
    }
    let _ = safe_fs::remove_empty_dir(&target);
    let _ = safe_fs::remove_empty_dir(&base);
    ok
}
