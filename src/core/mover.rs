//! Ejecuta "Mover y enlazar" paso a paso, con journal y rollback automático.
//!
//! Garantías (ver CLAUDE.md):
//! - Antes de ejecutar se repite el preflight: si algo bloquea, no se toca nada.
//! - Cada paso se apunta en el journal ANTES de hacerlo.
//! - Si un paso falla, se revierte todo lo anterior.
//! - La copia solo se borra cuando el original está de vuelta en su sitio.
//! - Linux deja apartar una carpeta con algo abierto dentro. Por eso ahí se mira también justo antes y justo después
//!   (`check_aside`), y el respaldo no se quita si alguien siguió guardando en él (`check_backup`).

mod undo;

pub use undo::{discard_leftovers, undo};

use std::collections::HashSet;
use std::fmt;
use std::fs;
use std::io;
use std::path::Path;
use std::sync::atomic::AtomicU64;
use std::time::{SystemTime, UNIX_EPOCH};

use super::cause::Cause;
use super::durable::{self, FRESH, SHORT};
use super::journal::{Journal, Operation, Stage};
use super::preflight::{self, path_key, same_path, with_suffix, Level, BACKUP_SUFFIX};
use super::safe_fs::{self, OLD_SUFFIX, STAGING_SUFFIX};
use super::sys::{disks, files, in_use::BLOCKS_RENAME, links};
use super::i18n::t;
use super::{busy, copier::{self, Cancel}, count, human_bytes, scan, volume, LinkKind};
use crate::tr;

/// Se llama antes de cada paso. En producción no hace nada; los tests lo usan
/// para simular un fallo en un paso concreto.
pub type Fault<'a> = &'a dyn Fn(Stage) -> io::Result<()>;

pub fn no_fault(_: Stage) -> io::Result<()> {
    Ok(())
}

#[derive(Debug)]
pub enum MoveError {
    /// El preflight encontró problemas: no se hizo nada.
    Blocked(Vec<String>),
    /// No se pudo escribir el journal al empezar: no se hizo nada.
    Journal(io::Error),
    /// Falló un paso. `rollback` dice si se pudo dejar todo como estaba.
    Failed {
        stage: Stage,
        error: String,
        rollback: Result<(), String>,
    },
    /// Se pidió cancelar la copia, y todo volvió a su sitio.
    Cancelled,
}

impl fmt::Display for MoveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MoveError::Cancelled => f.write_str(t("Cancelada. No se movió nada.", "Cancelled. Nothing was moved.")),
            MoveError::Blocked(reasons) => {
                f.write_str(&tr!(
                    "No se hizo nada. Problemas: {}",
                    "Nothing was done. Problems: {}",
                    reasons.join(" ")
                ))
            }
            MoveError::Journal(e) => f.write_str(&tr!(
                "No se pudo escribir el registro de operaciones ({e}). No se hizo nada.",
                "Could not write the operations log ({e}). Nothing was done."
            )),
            MoveError::Failed {
                stage,
                error,
                rollback: Ok(()),
            } => f.write_str(&tr!(
                "Falló el paso «{}»: {error}. Se revirtió todo: tus datos están como al principio.",
                "Step «{}» failed: {error}. Everything was rolled back: your data is as it was.",
                stage.label()
            )),
            MoveError::Failed {
                stage,
                error,
                rollback: Err(r),
            } => f.write_str(&tr!(
                "Falló el paso «{}»: {error}. La reversión automática no pudo terminar ({r}). \
                 No se borró ningún dato; la operación queda pendiente de revisión.",
                "Step «{}» failed: {error}. The automatic rollback could not finish ({r}). \
                 No data was deleted; the operation is left pending review.",
                stage.label()
            )),
        }
    }
}

