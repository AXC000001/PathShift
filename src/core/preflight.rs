//! Paso 0 de "Mover y enlazar": comprobaciones de SOLO LECTURA.
//!
//! Produce un `Plan`. La simulación lo muestra tal cual y la ejecución
//! (`mover::execute`) ejecuta exactamente esos pasos. Aquí no se escribe nada.

mod paths;
mod places;
mod source;
mod target;
#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64};

use crate::tr;
use super::{count, detector, human_bytes, LinkKind};
use super::busy::{self, Busy};
use super::i18n::t;
use super::journal::Stage;
use super::place::{self, Drive};
use super::sys;

/// Sufijo con el que se aparta el original hasta que el usuario libere espacio.
pub use super::safe_fs::BACKUP_SUFFIX;

pub use paths::{clean_path, dest_in_folder};
pub(crate) use paths::{is_inside, path_key, same_path, with_suffix};
pub use super::sys::paths::drive_label;
pub(crate) use super::sys::paths::{strip_verbatim, verbatim};
use super::sys::paths::{full_path, same_disk};
use places::check_places;
pub(crate) use places::Protected;
use source::{check_cloud, check_source, permission_advice, scan_source};
pub use target::space_needed;
use target::{check_copy, check_dest, check_drives, check_kind, forecast, share_space};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Level {
    Ok,
    Warn,
    Block,
}

#[derive(Debug)]
pub struct Check {
    pub level: Level,
    pub msg: String,
}

#[derive(Debug, Default)]
pub struct Scan {
    pub bytes: u64,
    pub files: u64,
    pub dirs: u64,
    pub links: u64,
    /// El archivo más grande.
    pub largest: (u64, PathBuf),
    /// Archivos que solo están en la nube.
    pub online: u64,
}

/// Cada paso, en el orden en que van.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[repr(u8)]
pub enum StepKind {
    Folder,
    /// Copiar o, en el mismo disco, mover.
    Copy,
    Check,
    Aside,
    Link,
    CheckLink,
    /// Qué pasa con el original.
    Original,
}

impl StepKind {
    pub const ALL: [StepKind; 7] = [StepKind::Folder, StepKind::Copy, StepKind::Check, StepKind::Aside, StepKind::Link, StepKind::CheckLink, StepKind::Original];

    /// El que está en marcha en esa etapa del motor. `None` si es de volver atrás: el último
    /// visto es el que falló.
    pub fn of(stage: Stage) -> Option<Self> {
        Some(match stage {
            Stage::CreatingParent => StepKind::Folder,
            Stage::Copying | Stage::Moving => StepKind::Copy,
            Stage::Verifying | Stage::RenamingCopy => StepKind::Check,
            Stage::SettingAside => StepKind::Aside,
            Stage::Linking => StepKind::Link,
            Stage::VerifyingLink => StepKind::CheckLink,
            Stage::Done => StepKind::Original,
            _ => return None,
        })
    }
}

/// Un paso de lo que se hará: qué, y dónde o cómo.
#[derive(Debug, Clone)]
pub struct Step {
    pub kind: StepKind,
    pub title: String,
    pub detail: String,
}

/// Lo que necesita el ejecutor: rutas ya normalizadas.
#[derive(Debug, Clone)]
pub struct MoveSpec {
    pub source: PathBuf,
    pub dest: PathBuf,
    pub same_volume: bool,
}

#[derive(Debug, Default)]
pub struct Plan {
    pub checks: Vec<Check>,
    /// Pasos que se ejecutarían, en orden. Vacío si algo bloquea.
    pub steps: Vec<Step>,
    pub scan: Option<Scan>,
    /// Solo presente si no hay bloqueos.
    pub spec: Option<MoveSpec>,
    /// Si el destino ya existe: un nombre libre junto a él para proponer
    /// («Google» -> «Google (x86)» o «Google (2)»).
    pub free_dest: Option<PathBuf>,
    /// Cómo quedan los dos discos (solo entre discos distintos, si se pudo medir).
    pub space: Option<SpaceForecast>,
    /// Lo que está abierto dentro, o los programas de la carpeta que están en marcha.
    pub busy: Option<Busy>,
    /// Falta un permiso que PathShift tendría como administrador.
    pub needs_admin: bool,
}

/// Espacio libre de cada disco ahora y después de mover.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpaceForecast {
    pub source_drive: String,
    pub source_free: u64,
    pub dest_drive: String,
    pub dest_free: u64,
    pub bytes: u64,
}

impl SpaceForecast {
    /// Libre en el origen cuando se libere el respaldo (`.bak`).
    pub fn source_after(&self) -> u64 {
        self.source_free.saturating_add(self.bytes)
    }
    /// Libre en el destino tras copiar.
    pub fn dest_after(&self) -> u64 {
        self.dest_free.saturating_sub(self.bytes)
    }
}

