//! La carpeta que se mueve: si se puede leer, qué lleva dentro y qué riesgos tiene.

use std::fs::{self, Metadata};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use crate::tr;
use crate::core::{count, detector, human_bytes, place};
use crate::core::busy::{self, Busy};
use crate::core::i18n::{os, t, SYSTEM};
use crate::core::place::Owner;
use crate::core::safe_fs::BACKUP_SUFFIX;
use crate::core::sys::files::{only_online, owner};
use crate::core::sys::links::leaves;
use crate::core::sys::paths::{strip_verbatim, verbatim};
use super::{Plan, Scan};
use super::paths::with_suffix;

/// OneDrive no entra en los enlaces.
pub(super) fn check_cloud(plan: &mut Plan, source: &Path, dest: &Path, clouds: &[PathBuf]) {
    if place::in_cloud(source, clouds) {
        plan.warn(t(
            "Esta carpeta está en OneDrive. OneDrive no sigue los enlaces: dejará de guardarla en la nube y puede quitarla de tus otros equipos.",
            "This folder is in OneDrive. OneDrive does not follow links: it will stop saving it to the cloud and may remove it from your other devices.",
        ));
    } else if place::in_cloud(dest, clouds) {
        plan.warn(t(
            "El destino está en OneDrive. Subirá todo a la nube, gastará tu espacio de allí y puede dejar archivos solo en línea, que los programas tardan en abrir.",
            "The destination is in OneDrive. It will upload everything to the cloud, use up your space there and may leave files online only, which programs are slow to open.",
        ));
    }
}

pub(super) fn check_source(plan: &mut Plan, source: &Path) -> bool {
    let meta = match fs::symlink_metadata(source) {
        Ok(m) => m,
        Err(_) => {
            plan.block(tr!("El origen {} no existe.", "The source {} does not exist.", source.display()));
            return false;
        }
    };
    if meta.file_type().is_symlink() {
        plan.block(tr!(
            "El origen {} ya es un enlace (¿ya se movió antes?).", "The source {} is already a link (was it moved before?).",
            source.display()
        ));
        return false;
    }
    if !meta.is_dir() {
        plan.block(t("El origen es un archivo; por ahora solo se pueden mover carpetas.", "The source is a file; for now only folders can be moved."));
        return false;
    }
    let bak = with_suffix(source, BACKUP_SUFFIX);
    if fs::symlink_metadata(&bak).is_ok() {
        plan.block(tr!(
            "Ya existe {} de una operación anterior. Revísalo antes de continuar.", "{} already exists from a previous operation. Check it before continuing.",
            bak.display()
        ));
    }
    plan.ok(tr!("Origen: {} es una carpeta real.", "Source: {} is a real folder.", source.display()));
    true
}

/// Programas que sabemos que se llevan mal con estar detrás de un enlace.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Risk {
    /// Los navegadores atan sesiones y contraseñas a la ruta de su programa.
    Browser,
    /// Algunos antitrampas se niegan a arrancar si sus archivos están enlazados.
    AntiCheat,
}

/// ¿Este nombre de archivo o carpeta delata un programa con riesgo conocido?
fn risk_of(name: &std::ffi::OsStr) -> Option<Risk> {
    let name = name.to_string_lossy().to_lowercase();
    match name.as_str() {
        "chrome.exe" | "msedge.exe" | "brave.exe" | "firefox.exe" | "opera.exe"
        | "vivaldi.exe" => Some(Risk::Browser),
        "easyanticheat" | "easyanticheat_eos" | "battleye" | "riot vanguard"
        | "start_protected_game.exe" | "vgc.exe" => Some(Risk::AntiCheat),
        _ => None,
    }
}

