//! Qué permisos hay sobre algo y quién lo tiene abierto. Solo pregunta: no lee ni cambia nada.
//!
//! Lo segundo falta (etapa 4): Linux deja mover lo que está abierto, así que habrá que buscarlo en `/proc`.

use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

use rustix::fs::{accessat, Access as Want, AtFlags, CWD};
use rustix::io::Errno;
use rustix::process::geteuid;

use crate::core::busy::Access;

/// ¿Se puede leer `path`? (Si está abierto aún no se sabe.) Lo que ya no existe cuenta como libre.
pub fn access(path: &Path) -> Access {
    let want = if path.is_dir() { Want::READ_OK | Want::EXEC_OK } else { Want::READ_OK };
    if allowed(path, want) { Access::Free } else { Access::Denied }
}

/// ¿Dejaría Linux cambiarle el nombre a la carpeta `path`? El nombre es de la que la contiene; si esa es de todos, como
/// `/tmp`, solo deja al dueño.
pub fn may_rename(path: &Path) -> bool {
    const STICKY: u32 = 0o1000;
    let Some(parent) = path.parent() else { return false };
    let me = geteuid().as_raw();
    let mine = match (fs::metadata(parent), fs::symlink_metadata(path)) {
        (Ok(p), Ok(it)) => p.mode() & STICKY == 0 || me == 0 || me == p.uid() || me == it.uid(),
        _ => true,
    };
    // Al cambiar de carpeta se reescribe su «..»: también hace falta poder escribir en ella.
    mine && may_create_in(parent) && allowed(path, Want::WRITE_OK)
}

/// ¿Dejaría Linux crear carpetas dentro de `dir`?
pub fn may_create_in(dir: &Path) -> bool {
    allowed(dir, Want::WRITE_OK | Want::EXEC_OK)
}

/// Solo cuentan como que no la falta de permiso y un disco que no deja escribir: lo demás ya se mira aparte.
fn allowed(path: &Path, want: Want) -> bool {
    !matches!(accessat(CWD, path, want, AtFlags::EACCESS), Err(Errno::ACCESS | Errno::PERM | Errno::ROFS))
}

/// Procesos que tienen abierto `path`. Falta (etapa 4).
pub fn users_of(_path: &Path) -> Vec<u32> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::safe_fs::test_util::{precious_dir, TempDir};
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn permissions_are_known_before_trying() {
        if geteuid().is_root() {
            return; // al administrador se le deja todo
        }
        let tmp = TempDir::new();
        let (dir, file) = precious_dir(tmp.path());
        let set = |p: &Path, mode| fs::set_permissions(p, fs::Permissions::from_mode(mode)).unwrap();
        assert!(access(&file) == Access::Free && access(&dir) == Access::Free && may_rename(&dir) && may_create_in(&dir));
        assert_eq!(access(&dir.join("no-existe")), Access::Free);
        set(&file, 0o000);
        assert_eq!(access(&file), Access::Denied);
        set(&dir, 0o500);
        assert!(!may_create_in(&dir) && !may_rename(&dir) && !may_rename(&dir.join("x")));
        set(&dir, 0o700);
        // De otro, dentro de una carpeta de todos.
        assert!(!may_rename(Path::new("/tmp")) && !may_rename(Path::new("/etc")));
    }
}