/// Mueve `source` a `dest` y deja un enlace en `source`. `cancel` solo cuenta mientras se copia y se
/// comprueba la copia: hasta ahí el original no se ha tocado.
#[allow(clippy::too_many_arguments)]
pub fn execute(
    source: &Path,
    dest: &Path,
    kind: LinkKind,
    opts: preflight::Options,
    journal: &mut Journal,
    copied_bytes: &AtomicU64,
    cancel: &Cancel,
    fault: Fault,
) -> Result<Operation, MoveError> {
    let plan = preflight::build_plan(source, dest, kind, opts, &AtomicU64::new(0));
    let Some(spec) = plan.spec else {
        let reasons = plan
            .checks
            .into_iter()
            .filter(|c| c.level == Level::Block)
            .map(|c| c.msg)
            .collect();
        return Err(MoveError::Blocked(reasons));
    };
    let op = Operation {
        id: new_id(journal),
        kind,
        same_volume: spec.same_volume,
        stage: Stage::Planned,
        created_dirs: Vec::new(),
        error: None,
        bytes: plan.scan.map_or(0, |s| s.bytes),
        space_released: false,
        dest_volume: volume::volume_of(&spec.dest),
        registered: false,
        in_master: false,
        backup_mark: None,
        source: spec.source,
        dest: spec.dest,
    };
    perform(op, journal, copied_bytes, cancel, fault)
}

fn new_id(journal: &Journal) -> u64 {
    let mut id = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64);
    while journal.get(id).is_some() {
        id += 1;
    }
    id
}

/// Registra un enlace que no creó PathShift, para vigilarlo y repararlo.
/// No toca el disco: solo comprueba que sigue siendo un enlace a `target`.
pub fn register(journal: &mut Journal, link: &Path, target: &Path, kind: LinkKind) -> io::Result<u64> {
    if !safe_fs::is_link(link)? {
        return Err(io::Error::other(tr!("{} ya no es un enlace", "{} is no longer a link", link.display())));
    }
    if !scan::link_target(link).is_some_and(|t| same_path(&t, target)) {
        return Err(io::Error::other(tr!(
            "{} ya no apunta a {}", "{} no longer points to {}",
            link.display(),
            target.display()
        )));
    }
    if journal
        .ops()
        .iter()
        .any(|o| o.stage == Stage::Done && same_path(&o.source, link))
    {
        return Err(io::Error::other(tr!("{} ya está registrado", "{} is already registered", link.display())));
    }
    let op = Operation {
        id: new_id(journal),
        source: link.to_path_buf(),
        dest: target.to_path_buf(),
        kind,
        same_volume: false,
        stage: Stage::Done,
        created_dirs: Vec::new(),
        error: None,
        bytes: 0,
        space_released: false,
        dest_volume: volume::volume_of(target),
        registered: true,
        in_master: false,
        backup_mark: None,
    };
    journal.put(&op)?;
    Ok(op.id)
}

/// «Dejar de vigilar» un enlace registrado. Solo lo quita del registro: el
/// enlace y los datos quedan como están.
pub fn unregister(journal: &mut Journal, id: u64) -> io::Result<()> {
    if !get_op(journal, id)?.registered {
        return Err(io::Error::other(t(
            "solo se puede dejar de vigilar un enlace registrado, no uno que movió PathShift", "only a registered link can be unwatched, not one that PathShift moved",
        )));
    }
    journal.remove(id)
}

/// ¿Se puede quitar del historial? Solo operaciones terminadas que ya no dejan
/// nada que gestionar: revertidas o deshechas, y sin copias en disco. Una
/// operación completada nunca (su enlace se vigila y se puede deshacer).
pub fn can_forget(op: &Operation) -> bool {
    matches!(op.stage, Stage::RolledBack | Stage::Undone) && leftovers(op).is_empty()
}

/// «Quitar del historial»: borra la entrada del registro. No toca el disco.
pub fn forget(journal: &mut Journal, id: u64) -> io::Result<()> {
    if !can_forget(&get_op(journal, id)?) {
        return Err(io::Error::other(t(
            "esta operación todavía tiene algo que gestionar (un enlace o copias sobrantes)", "this operation still has something to manage (a link or leftover copies)",
        )));
    }
    journal.remove(id)
}