impl Plan {
    pub fn can_execute(&self) -> bool {
        !self.checks.iter().any(|c| c.level == Level::Block)
    }
    fn push(&mut self, level: Level, msg: impl Into<String>) {
        self.checks.push(Check {
            level,
            msg: msg.into(),
        });
    }
    fn ok(&mut self, msg: impl Into<String>) {
        self.push(Level::Ok, msg);
    }
    fn warn(&mut self, msg: impl Into<String>) {
        self.push(Level::Warn, msg);
    }
    fn block(&mut self, msg: impl Into<String>) {
        self.push(Level::Block, msg);
    }
    /// Lo impiden los permisos de Windows.
    fn deny(&mut self, msg: impl Into<String>) {
        self.block(msg);
        self.needs_admin = !detector::is_admin();
    }
    /// Lo impide algo de fuera de esta carpeta (p. ej. otra de la misma lista).
    pub fn refuse(&mut self, msg: String) {
        self.block(msg);
        self.steps.clear();
        self.spec = None;
    }
}

/// Opciones del modo experto que afectan a las comprobaciones.
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Options {
    /// Permitir subcarpetas de Program Files / ProgramData (no sus raíces ni
    /// los componentes de Windows que hay dentro).
    pub allow_program_dirs: bool,
    /// Quitar el original al terminar, en vez de guardarlo como respaldo.
    pub no_backups: bool,
    /// Lo que se quite se borra para siempre, sin pasar por la Papelera.
    pub permanent: bool,
}

/// Revisa todo lo necesario para mover `source` a `dest` y enlazar, sin tocar nada.
/// `progress` cuenta los archivos analizados (para mostrar avance en la UI).
pub fn build_plan(
    source: &Path,
    dest: &Path,
    kind: LinkKind,
    opts: Options,
    progress: &AtomicU64,
) -> Plan {

    build_plan_until(source, dest, kind, opts, progress, &AtomicBool::new(false))
}

/// Como `build_plan`, y se deja a medias si `stop` (entonces el plan no vale).
pub fn build_plan_until(
    source: &Path,
    dest: &Path,
    kind: LinkKind,
    opts: Options,
    progress: &AtomicU64,
    stop: &AtomicBool,
) -> Plan {

    let mut plan = Plan::default();

    let (Some(source), Some(dest)) = (full_path(source), full_path(dest)) else {
        plan.block(t(r"Las rutas deben ser completas, con letra de unidad (ej: C:\..., D:\...).", r"Paths must be complete, with a drive letter (e.g. C:\..., D:\...)."));
        return plan;
    };
    if source.parent().is_none() || dest.parent().is_none() {
        plan.block(t("No se puede usar la raíz de una unidad como origen o destino.", "A drive root cannot be used as source or destination."));
        return plan;
    }

    // El registro se guarda como texto: con un nombre que no lo es, no se podría apuntar ni deshacer.
    if source.to_str().is_none() || dest.to_str().is_none() {
        plan.block(t("El nombre de la carpeta tiene signos dañados y PathShift no puede apuntarlo. Cámbiale el nombre primero.", "The folder name has damaged characters and PathShift cannot write it down. Rename it first."));
        return plan;
    }
    if !(sys::MOVES || cfg!(test)) {
        plan.block(t("PathShift todavía no puede mover carpetas en Linux.", "PathShift cannot move folders on Linux yet."));
    }

    check_places(&mut plan, &source, &dest, opts);
    if let Some(inside) = sys::disks::mounted_inside(&source) {
        plan.block(tr!(
            "Hay otro disco conectado en {}. PathShift no mueve una carpeta con un disco dentro: desconéctalo antes.",
            "There is another drive connected at {}. PathShift does not move a folder with a drive inside: disconnect it first.",
            inside.display()
        ));
    }

    let source_ok = check_source(&mut plan, &source);
    if source_ok && !busy::may_rename(&source) {
        // Es el último paso: mejor saberlo antes de copiar varios GB.
        plan.deny(tr!(
            "Windows no te deja cambiar el nombre de {}. Hace falta para poner el enlace en su lugar. {}",
            "Windows does not let you rename {}. That is needed to put the link in its place. {}",
            source.display(),
            permission_advice()
        ));
    }
    let dest_anchor = check_dest(&mut plan, &source, &dest);
    check_kind(&mut plan, kind);

    let same_volume = same_disk(&source, &dest);
    let (from, to) = (Drive::of(&source), Drive::of(&dest).filter(|_| !same_volume));
    check_drives(&mut plan, from.as_ref(), to.as_ref(), kind);
    check_cloud(&mut plan, &source, &dest, &place::cloud_folders());
    if same_volume {
        plan.warn(t(
            "Origen y destino están en el mismo disco: se moverá al instante, \
             pero no se liberará espacio.",
            "Source and destination are on the same drive: it will move instantly, \
             but no space will be freed.",
        ));
    } else if share_space(&source, &dest) {
        plan.warn(t(
            "Origen y destino son partes del mismo disco: hay que copiar, pero no se liberará espacio.",
            "Source and destination are parts of the same drive: it has to be copied, but no space will be freed.",
        ));
    }

    // Si ya hay algo que bloquea (ruta prohibida, destino ocupado…) no se recorre
    // la carpeta: podría ser enorme (p. ej. el perfil entero) y no se va a mover.
    if source_ok && plan.can_execute() {
        let scan = scan_source(&mut plan, &source, same_volume, progress, stop);
        if let (false, Some(anchor)) = (same_volume, &dest_anchor) {
            forecast(&mut plan, &source, &dest, anchor, scan.bytes);
            check_copy(&mut plan, &scan, to.as_ref(), place::battery());
        }
        plan.scan = Some(scan);
    }

    // Lo que ya está abierto lo detecta `scan_source`; esto es para lo que se
    // abra después, durante la copia.
    plan.warn(close_first(false));

    if plan.can_execute() {
        plan.steps = build_steps(
            &source,
            &dest,
            kind,
            same_volume,
            plan.scan.as_ref(),
            dest_anchor.as_deref(),
            opts,
        );
        plan.spec = Some(MoveSpec {
            source,
            dest,
            same_volume,
        });
    }
    plan
}

