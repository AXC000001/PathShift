//! Lo que nunca se toca: Windows, raíces, el perfil, la Store y la carpeta de la app.

use std::path::{Path, PathBuf};

use crate::tr;
use crate::core::data_dir;
use crate::core::i18n::t;
use super::{Options, Plan};
use super::paths::{is_inside, same_path};

/// Que ninguno de los dos sitios sea de Windows, ni uno esté dentro del otro.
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
        } else if let Some(hit) = windows_component(path, &roots) {
            plan.block(tr!(
                "El {role} es un componente de Windows ({}). Esto no se puede mover \
                 ni en modo experto.",
                "The {role} is a Windows component ({}). It cannot be moved, \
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
    if same_path(source, dest) || is_inside(dest, source) || is_inside(source, dest) {
        plan.block(t("Origen y destino no pueden ser la misma carpeta ni estar uno dentro del otro.", "Source and destination cannot be the same folder or be inside each other."));
    }
}

pub(super) struct Protected {
    pub(super) path: PathBuf,
    /// `true`: también todo lo que haya dentro. `false`: solo la carpeta exacta.
    pub(super) tree: bool,
}

/// Program Files (las tres variantes) y ProgramData.
fn program_roots() -> Vec<PathBuf> {
    ["ProgramFiles", "ProgramFiles(x86)", "ProgramW6432", "ProgramData"]
        .into_iter()
        .filter_map(|k| std::env::var_os(k).map(PathBuf::from))
        .collect()
}

/// Subcarpetas de Program Files / ProgramData que son parte de Windows: siempre
/// bloqueadas, aunque el modo experto permita carpetas de programas.
fn windows_component(p: &Path, roots: &[PathBuf]) -> Option<PathBuf> {
    roots.iter().find_map(|root| {
        if !is_inside(p, root) {
            return None;
        }
        // Primera carpeta por debajo de la raíz (is_inside ya compara sin mayúsculas).
        let first = p.components().nth(root.components().count())?;
        let name = first.as_os_str().to_string_lossy().to_lowercase();
        let system = name.starts_with("windows")
            || matches!(
                name.as_str(),
                "common files" | "microsoft" | "internet explorer" | "modifiablewindowsapps" | "packages"
            );
        system.then(|| root.join(first))
    })
}

fn protected_paths(opts: Options) -> Vec<Protected> {
    let env = |k: &str| std::env::var_os(k).map(PathBuf::from);
    let mut list = Vec::new();
    if let Some(path) = env("SystemRoot") {
        list.push(Protected { path, tree: true });
    }
    // Modo experto: se permiten subcarpetas de programas, pero nunca la raíz.
    for path in program_roots() {
        list.push(Protected {
            path,
            tree: !opts.allow_program_dirs,
        });
    }
    for k in ["USERPROFILE", "APPDATA", "LOCALAPPDATA", "TEMP"] {
        if let Some(path) = env(k) {
            list.push(Protected { path, tree: false });
        }
    }
    if let Some(local) = env("LOCALAPPDATA") {
        if let Some(appdata) = local.parent() {
            list.push(Protected {
                path: appdata.to_path_buf(),
                tree: false,
            });
            list.push(Protected {
                path: appdata.join("LocalLow"),
                tree: false,
            });
        }
        // Apps de la Microsoft Store: no toleran enlaces.
        list.push(Protected {
            path: local.join("Packages"),
            tree: true,
        });
        list.push(Protected {
            path: local.join("PathShift"),
            tree: true,
        });
    }
    // La carpeta de datos de PathShift, esté donde esté.
    if let Ok(path) = data_dir::current() {
        list.push(Protected { path, tree: true });
    }
    list
}

/// Bloquea la ruta exacta, lo de dentro (si `tree`) y cualquier carpeta que
/// contenga una ruta protegida (p. ej. `C:\Users` contiene el perfil).
pub(super) fn protected_hit<'a>(p: &Path, list: &'a [Protected]) -> Option<&'a Path> {
    list.iter()
        .find(|x| same_path(p, &x.path) || (x.tree && is_inside(p, &x.path)) || is_inside(&x.path, p))
        .map(|x| x.path.as_path())
}