pub(crate) fn get_op(journal: &Journal, id: u64) -> io::Result<Operation> {
    journal
        .get(id)
        .cloned()
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, t("operación no encontrada", "operation not found")))
}

/// Deja en un estado coherente una operación que quedó a medias
/// (p. ej. la app se cerró en medio de mover o de deshacer).
pub fn rollback_incomplete(journal: &mut Journal, id: u64) -> io::Result<()> {
    let mut op = get_op(journal, id)?;
    if op.stage == Stage::Undoing {
        return undo::recover_undo(&mut op, journal);
    }
    rollback(&mut op, journal)
}

/// El enlace de una operación completada funciona: está en el origen, apunta
/// al destino, se puede leer, y el destino es una carpeta real.
pub fn check_link(op: &Operation) -> io::Result<()> {
    verify_link(&op.source, &op.dest)?;
    if !is_real_dir(&op.dest) {
        return Err(io::Error::other(tr!(
            "{} no es una carpeta real", "{} is not a real folder",
            op.dest.display()
        )));
    }
    Ok(())
}

/// ¿Quedan respaldos de esta operación ocupando espacio?
pub fn leftovers(op: &Operation) -> Vec<std::path::PathBuf> {
    let mut found = Vec::new();
    let bak = with_suffix(&op.source, BACKUP_SUFFIX);
    if is_real_dir(&bak) {
        found.push(bak);
    }
    if op.stage == Stage::Undone {
        for p in [op.dest.clone(), with_suffix(&op.dest, OLD_SUFFIX)] {
            if is_real_dir(&p) {
                found.push(p);
            }
        }
    }
    found
}

/// Las operaciones cuyas carpetas usa otra POSTERIOR: los `.bak` / copias que se ven en disco son de esa, no de ellas.
pub fn superseded(ops: &[Operation]) -> HashSet<u64> {
    let (mut later, mut old) = (HashSet::new(), HashSet::new());
    for op in ops.iter().rev() {
        let paths = [path_key(&op.source), path_key(&op.dest)];
        if paths.iter().any(|p| later.contains(p)) {
            old.insert(op.id);
        }
        if op.stage != Stage::RolledBack {
            later.extend(paths);
        }
    }
    old
}

/// «Liberar espacio»: manda a la Papelera el original apartado (`.bak`).
/// Solo si la operación está completa y el enlace funciona.
/// Con `permanent` (modo experto) se borra para siempre en vez de a la Papelera.
pub fn release_space(journal: &mut Journal, id: u64, permanent: bool) -> io::Result<()> {
    let mut op = get_op(journal, id)?;
    if op.stage != Stage::Done || op.same_volume || op.registered {
        return Err(io::Error::other(t("esta operación no tiene respaldo que liberar", "this operation has no backup to free")));
    }
    check_link(&op)?;
    let bak = with_suffix(&op.source, BACKUP_SUFFIX);
    if !is_real_dir(&bak) {
        return Err(io::Error::other(tr!("no se encontró {}", "{} was not found", bak.display())));
    }
    check_backup(&op, &bak)?;
    // Antes de quitar la otra copia, que esta esté en el disco y no solo en la memoria.
    durable::flush_tree(&op.dest)?;
    safe_fs::dispose_owned(&bak, permanent).map_err(io::Error::other)?;
    op.space_released = true;
    journal.put(&op)
}

/// Lo que un programa guardó en el respaldo después de mover no está en ningún otro sitio: así no se quita.
fn check_backup(op: &Operation, bak: &Path) -> io::Result<()> {
    busy::must_be_free(bak)?;
    match op.backup_mark {
        Some(mark) if copier::mark(bak)? != mark => Err(io::Error::other(tr!(
            "Algo cambió en {} después de mover: puede que un programa siga guardando ahí",
            "Something changed in {} after moving: a program may still be saving there",
            bak.display()
        ))),
        _ => Ok(()),
    }
}

