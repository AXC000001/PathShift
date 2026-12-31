//! Lo que nunca se toca: el sistema, raíces, la carpeta del usuario, los programas instalados y la carpeta de la app.

use std::path::{Path, PathBuf};

use crate::tr;
use crate::core::i18n::{t, SYSTEM};
use crate::core::sys::paths::holds;
use crate::core::sys::places::{program_roots, protected_paths, system_component};
use super::{Options, Plan};
use super::paths::{is_inside, same_path};

/// Que ninguno de los dos sitios sea del sistema, ni uno esté dentro del otro.
pub(super) fn check_places(plan: &mut Plan, source: &Path, dest: &Path, opts: Options) {
    let protected = protected_paths(opts);
    let roots = program_roots();
    for (role, path) in [(t("origen", "source"), source), (t("destino", "destination"), dest)] {
        if let Some(hit) = protected_hit(path, &protected) {
            plan.block(tr!(
                "El {role} toca una carpeta protegida del sistema ({}). \
                 Elige la carpeta concreta de una aplicación.",
                "The {role} touches a protected system folder ({}). \
                 Choose the specific folder of an application.",
                hit.display()
            ));
        } else if let Some(hit) = system_component(path, &roots) {
            plan.block(tr!(
                "El {role} es un componente de {SYSTEM} ({}). Esto no se puede mover \
                 ni en modo experto.",
                "The {role} is a {SYSTEM} component ({}). It cannot be moved, \
                 not even in expert mode.",
                hit.display()
            ));
        } else if opts.allow_program_dirs && roots.iter().any(|r| is_inside(path, r)) {
            plan.warn(tr!(
                "\u{E2DE} El {role} está en una carpeta de programas. Algunos programas, \
                 actualizaciones o antivirus pueden fallar con un enlace ahí.",
                "\u{E2DE} The {role} is in a program folder. Some programs, \
                 updates or antivirus software may fail with a link there."
            ));
        }
    }
    if same_path(source, dest) || is_inside(dest, source) || is_inside(source, dest) || holds(source, dest) || holds(dest, source) {
        plan.block(t("Origen y destino no pueden ser la misma carpeta ni estar uno dentro del otro.", "Source and destination cannot be the same folder or be inside each other."));
    }
}

pub(crate) struct Protected {
    pub(crate) path: PathBuf,
    /// `true`: también todo lo que haya dentro. `false`: solo la carpeta exacta.
    pub(crate) tree: bool,
}

/// Bloquea la ruta exacta, lo de dentro (si `tree`) y cualquier carpeta que
/// contenga una ruta protegida (p. ej. `C:\Users` contiene el perfil).
pub(super) fn protected_hit<'a>(p: &Path, list: &'a [Protected]) -> Option<&'a Path> {
    list.iter()
        .find(|x| same_path(p, &x.path) || (x.tree && is_inside(p, &x.path)) || is_inside(&x.path, p) || holds(p, &x.path) || (x.tree && holds(&x.path, p)))
        .map(|x| x.path.as_path())
}