fn warn_risks(plan: &mut Plan, risks: &[(Risk, PathBuf)]) {
    for (risk, path) in risks {
        plan.warn(match risk {
            Risk::Browser => tr!(
                "Aquí hay un navegador ({}). Los navegadores atan tus sesiones y contraseñas \
                 guardadas a la ubicación de su programa: al moverlo es muy probable que se \
                 cierren todas tus sesiones, y sus actualizaciones pueden fallar. Si algo va \
                 mal, «Deshacer» en Mis enlaces lo devuelve a su sitio.",
                "There is a web browser here ({}). Browsers tie your sessions and saved \
                 passwords to the location of their program: moving it will very likely \
                 sign you out everywhere, and its updates may fail. If something goes \
                 wrong, «Undo» in My links puts it back.",
                path.display()
            ),
            Risk::AntiCheat => tr!(
                "Aquí hay un sistema antitrampas ({}). Algunos (EasyAntiCheat, BattlEye, \
                 Vanguard) no dejan arrancar el juego si sus archivos están detrás de un \
                 enlace. Si el juego deja de abrir, usa «Deshacer» en Mis enlaces.",
                "There is an anti-cheat system here ({}). Some (EasyAntiCheat, BattlEye, \
                 Vanguard) refuse to start the game if their files are behind a \
                 link. If the game stops opening, use «Undo» in My links.",
                path.display()
            ),
        });
    }
}

/// Qué hacer cuando lo que falta es permiso.
pub(super) fn permission_advice() -> &'static str {
    os!(
        if detector::is_admin() {
            t(
                "Ni siquiera como administrador: suele ser de Windows o de un programa protegido. Lo mejor es dejar esta carpeta donde está.",
                "Not even as administrator: it usually belongs to Windows or a protected program. It is best to leave this folder where it is.",
            )
        } else {
            t(
                "Suele ser de un programa instalado para todo el equipo. Puedes abrir PathShift como administrador o dejar esta carpeta donde está.",
                "It usually belongs to a program installed for the whole computer. You can open PathShift as administrator or leave this folder where it is.",
            )
        },
        // Con permisos de administrador lo copiado sería suyo, y el programa dejaría de poder usarlo.
        t(
            "Suele ser del sistema, de otro usuario o de un programa protegido. Lo mejor es dejar esta carpeta donde está.",
            "It usually belongs to the system, to another user or to a protected program. It is best to leave this folder where it is.",
        )
    )
}

/// `same_volume`: no se copia nada, así que no hace falta poder leer los archivos.
pub(super) fn scan_source(plan: &mut Plan, source: &Path, same_volume: bool, progress: &AtomicU64, stop: &AtomicBool) -> Scan {
    let mut scan = Scan::default();
    let mut links = Vec::new();
    let mut unreadable = Vec::new();
    // Primer hallazgo de cada riesgo (la propia carpeta también cuenta).
    let mut risks: Vec<(Risk, PathBuf)> = Vec::new();
    let mut note_risk = |name: Option<&std::ffi::OsStr>, path: &Path| {
        if let Some(r) = name.and_then(risk_of) {
            if !risks.iter().any(|(seen, _)| *seen == r) {
                risks.push((r, strip_verbatim(path)));
            }
        }
    };
    note_risk(source.file_name(), source);
    // Lo que está abierto impide apartar el original: mejor saberlo antes de copiar.
    let mut open = Vec::new();
    let mut readable = |path: &Path| match busy::access(path) {
        busy::Access::Open => {
            busy::note(&mut open, path);
            true
        }
        // Una carpeta que no se puede leer ya la cuenta el recorrido.
        access => access != busy::Access::Denied,
    };
    let whole = verbatim(source);
    readable(&whole);

    // follow_links(false): nunca se entra en enlaces internos.
    for entry in busy::walk(&whole).min_depth(1) {
        if stop.load(Ordering::Relaxed) {
            plan.block("");
            return scan;
        }
        let entry = match entry {
            Ok(e) => e,
            Err(e) => {
                unreadable.push(strip_verbatim(e.path().unwrap_or(source)));
                continue;
            }
        };
        note_risk(Some(entry.file_name()), entry.path());
        let ft = entry.file_type();
        if ft.is_symlink() {
            links.push(strip_verbatim(entry.path()));
        } else if ft.is_dir() {
            scan.dirs += 1;
            readable(entry.path());
            note_owner(&mut scan, entry.path(), entry.metadata().ok());
        } else {
            scan.files += 1;
            let can_read = readable(entry.path()) || same_volume;
            let meta = entry.metadata();
            note_owner(&mut scan, entry.path(), meta.as_ref().ok().cloned());
            scan.online += u64::from(meta.as_ref().is_ok_and(only_online));
            let size = meta.map(|m| m.len());
            if size.as_ref().is_ok_and(|n| *n > scan.largest.0) {
                scan.largest = (*size.as_ref().unwrap_or(&0), entry.path().to_path_buf());
            }
            scan.bytes += size.as_ref().map_or(0, |n| *n);
            if size.is_err() || !can_read {
                unreadable.push(strip_verbatim(entry.path()));
            }
            progress.fetch_add(1, Ordering::Relaxed);
        }
    }

    // Donde se puede saber todo de una vez.
    open.extend(busy::all_open(source).unwrap_or_default());
    warn_risks(plan, &risks);
    tell_busy(plan, source, open);
    scan.links = links.len() as u64;
    tell_contents(plan, &scan, &links, &unreadable);
    let lost = |link: &&PathBuf| link.strip_prefix(source).is_ok_and(|inside| fs::read_link(link).is_ok_and(|to| leaves(inside, &to)));
    if let Some(link) = links.iter().find(lost) {
        plan.warn(tr!(
            "Hay enlaces que buscan algo de fuera a partir de su sitio (p. ej. {}). En otro lugar no lo encontrarán. Si un programa falla, usa «Deshacer» en Mis enlaces.",
            "Some links look for something outside starting from their own place (e.g. {}). They will not find it from another one. If a program fails, use «Undo» in My links.",
            link.display()
        ));
    }
    scan
}