fn perform(
    mut op: Operation,
    journal: &mut Journal,
    copied_bytes: &AtomicU64,
    cancel: &Cancel,
    fault: Fault,
) -> Result<Operation, MoveError> {
    journal.put(&op).map_err(MoveError::Journal)?;
    match run_steps(&mut op, journal, copied_bytes, cancel, fault) {
        Ok(()) => {
            op.stage = Stage::Done;
            // Si esto fallara, al reabrir la operación saldría como pendiente y
            // revertirla sigue siendo seguro.
            let _ = journal.put(&op);
            Ok(op)
        }
        Err((stage, e)) => {
            // Antes de revertir: borrar la copia tarda y el programa podría soltarla.
            let cancelled = cancel.asked();
            let error = if cancelled { t("cancelada", "cancelled").to_owned() } else { explain_failure(&op, stage, &e) };
            op.error = Some(error.clone());
            let rollback = rollback(&mut op, journal).map_err(|e| e.to_string());
            if cancelled && rollback.is_ok() {
                return Err(MoveError::Cancelled);
            }
            Err(MoveError::Failed {
                stage,
                error,
                rollback,
            })
        }
    }
}

/// El error de Windows y, si fue porque algo tiene abierto el original (se abrió
/// durante la copia), qué programa es.
fn explain_failure(op: &Operation, stage: Stage, e: &io::Error) -> String {
    let in_use = matches!(copier::cause(e), Some(Cause::Denied | Cause::InUse));
    let touches_source = matches!(stage, Stage::Copying | Stage::Moving | Stage::SettingAside);
    match (in_use && touches_source).then(|| busy::find(&op.source)).flatten() {
        Some(busy) => format!("{e} {}", busy.explain()),
        None => e.to_string(),
    }
}

type StepResult = Result<(), (Stage, io::Error)>;

/// Apunta el paso en el journal (antes de hacerlo) y da la oportunidad de simular un fallo.
fn enter(op: &mut Operation, journal: &mut Journal, fault: Fault, stage: Stage) -> StepResult {
    op.stage = stage;
    journal.put(op).map_err(|e| (stage, e))?;
    fault(stage).map_err(|e| (stage, e))
}

fn at(stage: Stage) -> impl Fn(io::Error) -> (Stage, io::Error) {
    move |e| (stage, e)
}

fn run_steps(
    op: &mut Operation,
    journal: &mut Journal,
    copied_bytes: &AtomicU64,
    cancel: &Cancel,
    fault: Fault,
) -> StepResult {
    let src = op.source.clone();
    let dst = op.dest.clone();

    enter(op, journal, fault, Stage::CreatingParent)?;
    if let Some(parent) = dst.parent() {
        op.created_dirs = parent
            .ancestors()
            .take_while(|a| !present(a))
            .map(Path::to_path_buf)
            .collect();
        journal.put(op).map_err(at(Stage::CreatingParent))?;
        fs::create_dir_all(parent).map_err(at(Stage::CreatingParent))?;
    }

    if op.same_volume {
        // Es un instante: no hay nada que cancelar a medias.
        cancel.close().map_err(at(Stage::Moving))?;
        enter(op, journal, fault, Stage::Moving)?;
        match durable::rename(&src, &dst, SHORT) {
            // Parecía el mismo disco y no lo era: se copia, si cabe.
            Err(e) if files::must_copy(&e) => {
                op.same_volume = false;
                cancel.reset();
                let free = dst.parent().and_then(disks::free_space);
                if free.is_some_and(|free| free < preflight::space_needed(op.bytes)) {
                    // Aún no hay copia: lo que haya en el destino no es nuestro.
                    op.stage = Stage::Copying;
                    return Err((Stage::Moving, Cause::Full.into()));
                }
            }
            moved => moved.map_err(at(Stage::Moving))?,
        }
    }
    if !op.same_volume {
        copy_and_set_aside(op, journal, copied_bytes, cancel, fault)?;
    }

    enter(op, journal, fault, Stage::Linking)?;
    create_link(op.kind, &src, &dst).map_err(at(Stage::Linking))?;

    enter(op, journal, fault, Stage::VerifyingLink)?;
    verify_link(&src, &dst).map_err(at(Stage::VerifyingLink))?;
    Ok(())
}

