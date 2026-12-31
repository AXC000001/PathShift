//! El sitio al que va: si vale, si cabe y si sus discos lo admiten.

use std::fs;
use std::path::{Path, PathBuf};

use crate::tr;
use crate::core::{busy, detector, human_bytes, LinkKind, safe_fs};
use crate::core::i18n::{os, t, SYSTEM};
use crate::core::place::{Drive, Plug};
use crate::core::sys::disks::free_space;
use crate::core::sys::links::USUAL;
use crate::core::sys::paths::{drive_label, strip_verbatim};
use super::{Plan, Scan, SpaceForecast};
use super::paths::{free_dest, with_suffix};

/// Los discos que admiten todo lo que hace falta.
fn good_format() -> &'static str {
    os!("NTFS", t("de Linux (ext4, btrfs…)", "a Linux one (ext4, btrfs…)"))
}

/// Lo que el disco de origen o el de destino (`None`: es el mismo) no admiten.
pub(super) fn check_drives(plan: &mut Plan, from: Option<&Drive>, to: Option<&Drive>, kind: LinkKind) {
    if let Some(d) = from.filter(|d| !d.links) {
        plan.block(tr!(
            "En {} no se pueden crear enlaces: su formato es {}. Hace falta que ese disco sea {}.",
            "Links cannot be created on {}: its format is {}. That drive has to be {}.",
            d.name,
            d.system,
            good_format()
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
        Plug::ByHand => plan.warn(tr!(
            "{} no se conecta solo: tras reiniciar, ábrelo en el gestor de archivos antes que los programas que usen esta carpeta, o no la encontrarán.",
            "{} does not connect by itself: after restarting, open it in the file manager before the programs that use this folder, or they will not find it.",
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
            "{} tiene formato {}, no {}. No guarda los permisos de los archivos, y algunos programas pueden notarlo.",
            "{} is formatted as {}, not {}. It does not keep file permissions, and some programs may notice.",
            to.name,
            to.system,
            good_format()
        ));
    }
}

/// Lo que puede fallar al copiar a otro disco, según lo que hay dentro. `battery`: lo que queda, sin enchufar.
pub(super) fn check_copy(plan: &mut Plan, scan: &Scan, to: Option<&Drive>, battery: Option<u8>) {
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
                "Dentro hay enlaces y {} no puede guardarlos: su formato es {}. {}",
                "There are links inside and {} cannot store them: its format is {}. {}",
                d.name,
                d.system,
                os!(t("Elige un disco NTFS.", "Choose an NTFS drive."), t("Elige un disco de Linux (ext4, btrfs…).", "Choose a Linux drive (ext4, btrfs…)."))
            ));
        }
    }
    if let Some(path) = &scan.of_other {
        plan.block(tr!(
            "Hay archivos de otro usuario (p. ej. {}). En la copia serían tuyos, y lo que los usa, que suele ser un contenedor, dejaría de funcionar. Deja esta carpeta donde está o muévela dentro del mismo disco.",
            "There are files of another user (e.g. {}). In the copy they would be yours, and what uses them, usually a container, would stop working. Leave this folder where it is or move it within the same drive.",
            path.display()
        ));
    } else if let Some(path) = &scan.of_system {
        plan.warn(tr!(
            "Hay archivos del administrador (p. ej. {}). En la copia serán tuyos. Casi ningún programa lo nota.",
            "There are files of the administrator (e.g. {}). In the copy they will be yours. Almost no program notices.",
            path.display()
        ));
    }
    if scan.online > 0 {
        plan.warn(tr!(
            "Hay archivos que solo están en la nube: {}. Para copiarlos, {SYSTEM} tiene que descargarlos antes. Hace falta internet y puede tardar.",
            "Some files are only in the cloud: {}. To copy them, {SYSTEM} has to download them first. It needs internet and may take a while.",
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

/// ¿Gastan el mismo espacio? En Linux un disco puede estar repartido en partes que no se mueven al instante entre sí.
pub(super) fn share_space(source: &Path, dest: &Path) -> bool {
    let drive = drive_label(source);
    !drive.is_empty() && drive == drive_label(dest)
}

/// Si cabe, y cómo quedarán los dos discos.
pub(super) fn forecast(plan: &mut Plan, source: &Path, dest: &Path, anchor: &Path, bytes: u64) {
    check_space(plan, anchor, bytes);
    if share_space(source, dest) {
        return;
    }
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

/// Devuelve la carpeta existente más cercana al destino (para medir espacio libre).
pub(super) fn check_dest(plan: &mut Plan, source: &Path, dest: &Path) -> Option<PathBuf> {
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
            "{SYSTEM} no te deja guardar en {}. {}", "{SYSTEM} does not let you save in {}. {}",
            anchor.display(),
            os!(
                t("Elige otro lugar o abre PathShift como administrador.", "Choose another place or open PathShift as administrator."),
                t("Elige otro lugar.", "Choose another place."),
            )
        ));
        return None;
    }
    plan.ok(tr!("Destino: {} está libre.", "Destination: {} is free.", dest.display()));
    Some(anchor.to_path_buf())
}

pub(super) fn check_kind(plan: &mut Plan, kind: LinkKind) {
    match kind {
        LinkKind::Hardlink => plan.block(os!(
            t("Hardlink solo sirve para archivos sueltos. Para carpetas usa Symlink o Junction.", "Hardlink only works for single files. For folders use Symlink or Junction."),
            t("Hardlink solo sirve para archivos sueltos. Para carpetas usa Symlink.", "Hardlink only works for single files. For folders use Symlink."),
        )),
        LinkKind::Symlink if !detector::can_create_symlinks() => plan.deny(t(
            "Sin permiso para crear symlinks. Usa Junction, que no lo necesita, activa el Modo de desarrollador o abre PathShift como administrador.",
            "No permission to create symlinks. Use Junction, which does not need it, turn on Developer Mode or open PathShift as administrator.",
        )),
        LinkKind::Symlink => plan.ok(t("Permiso para crear symlinks: sí.", "Permission to create symlinks: yes.")),
        LinkKind::Junction if USUAL != LinkKind::Junction => plan.block(t("Las junctions solo existen en Windows. Usa Symlink.", "Junctions only exist on Windows. Use Symlink.")),
        LinkKind::Junction => plan.ok(t("Junction: no requiere permisos especiales.", "Junction: no special permissions needed.")),
    }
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
