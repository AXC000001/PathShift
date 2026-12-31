//! Las carpetas de Linux y las del usuario: cuáles no se tocan, dónde van los datos y los atajos de fábrica.

use std::path::{Path, PathBuf};

use super::desktop::language;
use super::paths::real;
use crate::core::data_dir;
use crate::core::i18n::Lang;
use crate::core::preflight::{Options, Protected};
use crate::core::settings::Shortcut;

/// Del sistema, con todo lo que llevan dentro.
const SYSTEM: [&str; 24] = [
    "/bin", "/boot", "/dev", "/efi", "/etc", "/gnu", "/lib", "/lib32", "/lib64", "/libx32", "/lost+found", "/nix", "/ostree", "/proc", "/root", "/run",
    "/sbin", "/snap", "/srv", "/sys", "/sysroot", "/usr", "/var", "/.snapshots",
];
/// Lo de dentro de estas sí es del usuario: los discos que abre el escritorio y, en algunos Linux, las casas.
const OPEN: [&str; 4] = ["/run/media", "/var/home", "/var/mnt", "/var/tmp"];

fn home() -> Option<PathBuf> {
    std::env::var_os("HOME").map(PathBuf::from).filter(|p| p.is_absolute())
}

/// Una de las carpetas que el escritorio deja cambiar de sitio; si no, la de siempre dentro de la casa.
fn xdg(var: &str, usual: &str) -> Option<PathBuf> {
    std::env::var_os(var).map(PathBuf::from).filter(|p| p.is_absolute()).or_else(|| Some(home()?.join(usual)))
}

/// Donde los programas guardan sus ajustes (`~/.config`).
pub fn config_dir() -> Option<PathBuf> {
    xdg("XDG_CONFIG_HOME", ".config")
}

/// Donde los programas guardan sus datos (`~/.local/share`).
pub fn data_home() -> Option<PathBuf> {
    xdg("XDG_DATA_HOME", ".local/share")
}

/// Carpeta de datos (`~/.local/share/PathShift`).
pub fn data_dir() -> Option<PathBuf> {
    Some(data_home()?.join("PathShift"))
}

/// La Papelera del usuario (`~/.local/share/Trash`). Solo sirve para lo de su mismo disco.
pub fn trash() -> Option<PathBuf> {
    Some(data_home()?.join("Trash"))
}

/// Las carpetas de OneDrive de este usuario (la del programa libre que lo trae a Linux).
pub fn cloud_folders() -> Vec<PathBuf> {
    home().map(|h| h.join("OneDrive")).filter(|p| p.is_dir()).into_iter().collect()
}

/// Donde se instalan programas aparte de los del sistema.
pub fn program_roots() -> Vec<PathBuf> {
    vec!["/opt".into()]
}

/// La carpeta del sistema a la que pertenece `p`, si es de una.
fn system_root(p: &Path) -> Option<&'static Path> {
    if OPEN.iter().any(|o| p.starts_with(o) && p != Path::new(o)) {
        return None;
    }
    SYSTEM.iter().map(Path::new).find(|s| p.starts_with(s))
}

/// ¿Es un sitio del sistema para conectar un disco? Donde van las casas en algunos Linux, no.
pub fn is_system(p: &Path) -> bool {
    system_root(p).is_some() && !OPEN.iter().any(|o| p == Path::new(o))
}

/// Lo que es del sistema: siempre bloqueado, también si se llega por un enlace.
pub fn system_component(p: &Path, _roots: &[PathBuf]) -> Option<PathBuf> {
    system_root(p).or_else(|| system_root(&real(p))).map(Path::to_path_buf)
}