/// A otro disco: copiar, comprobar la copia y, solo entonces, apartar el original.
fn copy_and_set_aside(op: &mut Operation, journal: &mut Journal, copied_bytes: &AtomicU64, cancel: &Cancel, fault: Fault) -> StepResult {
    let (src, dst) = (op.source.clone(), op.dest.clone());
    let staging = with_suffix(&dst, STAGING_SUFFIX);
    let bak = with_suffix(&src, BACKUP_SUFFIX);

    enter(op, journal, fault, Stage::Copying)?;
    let (copied, seen) = copier::copy_tree(&src, &staging, copied_bytes, cancel).map_err(at(Stage::Copying))?;

    enter(op, journal, fault, Stage::Verifying)?;
    let found = copier::tally_unless(&staging, cancel).map_err(at(Stage::Verifying))?;
    if found != copied {
        return Err((
            Stage::Verifying,
            io::Error::other(tr!(
                "la copia no coincide: se copiaron {} ({}) pero hay {} ({})", "the copy does not match: {} ({}) were copied but there are {} ({})",
                count(copied.files, t("archivo", "file"), t("archivos", "files")),
                human_bytes(copied.bytes),
                count(found.files, t("archivo", "file"), t("archivos", "files")),
                human_bytes(found.bytes)
            )),
        ));
    }

    // Lo que un programa guardó mientras se copiaba solo está en el original.
    if let Some(path) = seen.changed(&src, cancel).map_err(at(Stage::Verifying))? {
        return Err((Stage::Verifying, changed_meanwhile(&path)));
    }

    // Hasta aquí, cancelar era solo quitar la copia. Desde aquí se termina o se deshace solo.
    cancel.close().map_err(at(Stage::Verifying))?;
    enter(op, journal, fault, Stage::RenamingCopy)?;
    durable::rename(&staging, &dst, FRESH).map_err(at(Stage::RenamingCopy))?;

    enter(op, journal, fault, Stage::SettingAside)?;
    busy::must_be_free(&src).map_err(at(Stage::SettingAside))?;
    durable::rename(&src, &bak, SHORT).map_err(at(Stage::SettingAside))?;
    if !BLOCKS_RENAME {
        op.backup_mark = Some(check_aside(&seen, &src, &bak).map_err(at(Stage::SettingAside))?);
    }
    Ok(())
}

/// Con el original ya apartado nadie más puede abrirlo: si algo lo tenía abierto, o guardó algo en el último momento, se
/// ve ahora. En ese orden, para que no se escape lo que se cierre entre medias. Devuelve la marca del respaldo.
fn check_aside(seen: &copier::Seen, src: &Path, bak: &Path) -> io::Result<u64> {
    busy::must_be_free(bak)?;
    let mark = copier::mark(bak)?;
    match seen.changed(bak, &Cancel::default())? {
        Some(path) => Err(changed_meanwhile(&src.join(path.strip_prefix(bak).unwrap_or(&path)))),
        None => Ok(mark),
    }
}

fn changed_meanwhile(path: &Path) -> io::Error {
    io::Error::other(tr!(
        "la copia no coincide: {} cambió mientras se copiaba. Cierra el programa que usa esa carpeta y vuelve a intentarlo",
        "the copy does not match: {} changed while it was being copied. Close the program that uses that folder and try again",
        path.display()
    ))
}

pub(crate) fn create_link(kind: LinkKind, link: &Path, target: &Path) -> io::Result<()> {
    match kind {
        LinkKind::Symlink => links::symlink_dir(target, link),
        LinkKind::Junction => links::junction(target, link),
        LinkKind::Hardlink => Err(io::Error::other(t("un hardlink no sirve para carpetas", "a hardlink does not work for folders"))),
    }
}