/// El consejo de siempre antes de copiar. `many`: son varias carpetas.
pub fn close_first(many: bool) -> &'static str {
    if many {
        t(
            "Cierra las aplicaciones que usan estas carpetas (mira también junto al reloj). Si algo \
             abre una durante la copia, PathShift la dejará como estaba.",
            "Close the applications that use these folders (also check next to the clock). If \
             something opens one during the copy, PathShift will leave it as it was.",
        )
    } else {
        t(
            "Cierra la aplicación que usa esta carpeta (mira también junto al reloj). Si algo \
             la abre durante la copia, PathShift dejará todo como estaba.",
            "Close the application that uses this folder (also check next to the clock). If \
             something opens it during the copy, PathShift will leave everything as it was.",
        )
    }
}

fn build_steps(
    source: &Path,
    dest: &Path,
    kind: LinkKind,
    same_volume: bool,
    scan: Option<&Scan>,
    anchor: Option<&Path>,
    opts: Options,
) -> Vec<Step> {

    let mut steps = Vec::new();

    let mut step = |kind, title: &str, detail: String| steps.push(Step { kind, title: title.to_owned(), detail });

    if let (Some(parent), Some(anchor)) = (dest.parent(), anchor) {
        if !same_path(parent, anchor) {
            step(StepKind::Folder, t("Crear la carpeta", "Create the folder"), parent.display().to_string());
        }
    }
    if same_volume {
        step(StepKind::Copy, t("Mover la carpeta, sin copiar", "Move the folder, without copying"), dest.display().to_string());
    } else {
        let (files, bytes) = scan.map_or((0, 0), |s| (s.files, s.bytes));
        let title = tr!("Copiar {} ({})", "Copy {} ({})", count(files, t("archivo", "file"), t("archivos", "files")), human_bytes(bytes));
        step(StepKind::Copy, &title, dest.display().to_string());
        step(StepKind::Check, t("Comprobar la copia", "Check the copy"), t("Mismos archivos y mismo tamaño.", "Same files and same size.").to_owned());
        step(StepKind::Aside, t("Apartar el original", "Set the original aside"), with_suffix(source, BACKUP_SUFFIX).display().to_string());
    }
    step(StepKind::Link, &tr!("Poner el enlace ({})", "Place the link ({})", kind.name()), source.display().to_string());
    step(StepKind::CheckLink, t("Comprobar el enlace", "Check the link"), t("Si falla, todo vuelve a su lugar.", "If it fails, everything goes back to its place.").to_owned());
    if !same_volume {
        match (opts.no_backups, opts.permanent) {
            (true, true) => step(StepKind::Original, t("Borrar el original", "Delete the original"), t("Para siempre, sin Papelera.", "Forever, without the Recycle Bin.").to_owned()),
            (true, false) => step(StepKind::Original, t("Mandar el original a la Papelera", "Send the original to the Recycle Bin"), t("Al vaciarla recuperas el espacio.", "Emptying it gives the space back.").to_owned()),
            (false, _) => step(StepKind::Original, t("Dejar el original de respaldo", "Keep the original as a backup"), t("Hasta que pulses «Liberar».", "Until you press «Free».").to_owned()),
        }
    }
    steps
}
