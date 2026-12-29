//! Paso 0 de "Mover y enlazar": comprobaciones de SOLO LECTURA.
//!
//! Produce un `Plan`. La simulación lo muestra tal cual y la ejecución
//! (`mover::execute`) ejecuta exactamente esos pasos. Aquí no se escribe nada.

use std::fs;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::MetadataExt;
use std::path::{Component, Path, PathBuf, Prefix};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use super::i18n::t;
use super::journal::Stage;
use super::busy::Busy;
use super::place::{self, Drive, Plug};
use super::{busy, count, detector, human_bytes, safe_fs, LinkKind};
use crate::tr;

/// Sufijo con el que se aparta el original hasta que el usuario libere espacio.
pub use super::safe_fs::BACKUP_SUFFIX;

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

/// «C:» de `C:\Users\…` (vacío si la ruta no empieza por una unidad).
pub fn drive_label(p: &Path) -> String {
    match strip_verbatim(p).components().next() {
        Some(Component::Prefix(pre)) if matches!(pre.kind(), Prefix::Disk(_)) => {
            pre.as_os_str().to_string_lossy().to_uppercase()
        }
        _ => String::new(),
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

    check_places(&mut plan, &source, &dest, opts);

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

    let same_volume = volume(&source) == volume(&dest);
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

/// Lo que el disco de origen o el de destino (`None`: es el mismo) no admiten.
fn check_drives(plan: &mut Plan, from: Option<&Drive>, to: Option<&Drive>, kind: LinkKind) {
    if let Some(d) = from.filter(|d| !d.links) {
        plan.block(tr!(
            "En {} no se pueden crear enlaces: su formato es {}. Hace falta que ese disco sea NTFS.",
            "Links cannot be created on {}: its format is {}. That drive has to be NTFS.",
            d.name,
            d.system
        ));
    }
    let Some(to) = to else { return };
    match to.plug {
        Plug::Inside => {}
        Plug::External => plan.warn(tr!(
            "{} se puede desconectar. Mientras no esté, los programas que usen esta carpeta no la encontrarán. No lo quites con uno de ellos abierto.",
            "{} can be unplugged. While it is not there, the programs that use this folder will not find it. Do not remove it with one of them open.",
            to.name
        )),
        Plug::Network if kind == LinkKind::Junction => plan.block(tr!(
            "{} es una unidad de red y una Junction no puede apuntar a ella. Elige un disco de esta PC.",
            "{} is a network drive and a Junction cannot point to it. Choose a drive of this computer.",
            to.name
        )),
        Plug::Network => plan.warn(tr!(
            "{} es una unidad de red. Sin conexión, los programas que usen esta carpeta no la encontrarán, y algunos no admiten trabajar así.",
            "{} is a network drive. Without a connection, the programs that use this folder will not find it, and some do not support working like this.",
            to.name
        )),
    }
    // De una unidad de red no se sabe bien qué guarda por debajo.
    if !to.links && to.plug != Plug::Network {
        plan.warn(tr!(
            "{} tiene formato {}, no NTFS. No guarda los permisos de los archivos, y algunos programas pueden notarlo.",
            "{} is formatted as {}, not NTFS. It does not keep file permissions, and some programs may notice.",
            to.name,
            to.system
        ));
    }
}

/// OneDrive no entra en los enlaces.
fn check_cloud(plan: &mut Plan, source: &Path, dest: &Path, clouds: &[PathBuf]) {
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

/// Lo que puede fallar al copiar a otro disco, según lo que hay dentro. `battery`: lo que queda, sin enchufar.
fn check_copy(plan: &mut Plan, scan: &Scan, to: Option<&Drive>, battery: Option<u8>) {
    const LOW_BATTERY: u8 = 50;
    if let Some(d) = to {
        if d.too_big(scan.largest.0) {
            plan.block(tr!(
                "{} tiene formato FAT32 y no admite archivos de 4 GB o más. {} ocupa {}.",
                "{} is formatted as FAT32 and does not take files of 4 GB or more. {} takes {}.",
                d.name,
                strip_verbatim(&scan.largest.1).display(),
                human_bytes(scan.largest.0)
            ));
        }
        if !d.links && scan.links > 0 && d.plug != Plug::Network {
            plan.block(tr!(
                "Dentro hay enlaces y {} no puede guardarlos: su formato es {}. Elige un disco NTFS.",
                "There are links inside and {} cannot store them: its format is {}. Choose an NTFS drive.",
                d.name,
                d.system
            ));
        }
    }
    if scan.online > 0 {
        plan.warn(tr!(
            "Hay archivos que solo están en la nube: {}. Para copiarlos, Windows tiene que descargarlos antes. Hace falta internet y puede tardar.",
            "Some files are only in the cloud: {}. To copy them, Windows has to download them first. It needs internet and may take a while.",
            scan.online
        ));
    }
    if let Some(left) = battery.filter(|b| *b < LOW_BATTERY) {
        plan.warn(tr!(
            "La PC no está enchufada y le queda un {left} % de batería. Conéctala antes de mover: si se apaga a medias, habrá que empezar otra vez.",
            "The computer is not plugged in and has {left} % of battery left. Plug it in before moving: if it turns off halfway, you will have to start again."
        ));
    }
}

/// Que ninguno de los dos sitios sea de Windows, ni uno esté dentro del otro.
fn check_places(plan: &mut Plan, source: &Path, dest: &Path, opts: Options) {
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

/// Si cabe, y cómo quedarán los dos discos.
fn forecast(plan: &mut Plan, source: &Path, dest: &Path, anchor: &Path, bytes: u64) {
    check_space(plan, anchor, bytes);
    if let (Some(source_free), Some(dest_free)) = (free_space(source), free_space(anchor)) {
        plan.space = Some(SpaceForecast {
            source_drive: drive_label(source),
            source_free,
            dest_drive: drive_label(dest),
            dest_free,
            bytes,
        });
    }
}

fn check_source(plan: &mut Plan, source: &Path) -> bool {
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

/// Primer nombre libre junto a `dest`. Primero uno que diga de dónde viene la
/// carpeta («Google (x86)», «Google (Roaming)») y, si no se puede, «X (2)», «X (3)»…
/// Libre = no existe ni él ni su copia parcial. `None` si no hay nombre o están
/// todos ocupados.
pub fn free_dest(source: &Path, dest: &Path) -> Option<PathBuf> {
    let name = dest.file_name()?.to_string_lossy().into_owned();
    let parent_name = |p: &Path| Some(p.parent()?.file_name()?.to_string_lossy().into_owned());
    let origin = parent_name(source)
        // Si el destino está en una carpeta que se llama igual, no aclara nada.
        .filter(|o| !parent_name(dest).is_some_and(|d| d.eq_ignore_ascii_case(o)))
        .map(|o| if o.eq_ignore_ascii_case("Program Files (x86)") { "x86".to_owned() } else { o });
    origin
        .into_iter()
        .chain((2..=99).map(|n: u32| n.to_string()))
        .map(|tag| dest.with_file_name(format!("{name} ({tag})")))
        .find(|p| {
            fs::symlink_metadata(p).is_err()
                && fs::symlink_metadata(with_suffix(p, safe_fs::STAGING_SUFFIX)).is_err()
        })
}

/// Lo que se escribe o pega en una ruta, sin espacios ni las comillas que pone
/// «Copiar como ruta de acceso» del Explorador.
pub fn clean_path(text: &str) -> &str {
    text.trim().trim_matches('"').trim()
}

/// Si `dest` es una carpeta que ya existe, el usuario indicó DÓNDE guardar: se
/// añade el nombre de la carpeta a mover (igual que «Examinar»). Si ya termina en
/// ese nombre no se cambia: ahí el destino está ocupado de verdad.
pub fn dest_in_folder(source: &Path, dest: &Path) -> PathBuf {
    let same_name = |a: &std::ffi::OsStr, b: &std::ffi::OsStr| same_path(Path::new(a), Path::new(b));
    match source.file_name() {
        Some(name)
            if dest.is_absolute() && dest.is_dir() && !dest.file_name().is_some_and(|d| same_name(d, name)) =>
        {
            dest.join(name)
        }
        _ => dest.to_path_buf(),
    }
}

/// Devuelve la carpeta existente más cercana al destino (para medir espacio libre).
fn check_dest(plan: &mut Plan, source: &Path, dest: &Path) -> Option<PathBuf> {
    if fs::symlink_metadata(dest).is_ok() {
        plan.block(tr!(
            "El destino {} ya existe. Indica una ruta nueva: la carpeta se creará.", "The destination {} already exists. Enter a new path: the folder will be created.",
            dest.display()
        ));
        plan.free_dest = free_dest(source, dest);
        return None;
    }
    let staging = with_suffix(dest, safe_fs::STAGING_SUFFIX);
    if fs::symlink_metadata(&staging).is_ok() {
        plan.block(tr!(
            "Ya existe {} de una copia anterior. Revísalo antes de continuar.", "{} already exists from a previous copy. Check it before continuing.",
            staging.display()
        ));
    }
    let Some(anchor) = dest
        .ancestors()
        .skip(1)
        .find(|a| fs::symlink_metadata(a).is_ok())
    else {
        plan.block(t("La unidad de destino no existe.", "The destination drive does not exist."));
        return None;
    };
    if !anchor.is_dir() {
        plan.block(tr!("{} no es una carpeta.", "{} is not a folder.", anchor.display()));
        return None;
    }
    if !busy::may_create_in(anchor) {
        plan.deny(tr!(
            "Windows no te deja guardar en {}. Elige otro lugar o abre PathShift como administrador.",
            "Windows does not let you save in {}. Choose another place or open PathShift as administrator.",
            anchor.display()
        ));
        return None;
    }
    plan.ok(tr!("Destino: {} está libre.", "Destination: {} is free.", dest.display()));
    Some(anchor.to_path_buf())
}

fn check_kind(plan: &mut Plan, kind: LinkKind) {
    match kind {
        LinkKind::Hardlink => plan.block(t(
            "Hardlink solo sirve para archivos sueltos. Para carpetas usa Symlink o Junction.", "Hardlink only works for single files. For folders use Symlink or Junction.",
        )),
        LinkKind::Symlink if !detector::can_create_symlinks() => plan.deny(t(
            "Sin permiso para crear symlinks. Usa Junction, que no lo necesita, activa el Modo de desarrollador o abre PathShift como administrador.",
            "No permission to create symlinks. Use Junction, which does not need it, turn on Developer Mode or open PathShift as administrator.",
        )),
        LinkKind::Symlink => plan.ok(t("Permiso para crear symlinks: sí.", "Permission to create symlinks: yes.")),
        LinkKind::Junction => plan.ok(t("Junction: no requiere permisos especiales.", "Junction: no special permissions needed.")),
    }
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
fn permission_advice() -> &'static str {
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
    }
}

/// `same_volume`: no se copia nada, así que no hace falta poder leer los archivos.
fn scan_source(plan: &mut Plan, source: &Path, same_volume: bool, progress: &AtomicU64, stop: &AtomicBool) -> Scan {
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
        } else {
            scan.files += 1;
            let can_read = readable(entry.path()) || same_volume;
            let meta = entry.metadata();
            scan.online += u64::from(meta.as_ref().is_ok_and(|m| place::only_online(m.file_attributes())));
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

    warn_risks(plan, &risks);
    if let Some(busy) = busy::confirm(open) {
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
    if let Some(first) = unreadable.first() {
        plan.deny(tr!(
            "Windows no deja leer {} (p. ej. {}). {}",
            "Windows does not allow reading {} (e.g. {}). {}",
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
    scan.links = links.len() as u64;
    if let Some(first) = links.first() {
        plan.warn(tr!(
            "Contiene {} (p. ej. {}). Se copiarán como enlaces, sin copiar su contenido.", "It contains {} (e.g. {}). They will be copied as links, without copying their content.",
            count(links.len() as u64, t("enlace interno", "internal link"), t("enlaces internos", "internal links")),
            first.display()
        ));
    }
    scan
}

/// Espacio que se pide para copiar `bytes`: un 10 % de margen.
pub fn space_needed(bytes: u64) -> u64 {
    bytes.saturating_add(bytes / 10)
}

fn check_space(plan: &mut Plan, anchor: &Path, bytes: u64) {
    let needed = space_needed(bytes);
    match free_space(anchor) {
        Some(free) if free >= needed => plan.ok(tr!(
            "Espacio libre en destino: {} (se necesitan {}).", "Free space at destination: {} ({} needed).",
            human_bytes(free),
            human_bytes(needed)
        )),
        Some(free) => plan.block(tr!(
            "Espacio insuficiente en destino: hay {}, se necesitan {}.", "Not enough space at destination: there is {}, {} needed.",
            human_bytes(free),
            human_bytes(needed)
        )),
        None => plan.warn(t("No se pudo comprobar el espacio libre del destino.", "Could not check the destination's free space.")),
    }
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

// ---------- Rutas ----------

/// Ruta absoluta normalizada; solo se aceptan rutas con letra de unidad (C:\...).
fn full_path(p: &Path) -> Option<PathBuf> {
    let has_drive = matches!(
        p.components().next(),
        Some(Component::Prefix(pre)) if matches!(pre.kind(), Prefix::Disk(_))
    );
    if !has_drive || !p.is_absolute() {
        return None;
    }
    std::path::absolute(p).ok()
}

/// Componentes en minúsculas: Windows no distingue mayúsculas en rutas.
fn key(p: &Path) -> Vec<String> {
    p.components()
        .filter(|c| !matches!(c, Component::CurDir))
        .map(|c| c.as_os_str().to_string_lossy().to_lowercase())
        .collect()
}

pub(crate) fn same_path(a: &Path, b: &Path) -> bool {
    path_key(a) == path_key(b)
}

/// Dos rutas que son la misma dan lo mismo: para buscar entre muchas.
pub(crate) fn path_key(p: &Path) -> Vec<String> {
    key(&strip_verbatim(p))
}

/// `true` si `child` está estrictamente dentro de `parent` (por componentes).
pub(crate) fn is_inside(child: &Path, parent: &Path) -> bool {
    let (c, p) = (key(child), key(parent));
    c.len() > p.len() && c.starts_with(&p)
}

fn volume(p: &Path) -> String {
    key(p).into_iter().next().unwrap_or_default()
}

/// `D:\x` + `.pathshift-bak` -> `D:\x.pathshift-bak`.
pub(crate) fn with_suffix(p: &Path, suffix: &str) -> PathBuf {
    let mut name = p.file_name().unwrap_or_default().to_os_string();
    name.push(suffix);
    p.with_file_name(name)
}

/// Con `\\?\` delante, que es tal cual: sin él Windows no pasa de 260 letras y quita los puntos y espacios
/// del final de los nombres (abriría «a» en vez de «a.»). Para recorrer una carpeta, se pone en la de arriba.
pub(crate) fn verbatim(p: &Path) -> PathBuf {
    let full = std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf());
    let Some(Component::Prefix(pre)) = full.components().next() else { return full };
    let (mut out, rest) = match pre.kind() {
        Prefix::Disk(_) => (std::ffi::OsString::from(r"\\?\"), full.as_os_str().to_os_string()),
        // `\\servidor\sitio` pasa a `\\?\UNC\servidor\sitio`.
        Prefix::UNC(..) => {
            let rest: Vec<u16> = full.as_os_str().encode_wide().skip(1).collect();
            (r"\\?\UNC".into(), std::os::windows::ffi::OsStringExt::from_wide(&rest))
        }
        _ => return full,
    };
    out.push(rest);
    out.into()
}

/// Quita los prefijos `\\?\` y `\??\` que Windows añade al leer enlaces.
pub(crate) fn strip_verbatim(p: &Path) -> PathBuf {
    let s = p.as_os_str().to_string_lossy();
    match s.strip_prefix(r"\\?\").or_else(|| s.strip_prefix(r"\??\")) {
        Some(rest) if rest.as_bytes().get(1) == Some(&b':') => PathBuf::from(rest),
        _ => p.to_path_buf(),
    }
}

fn free_space(path: &Path) -> Option<u64> {
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let wide: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let mut free = 0u64;
    // SAFETY: `wide` es UTF-16 terminado en 0; los punteros de salida son válidos o nulos.
    let ok = unsafe {
        GetDiskFreeSpaceExW(
            wide.as_ptr(),
            &mut free,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    (ok != 0).then_some(free)
}

// ---------- Lista negra ----------

struct Protected {
    path: PathBuf,
    /// `true`: también todo lo que haya dentro. `false`: solo la carpeta exacta.
    tree: bool,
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
    if let Ok(path) = super::data_dir::current() {
        list.push(Protected { path, tree: true });
    }
    list
}

/// Bloquea la ruta exacta, lo de dentro (si `tree`) y cualquier carpeta que
/// contenga una ruta protegida (p. ej. `C:\Users` contiene el perfil).
fn protected_hit<'a>(p: &Path, list: &'a [Protected]) -> Option<&'a Path> {
    list.iter()
        .find(|x| same_path(p, &x.path) || (x.tree && is_inside(p, &x.path)) || is_inside(&x.path, p))
        .map(|x| x.path.as_path())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::safe_fs::test_util::{precious_dir, TempDir};

    fn plan(src: &Path, dst: &Path, kind: LinkKind) -> Plan {
        build_plan(src, dst, kind, Options::default(), &AtomicU64::new(0))
    }

    #[test]
    fn space_forecast_and_drive_labels() {
        let f = SpaceForecast {
            source_drive: "C:".into(),
            source_free: 10,
            dest_drive: "D:".into(),
            dest_free: 100,
            bytes: 30,
        };
        assert_eq!((f.source_after(), f.dest_after()), (40, 70));
        assert_eq!(SpaceForecast { dest_free: 5, ..f }.dest_after(), 0);
        assert_eq!(drive_label(Path::new(r"c:\Users\X")), "C:");
        assert_eq!(drive_label(Path::new(r"\\?\D:\datos")), "D:");
        assert_eq!(drive_label(Path::new("relativa")), "");
        // Mismo disco: no se libera nada, no hay previsión.
        let tmp = TempDir::new();
        let (src, _) = precious_dir(tmp.path());
        assert!(plan(&src, &tmp.path().join("nuevo"), LinkKind::Junction).space.is_none());
    }

    fn expert_plan(src: &Path, dst: &Path) -> Plan {
        let opts = Options {
            allow_program_dirs: true,
            ..Default::default()
        };
        build_plan(src, dst, LinkKind::Junction, opts, &AtomicU64::new(0))
    }

    #[test]
    fn program_dirs_need_expert_option_and_windows_parts_never_move() {
        let pf = PathBuf::from(std::env::var_os("ProgramFiles").unwrap());
        let pd = PathBuf::from(std::env::var_os("ProgramData").unwrap());
        let game = pf.join("UnJuegoQueNoExiste");
        let dst = Path::new(r"D:\Juegos\UnJuegoQueNoExiste");

        // Sin la opción: bloqueado.
        assert!(blocked_with(&plan(&game, dst, LinkKind::Junction), "protegida"));
        // Con la opción: ya no está protegido (falla solo porque no existe) y avisa.
        let pl = expert_plan(&game, dst);
        assert!(!blocked_with(&pl, "protegida"), "{:?}", pl.checks);
        assert!(blocked_with(&pl, "no existe"));
        assert!(pl.checks.iter().any(|c| c.level == Level::Warn && c.msg.contains("programas")));

        // Nunca: la raíz, ni componentes de Windows, ni Windows mismo.
        for never in [
            pf.clone(),
            pd.clone(),
            pf.join("WindowsApps"),
            pf.join("Common Files").join("algo"),
            pf.join("Windows Defender"),
            pd.join("Microsoft").join("Windows"),
            PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("Fonts"),
        ] {
            let pl = expert_plan(&never, dst);
            assert!(
                blocked_with(&pl, "protegida") || blocked_with(&pl, "componente de Windows"),
                "{}: {:?}",
                never.display(),
                pl.checks
            );
        }
    }

    fn blocked_with(plan: &Plan, needle: &str) -> bool {
        plan.checks
            .iter()
            .any(|c| c.level == Level::Block && c.msg.contains(needle))
    }

    #[test]
    fn what_a_drive_does_not_take_is_said_before_moving() {
        let drive = |system: &str, plug| Drive { name: "E:".into(), system: system.into(), links: system == "NTFS", plug };
        let run = |from: &Drive, to: Option<&Drive>, kind, scan: &Scan, battery| {
            let mut plan = Plan::default();
            check_drives(&mut plan, Some(from), to, kind);
            check_copy(&mut plan, scan, to, battery);
            plan
        };
        let (ntfs, fat) = (drive("NTFS", Plug::Inside), drive("FAT32", Plug::External));
        let small = Scan { largest: (10, "a".into()), ..Default::default() };
        let warned = |p: &Plan, s: &str| p.checks.iter().any(|c| c.level == Level::Warn && c.msg.contains(s));
        // Todo normal: ni una palabra.
        assert!(run(&ntfs, Some(&ntfs), LinkKind::Junction, &small, None).checks.is_empty());
        assert!(run(&ntfs, None, LinkKind::Junction, &small, Some(90)).checks.is_empty());
        assert!(blocked_with(&run(&fat, None, LinkKind::Junction, &small, None), "no se pueden crear enlaces"));
        let usb = run(&ntfs, Some(&fat), LinkKind::Junction, &small, Some(20));
        assert!(usb.can_execute() && warned(&usb, "desconectar") && warned(&usb, "no NTFS") && warned(&usb, "20 %"), "{:?}", usb.checks);
        let huge = Scan { largest: (place::FAT32_LIMIT, "peli.mkv".into()), links: 1, online: 3, ..Default::default() };
        let p = run(&ntfs, Some(&fat), LinkKind::Junction, &huge, None);
        assert!(blocked_with(&p, "peli.mkv") && blocked_with(&p, "Dentro hay enlaces") && warned(&p, "solo están en la nube: 3"));
        let net = drive("NTFS", Plug::Network);
        assert!(blocked_with(&run(&ntfs, Some(&net), LinkKind::Junction, &small, None), "unidad de red"));
        assert!(warned(&run(&ntfs, Some(&net), LinkKind::Symlink, &small, None), "unidad de red"));
    }

    #[test]
    fn the_cloud_does_not_follow_links() {
        let clouds = [PathBuf::from(r"C:\Users\X\OneDrive")];
        let said = |from: &str, to: &str| {
            let mut plan = Plan::default();
            check_cloud(&mut plan, Path::new(from), Path::new(to), &clouds);
            plan.checks.into_iter().map(|c| c.msg).collect::<String>()
        };
        assert!(said(r"C:\Users\X\OneDrive\Fotos", r"D:\Fotos").contains("Esta carpeta está en OneDrive"));
        assert!(said(r"C:\Fotos", r"C:\Users\X\OneDrive\Fotos").contains("El destino está en OneDrive"));
        assert!(said(r"C:\Fotos", r"D:\Fotos").is_empty());
    }

    #[test]
    fn inside_is_by_component_and_case_insensitive() {
        assert!(is_inside(Path::new(r"C:\Users\X\AppData"), Path::new(r"c:\users")));
        assert!(!is_inside(Path::new(r"C:\ab"), Path::new(r"C:\a")));
        assert!(!is_inside(Path::new(r"C:\a"), Path::new(r"C:\a\")));
        assert!(same_path(Path::new(r"C:\a\"), Path::new(r"c:\A")));
    }

    #[test]
    fn protected_blocks_exact_ancestor_and_tree() {
        let list = vec![
            Protected {
                path: r"C:\Users\X".into(),
                tree: false,
            },
            Protected {
                path: r"C:\Windows".into(),
                tree: true,
            },
        ];
        assert!(protected_hit(Path::new(r"C:\Users\X"), &list).is_some());
        assert!(protected_hit(Path::new(r"C:\Users"), &list).is_some());
        assert!(protected_hit(Path::new(r"C:\Windows\System32"), &list).is_some());
        assert!(protected_hit(Path::new(r"C:\Users\X\AppData\Roaming\Discord"), &list).is_none());
        assert!(protected_hit(Path::new(r"D:\Juegos"), &list).is_none());
    }

    #[test]
    fn real_user_profile_is_blocked() {
        let profile = PathBuf::from(std::env::var_os("USERPROFILE").unwrap());
        let pl = plan(&profile, Path::new(r"D:\perfil-movido"), LinkKind::Junction);
        assert!(blocked_with(&pl, "protegida"), "{:?}", pl.checks);
    }

    #[test]
    fn relative_paths_are_blocked() {
        let pl = plan(Path::new("carpeta"), Path::new(r"D:\x"), LinkKind::Junction);
        assert!(blocked_with(&pl, "completas"));
    }

    #[test]
    fn blocked_plan_does_not_walk_the_folder() {
        let tmp = TempDir::new();
        let (src, _) = precious_dir(tmp.path());
        fs::create_dir(tmp.path().join("ocupado")).unwrap();
        let (taken, _) = precious_dir(&tmp.path().join("ocupado"));
        // El destino ya existe: bloquea, así que no hace falta recorrer el origen.
        let pl = plan(&src, &taken, LinkKind::Junction);
        assert!(blocked_with(&pl, "ya existe"));
        assert!(pl.scan.is_none(), "no se recorrió la carpeta");
        // Con un destino libre sí se recorre.
        let ok = plan(&src, &tmp.path().join("libre"), LinkKind::Junction);
        assert_eq!(ok.scan.unwrap().files, 1);
    }

    #[test]
    fn blocks_missing_source_and_existing_dest() {
        let tmp = TempDir::new();
        let (existing, _) = precious_dir(tmp.path());
        let pl = plan(&tmp.path().join("no-existe"), &existing, LinkKind::Junction);
        assert!(blocked_with(&pl, "no existe"));
        assert!(blocked_with(&pl, "ya existe"));
        assert!(pl.steps.is_empty());
    }

    #[test]
    fn warns_about_browsers_and_anticheat_but_does_not_block() {
        let tmp = TempDir::new();
        let src = tmp.path().join("Google");
        fs::create_dir_all(src.join("Chrome").join("Application")).unwrap();
        fs::write(src.join("Chrome").join("Application").join("Chrome.EXE"), b"x").unwrap();
        fs::create_dir_all(src.join("Juego").join("EasyAntiCheat")).unwrap();

        let pl = plan(&src, &tmp.path().join("nuevo"), LinkKind::Junction);
        assert!(pl.can_execute(), "solo avisa: {:?}", pl.checks);
        let warned = |needle: &str| {
            pl.checks.iter().filter(|c| c.level == Level::Warn && c.msg.contains(needle)).count()
        };
        assert_eq!(warned("navegador"), 1);
        assert_eq!(warned("antitrampas"), 1);

        // Una carpeta normal no avisa de nada de eso.
        fs::create_dir(tmp.path().join("otra")).unwrap();
        let (normal, _) = precious_dir(&tmp.path().join("otra"));
        let pl = plan(&normal, &tmp.path().join("nuevo2"), LinkKind::Junction);
        assert!(!pl.checks.iter().any(|c| c.msg.contains("navegador") || c.msg.contains("antitrampas")));
    }

    #[test]
    fn pasting_the_parent_folder_adds_the_name() {
        let tmp = TempDir::new();
        let (src, _) = precious_dir(tmp.path());
        let apps = tmp.path().join("Apps");
        fs::create_dir(&apps).unwrap();
        let inside = apps.join("datos-reales");
        assert_eq!(dest_in_folder(&src, &apps), inside);
        assert!(plan(&src, &inside, LinkKind::Junction).can_execute());
        // Ruta nueva: se respeta tal cual.
        assert_eq!(dest_in_folder(&src, &inside), inside);
        // Ya ocupada con ese nombre (sin importar mayúsculas): no se mete dentro.
        let taken = apps.join("DATOS-reales");
        fs::create_dir(&taken).unwrap();
        assert_eq!(dest_in_folder(&src, &taken), taken);
        assert_eq!(dest_in_folder(&src, Path::new(r"C:\")), Path::new(r"C:\datos-reales"));
        assert_eq!(clean_path(" \"D:\\Mis datos\" "), r"D:\Mis datos");
    }

    #[test]
    fn existing_dest_suggests_a_free_name() {
        let tmp = TempDir::new();
        let (src, _) = precious_dir(tmp.path());
        let taken = tmp.path().join("Google");
        fs::create_dir(&taken).unwrap();
        // «Google (2)» está ocupado y de «Google (3)» queda una copia parcial.
        fs::create_dir(tmp.path().join("Google (2)")).unwrap();
        fs::create_dir(with_suffix(&tmp.path().join("Google (3)"), safe_fs::STAGING_SUFFIX))
            .unwrap();

        let pl = plan(&src, &taken, LinkKind::Junction);
        assert!(blocked_with(&pl, "ya existe"));
        let free = pl.free_dest.expect("propone un nombre");
        assert_eq!(free, tmp.path().join("Google (4)"));
        // El nombre propuesto pasa la comprobación del destino.
        let ok = plan(&src, &free, LinkKind::Junction);
        assert!(ok.can_execute(), "{:?}", ok.checks);
        assert!(ok.free_dest.is_none());

        // Sin nombre (raíz de disco) no hay propuesta.
        assert!(free_dest(&src, Path::new(r"C:\")).is_none());
    }

    #[test]
    fn free_name_tells_where_the_folder_came_from() {
        let tmp = TempDir::new();
        let dest = tmp.path().join("Google");
        let free = |src: &str| free_dest(Path::new(src), &dest).unwrap();
        let named = |n: &str| tmp.path().join(n);
        assert_eq!(free(r"C:\Program Files (x86)\Google"), named("Google (x86)"));
        assert_eq!(free(r"C:\Users\X\AppData\Roaming\Google"), named("Google (Roaming)"));
        assert_eq!(free(r"C:\Google"), named("Google (2)")); // sin carpeta padre con nombre
        // Ese nombre también está ocupado: se pasa a los números.
        fs::create_dir(named("Google (x86)")).unwrap();
        assert_eq!(free(r"C:\Program Files (x86)\Google"), named("Google (2)"));
    }

    #[test]
    fn blocks_source_that_is_already_a_link() {
        let tmp = TempDir::new();
        let (dir, _) = precious_dir(tmp.path());
        let link = tmp.path().join("enlace");
        junction::create(&dir, &link).unwrap();
        let pl = plan(&link, &tmp.path().join("nuevo"), LinkKind::Junction);
        assert!(blocked_with(&pl, "ya es un enlace"));
    }

    #[test]
    fn blocks_nested_paths() {
        let tmp = TempDir::new();
        let (dir, _) = precious_dir(tmp.path());
        let pl = plan(&dir, &dir.join("dentro"), LinkKind::Junction);
        assert!(blocked_with(&pl, "uno dentro del otro"));
    }

    #[test]
    fn blocks_hardlink_for_folders() {
        let tmp = TempDir::new();
        let (dir, _) = precious_dir(tmp.path());
        let pl = plan(&dir, &tmp.path().join("nuevo"), LinkKind::Hardlink);
        assert!(blocked_with(&pl, "Hardlink"));
    }

    #[test]
    fn valid_plan_is_read_only_and_complete() {
        let tmp = TempDir::new();
        let (outside, _) = precious_dir(tmp.path());
        let src = tmp.path().join("App");
        fs::create_dir_all(src.join("sub")).unwrap();
        fs::write(src.join("a.txt"), b"12345").unwrap();
        fs::write(src.join("sub").join("b.bin"), b"678").unwrap();
        junction::create(&outside, src.join("sub").join("enlace")).unwrap();
        let dst = tmp.path().join("nuevo").join("App");

        let pl = plan(&src, &dst, LinkKind::Junction);

        assert!(pl.can_execute(), "{:?}", pl.checks);
        let scan = pl.scan.as_ref().unwrap();
        assert_eq!((scan.files, scan.dirs, scan.bytes), (2, 1, 8));
        let warns: Vec<_> = pl.checks.iter().filter(|c| c.level == Level::Warn).collect();
        assert!(warns.iter().any(|c| c.msg.contains("1 enlace interno")));
        assert!(pl.checks.iter().any(|c| c.msg.contains("2 archivos")));
        assert!(warns.iter().any(|c| c.msg.contains("mismo disco")));
        assert!(pl.steps[0].title.contains("Crear la carpeta"));
        assert!(pl.steps.iter().any(|s| s.title.contains("sin copiar")));
        // Solo lectura: nada cambió en disco.
        assert!(src.join("a.txt").exists());
        assert!(fs::symlink_metadata(&dst).is_err());
        assert!(fs::symlink_metadata(dst.parent().unwrap()).is_err());
    }

    /// Quita permisos a todos (también al administrador) y los devuelve al soltarse.
    struct Denied(PathBuf);
    impl Denied {
        fn new(path: &Path, rights: &str) -> Self {
            icacls(path, &["/deny", &format!("*S-1-1-0:({rights})")]);
            Self(path.to_path_buf())
        }
    }
    impl Drop for Denied {
        fn drop(&mut self) {
            icacls(&self.0, &["/remove:d", "*S-1-1-0"]);
        }
    }
    fn icacls(path: &Path, args: &[&str]) {
        let done = std::process::Command::new("icacls").arg(path).args(args).output().unwrap();
        assert!(done.status.success(), "{done:?}");
    }

    /// Como la carpeta del actualizador de Google: antes solo se sabía a media copia.
    #[test]
    fn what_windows_does_not_let_read_is_known_before_copying() {
        let tmp = TempDir::new();
        let (src, file) = precious_dir(tmp.path());
        let scan = |same_volume| {
            let mut plan = Plan::default();
            scan_source(&mut plan, &src, same_volume, &AtomicU64::new(0), &AtomicBool::new(false));
            plan
        };
        assert!(scan(false).can_execute());
        let denied = Denied::new(&file, "RD");
        let plan = scan(false);
        assert!(blocked_with(&plan, "no deja leer 1 elemento"), "{:?}", plan.checks);
        assert!(blocked_with(&plan, &file.display().to_string()), "dice cuál");
        assert!(scan(true).can_execute(), "en el mismo disco no se copia: no hace falta leerlo");
        // Y si pasa durante la copia, el error también dice qué archivo fue.
        let e = super::super::copier::copy_tree(&src, &tmp.path().join("copia"), &AtomicU64::new(0), &Default::default()).unwrap_err();
        assert!(e.to_string().contains(&file.display().to_string()) && !e.to_string().contains("os error"), "{e}");
        assert_eq!(super::super::copier::os_code(&e), Some(5));
        drop(denied);
        assert!(scan(false).can_execute());
    }

    #[test]
    fn a_folder_that_cannot_be_renamed_or_a_closed_destination_block() {
        let tmp = TempDir::new();
        let parent = tmp.path().join("programas");
        fs::create_dir(&parent).unwrap();
        let (src, _) = precious_dir(&parent);
        let dst = tmp.path().join("nuevo");
        assert!(plan(&src, &dst, LinkKind::Junction).can_execute());
        {
            let _denied = Denied::new(&parent, "AD");
            assert!(blocked_with(&plan(&src, &dst, LinkKind::Junction), "cambiar el nombre"));
            assert!(blocked_with(&plan(&src, &parent.join("otra"), LinkKind::Junction), "no te deja guardar"));
        }
        assert!(plan(&src, &dst, LinkKind::Junction).can_execute());
    }
}