/// El enlace existe, apunta exactamente al destino y se puede leer a través de él.
pub(crate) fn verify_link(link: &Path, target: &Path) -> io::Result<()> {
    if !safe_fs::is_link(link)? {
        return Err(io::Error::other(tr!("{} no es un enlace", "{} is not a link", link.display())));
    }
    let actual = fs::read_link(link)?;
    if !same_path(&actual, target) {
        return Err(io::Error::other(tr!(
            "el enlace apunta a {} en vez de a {}", "the link points to {} instead of {}",
            actual.display(),
            target.display()
        )));
    }
    fs::read_dir(link)?;
    Ok(())
}

/// Deja el disco como estaba antes de la operación y lo apunta en el journal.
fn rollback(op: &mut Operation, journal: &mut Journal) -> io::Result<()> {
    let result = undo_on_disk(op);
    match &result {
        Ok(()) => op.stage = Stage::RolledBack,
        Err(e) => {
            op.stage = Stage::RollbackFailed;
            let before = op.error.take().unwrap_or_default();
            op.error = Some(tr!("{before} | reversión: {e}", "{before} | rollback: {e}"));
        }
    }
    journal.put(op)?;
    result
}

/// Revierte mirando el estado real del disco, así funciona aunque la app se
/// haya caído en medio de cualquier paso. Nunca borra datos originales.
fn undo_on_disk(op: &Operation) -> io::Result<()> {
    let (src, dst) = (&op.source, &op.dest);

    // 1. Quitar el enlace del origen, solo si es el nuestro.
    if safe_fs::is_link(src).unwrap_or(false) {
        let target = fs::read_link(src)?;
        if !same_path(&target, dst) {
            return Err(io::Error::other(tr!(
                "{} es un enlace que no apunta a {}; no se toca", "{} is a link that does not point to {}; it is left untouched",
                src.display(),
                dst.display()
            )));
        }
        safe_fs::remove_link(src).map_err(io::Error::other)?;
    }

    // Con el original apartado, un programa pudo crear otra carpeta en su sitio: ni es el original ni se puede pisar.
    let away = if op.same_volume { dst.clone() } else { with_suffix(src, BACKUP_SUFFIX) };
    if op.stage >= Stage::SettingAside && present(src) && present(&away) {
        return Err(io::Error::other(tr!(
            "un programa creó otra carpeta en {}, y tus datos están en {}; no se borra nada", "a program created another folder at {}, and your data is at {}; nothing is deleted",
            src.display(),
            away.display()
        )));
    }

    // 2. Devolver el original a su sitio.
    if op.same_volume {
        if !present(src) && present(dst) && op.stage >= Stage::Moving {
            durable::rename(dst, src, SHORT)?;
        }
    } else {
        let bak = with_suffix(src, BACKUP_SUFFIX);
        if !present(src) && present(&bak) {
            durable::rename(&bak, src, SHORT)?;
        }
    }
    if !is_real_dir(src) {
        return Err(io::Error::other(tr!(
            "el original no está en {}; no se borra nada", "the original is not at {}; nothing is deleted",
            src.display()
        )));
    }

    // 3. Quitar la copia (solo ahora que el original está a salvo).
    if !op.same_volume {
        let staging = with_suffix(dst, STAGING_SUFFIX);
        // El destino solo es nuestro si llegamos a renombrar la copia (el
        // preflight comprobó que no existía al empezar).
        if present(dst) && op.stage >= Stage::RenamingCopy {
            durable::rename(dst, &staging, FRESH)?;
        }
        if present(&staging) {
            safe_fs::remove_staging(&staging).map_err(io::Error::other)?;
        }
    }

    // 4. Quitar las carpetas padre que creamos, si quedaron vacías.
    for dir in &op.created_dirs {
        let _ = safe_fs::remove_empty_dir(dir);
    }
    Ok(())
}

pub(crate) fn present(p: &Path) -> bool {
    fs::symlink_metadata(p).is_ok()
}

pub(crate) fn is_real_dir(p: &Path) -> bool {
    fs::symlink_metadata(p).is_ok_and(|m| m.is_dir() && !m.file_type().is_symlink())
}

#[cfg(test)]
mod tests;