pub fn protected_paths(opts: Options) -> Vec<Protected> {
    let only = |path: PathBuf| Protected { path, tree: false };
    let whole = |path: PathBuf| Protected { path, tree: true };
    // Modo experto: se permiten subcarpetas de programas, pero nunca la raíz.
    let mut list: Vec<Protected> = program_roots().into_iter().map(|path| Protected { path, tree: !opts.allow_program_dirs }).collect();
    list.extend(["/home", "/media", "/mnt", "/tmp"].map(|p| only(p.into())));
    list.extend(OPEN.map(|p| only(p.into())));
    list.push(only(std::env::temp_dir()));
    if let Some(home) = home() {
        // Las que contienen lo de todos los programas: se mueve la de cada uno.
        list.extend([".cache", ".config", ".local", ".local/bin", ".local/share", ".local/state"].map(|p| only(home.join(p))));
        // Llaves, que piden sus permisos exactos; la Papelera; y los programas Flatpak y Snap, que viven encerrados y no
        // pueden seguir un enlace hacia fuera.
        list.extend([".ssh", ".gnupg", ".local/share/Trash", ".local/share/flatpak", ".var", "snap"].map(|p| whole(home.join(p))));
        list.push(only(home));
    }
    for (var, usual) in [("XDG_CACHE_HOME", ".cache"), ("XDG_CONFIG_HOME", ".config"), ("XDG_DATA_HOME", ".local/share"), ("XDG_STATE_HOME", ".local/state")] {
        list.extend(xdg(var, usual).map(only));
    }
    // Los datos de PathShift, donde van siempre y donde estén ahora.
    list.extend(data_dir().map(whole));
    list.extend(data_dir::current().ok().map(whole));
    list
}

/// Atajos de fábrica: donde los programas guardan lo suyo.
pub fn shortcuts() -> Vec<Shortcut> {
    // Se piden antes de saber el idioma elegido: vale el del sistema.
    let name = |es: &str, en: &str| if language() == Lang::Es { es.to_owned() } else { en.to_owned() };
    let all = [
        (name("Datos", "Data"), xdg("XDG_DATA_HOME", ".local/share")),
        (name("Caché", "Cache"), xdg("XDG_CACHE_HOME", ".cache")),
        (name("Ajustes", "Config"), config_dir()),
    ];
    all.into_iter().filter_map(|(name, path)| Some(Shortcut { name, path: path? })).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::safe_fs::test_util::TempDir;

    #[test]
    fn the_system_is_never_touched_and_the_users_drives_are() {
        for bad in ["/usr", "/usr/share/juego", "/etc/x", "/var", "/var/lib/flatpak/app", "/run", "/run/user/1000", "/run/media", "/var/home", "/boot/efi", "/nix/store"] {
            assert!(system_root(Path::new(bad)).is_some(), "{bad}");
        }
        for good in ["/", "/home/ana/.config/discord", "/run/media/ana/USB", "/var/home/ana/x", "/mnt/datos", "/usrdatos", "/juegos/x"] {
            assert!(system_root(Path::new(good)).is_none(), "{good}");
        }
        assert!(is_system(Path::new("/boot")) && !is_system(Path::new("/var/home")));
    }

    #[test]
    fn the_folders_that_hold_everything_are_blocked_and_each_programs_is_not() {
        use crate::core::preflight::{build_plan, Level};
        let home = home().unwrap();
        let blocked = |source: &Path| {
            let plan = build_plan(source, Path::new("/mnt/datos/x"), crate::core::LinkKind::Symlink, Options::default(), &Default::default());
            plan.checks.iter().any(|c| c.level == Level::Block && ["protegida", "componente", "raíz"].iter().any(|w| c.msg.contains(w)))
        };
        for bad in [".config", ".local/share", ".cache", ".ssh", ".ssh/llaves", ".local/share/Trash/files", ".var/app/juego", ".local/share/PathShift"] {
            assert!(blocked(&home.join(bad)), "{bad}");
        }
        for bad in ["/", "/home", "/usr/share", "/opt", "/opt/juego", "/etc"] {
            assert!(blocked(Path::new(bad)), "{bad}");
        }
        assert!(blocked(&home));
        for good in [".config/discord", ".local/share/Steam", "Juegos"] {
            assert!(!blocked(&home.join(good)), "{good}");
        }
    }

    #[test]
    fn a_link_does_not_hide_a_system_folder() {
        let tmp = TempDir::new();
        let hidden = tmp.path().join("inocente");
        super::super::links::symlink_dir(Path::new("/etc"), &hidden).unwrap();
        assert_eq!(system_component(&hidden.join("algo"), &[]), Some("/etc".into()));
        assert_eq!(system_component(&tmp.path().join("otra"), &[]), None);
    }
}