/// Lo que no es nuestro: sin ser administrador, su copia sí lo sería.
fn note_owner(scan: &mut Scan, path: &Path, meta: Option<Metadata>) {
    let first = match meta.as_ref().map(owner) {
        Some(Owner::System) => &mut scan.of_system,
        Some(Owner::Other) => &mut scan.of_other,
        _ => return,
    };
    first.get_or_insert_with(|| strip_verbatim(path));
}

/// Lo que está abierto dentro (bloquea) o, si no hay nada, los programas de la carpeta en marcha (avisa).
fn tell_busy(plan: &mut Plan, source: &Path, open: Vec<PathBuf>) {
    if let Some(busy) = busy::confirm(source, open) {
        plan.block(busy.explain());
        plan.busy = Some(busy);
    } else {
        let running = busy::running_inside(source);
        if !running.is_empty() {
            plan.warn(tr!(
                "Hay programas de esta carpeta en marcha: {}. Ciérralos antes de mover.",
                "Programs from this folder are running: {}. Close them before moving.",
                busy::names(&running)
            ));
            plan.busy = Some(Busy { programs: running, ..Default::default() });
        }
    }
}

/// Si se pudo leer todo y qué hay dentro.
fn tell_contents(plan: &mut Plan, scan: &Scan, links: &[PathBuf], unreadable: &[PathBuf]) {
    if let Some(first) = unreadable.first() {
        plan.deny(tr!(
            "{SYSTEM} no deja leer {} (p. ej. {}). {}",
            "{SYSTEM} does not allow reading {} (e.g. {}). {}",
            count(unreadable.len() as u64, t("elemento", "item"), t("elementos", "items")),
            first.display(),
            permission_advice()
        ));
    } else {
        plan.ok(tr!(
            "Se pudo leer todo: {}, {}.", "Everything could be read: {}, {}.",
            count(scan.files, t("archivo", "file"), t("archivos", "files")),
            human_bytes(scan.bytes)
        ));
    }
    if let Some(first) = links.first() {
        plan.warn(tr!(
            "Contiene {} (p. ej. {}). Se copiarán como enlaces, sin copiar su contenido.", "It contains {} (e.g. {}). They will be copied as links, without copying their content.",
            count(links.len() as u64, t("enlace interno", "internal link"), t("enlaces internos", "internal links")),
            first.display()
        ));
    }
}
