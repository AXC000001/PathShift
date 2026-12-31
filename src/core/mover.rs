//! Ejecuta "Mover y enlazar" paso a paso, con journal y rollback automático.
//!
//! Garantías (ver CLAUDE.md):
//! - Antes de ejecutar se repite el preflight: si algo bloquea, no se toca nada.
//! - Cada paso se apunta en el journal ANTES de hacerlo.
//! - Si un paso falla, se revierte todo lo anterior.
//! - La copia solo se borra cuando el original está de vuelta en su sitio.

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
use super::sys::links;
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
        return recover_undo(&mut op, journal);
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
    // Antes de quitar la otra copia, que esta esté en el disco y no solo en la memoria.
    durable::flush_tree(&op.dest)?;
    safe_fs::dispose_owned(&bak, permanent).map_err(io::Error::other)?;
    op.space_released = true;
    journal.put(&op)
}

/// «Deshacer»: devuelve los datos MÁS RECIENTES (los del destino) a su sitio
/// original y quita el enlace. No toca los sobrantes (`discard_leftovers`).
///
/// Si algo falla, el enlace queda como estaba y la operación sigue «completada».
pub fn undo(
    journal: &mut Journal,
    id: u64,
    copied_bytes: &AtomicU64,
    fault: Fault,
) -> io::Result<()> {
    let mut op = get_op(journal, id)?;
    if op.stage != Stage::Done {
        return Err(io::Error::other(t("solo se puede deshacer una operación completada", "only a completed operation can be undone")));
    }
    if op.registered {
        return Err(io::Error::other(t(
            "este enlace no lo creó PathShift: no hay nada que deshacer", "PathShift did not create this link: there is nothing to undo",
        )));
    }
    check_link(&op)?;
    let restore = with_suffix(&op.source, STAGING_SUFFIX);
    if present(&restore) {
        return Err(io::Error::other(tr!(
            "ya existe {}; revísalo antes de deshacer", "{} already exists; check it before undoing",
            restore.display()
        )));
    }

    op.stage = Stage::Undoing;
    journal.put(&op)?;
    let result = undo_steps(&op, &restore, copied_bytes, fault);
    op.stage = if result.is_ok() { Stage::Undone } else { Stage::Done };
    if let Err(e) = &result {
        op.error = Some(tr!("no se pudo deshacer: {e}", "could not undo: {e}"));
    }
    journal.put(&op)?;
    result
}

fn undo_steps(op: &Operation, restore: &Path, copied_bytes: &AtomicU64, fault: Fault) -> io::Result<()> {
    let (src, dst) = (&op.source, &op.dest);
    if op.same_volume {
        fault(Stage::Undoing)?;
        safe_fs::remove_link(src).map_err(io::Error::other)?;
        if let Err(e) = durable::rename(dst, src, SHORT) {
            create_link(op.kind, src, dst)?;
            return Err(e);
        }
        return Ok(());
    }

    // Copiar de vuelta y verificar, con el enlace todavía en su sitio.
    let prepared = copier::copy_tree(dst, restore, copied_bytes, &Cancel::default()).and_then(|(copied, seen)| {
        let found = copier::tally(restore)?;
        if found != copied {
            return Err(io::Error::other(t(
                "la copia de vuelta no coincide (¿alguna aplicación está escribiendo ahí?)", "the copy back does not match (is some application writing there?)",
            )));
        }
        fault(Stage::Undoing)?;
        seen.changed(dst, &Cancel::default())?.map_or(Ok(()), |path| Err(io::Error::other(tr!(
            "la copia de vuelta no coincide: {} cambió mientras se copiaba. Cierra el programa que usa esa carpeta y vuelve a intentarlo",
            "the copy back does not match: {} changed while it was being copied. Close the program that uses that folder and try again",
            path.display()
        ))))
    });
    if let Err(e) = prepared {
        if present(restore) {
            safe_fs::remove_staging(restore).map_err(io::Error::other)?;
        }
        return Err(e);
    }

    // Cambiar el enlace por la copia.
    safe_fs::remove_link(src).map_err(io::Error::other)?;
    if let Err(e) = durable::rename(restore, src, FRESH) {
        create_link(op.kind, src, dst)?;
        safe_fs::remove_staging(restore).map_err(io::Error::other)?;
        return Err(e);
    }
    Ok(())
}

/// Tras deshacer: manda a la Papelera la copia del destino y el `.bak`.
/// Solo si el original está de vuelta como carpeta real.
/// Con `permanent` (modo experto) se borra para siempre en vez de a la Papelera.
pub fn discard_leftovers(journal: &mut Journal, id: u64, permanent: bool) -> io::Result<()> {
    let mut op = get_op(journal, id)?;
    if op.stage != Stage::Undone || !is_real_dir(&op.source) {
        return Err(io::Error::other(t(
            "solo se pueden descartar sobrantes de una operación deshecha", "leftovers can only be discarded from an undone operation",
        )));
    }
    if superseded(journal.ops()).contains(&id) {
        return Err(io::Error::other(t(
            "una operación más reciente usa estas carpetas; sus copias se gestionan allí", "a newer operation uses these folders; its copies are managed there",
        )));
    }
    // Antes de quitar la otra copia, que esta esté en el disco y no solo en la memoria.
    durable::flush_tree(&op.source)?;
    if !op.same_volume && is_real_dir(&op.dest) {
        // Se renombra para que en la Papelera quede claro qué es.
        durable::rename(&op.dest, &with_suffix(&op.dest, OLD_SUFFIX), SHORT)?;
    }
    for path in leftovers(&op) {
        safe_fs::dispose_owned(&path, permanent).map_err(io::Error::other)?;
    }
    op.space_released = true;
    journal.put(&op)
}

/// Recuperación tras un apagón en medio de «Deshacer».
fn recover_undo(op: &mut Operation, journal: &mut Journal) -> io::Result<()> {
    let restore = with_suffix(&op.source, STAGING_SUFFIX);
    if safe_fs::is_link(&op.source).unwrap_or(false) {
        // No se llegó a cambiar el enlace: se descarta la copia a medias.
        if present(&restore) {
            safe_fs::remove_staging(&restore).map_err(io::Error::other)?;
        }
        op.stage = Stage::Done;
    } else if is_real_dir(&op.source) {
        op.stage = Stage::Undone; // ya había terminado
    } else if !op.same_volume && is_real_dir(&restore) {
        // Se quitó el enlace pero no se llegó a renombrar la copia (ya verificada).
        durable::rename(&restore, &op.source, FRESH)?;
        op.stage = Stage::Undone;
    } else if op.same_volume && is_real_dir(&op.dest) {
        durable::rename(&op.dest, &op.source, SHORT)?;
        op.stage = Stage::Undone;
    } else {
        // Volver a dejar el enlace: los datos siguen en el destino.
        create_link(op.kind, &op.source, &op.dest)?;
        op.stage = Stage::Done;
    }
    journal.put(op)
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
        durable::rename(&src, &dst, SHORT).map_err(at(Stage::Moving))?;
    } else {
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
            return Err((Stage::Verifying, io::Error::other(tr!(
                "la copia no coincide: {} cambió mientras se copiaba. Cierra el programa que usa esa carpeta y vuelve a intentarlo",
                "the copy does not match: {} changed while it was being copied. Close the program that uses that folder and try again",
                path.display()
            ))));
        }

        // Hasta aquí, cancelar era solo quitar la copia. Desde aquí se termina o se deshace solo.
        cancel.close().map_err(at(Stage::Verifying))?;
        enter(op, journal, fault, Stage::RenamingCopy)?;
        durable::rename(&staging, &dst, FRESH).map_err(at(Stage::RenamingCopy))?;

        enter(op, journal, fault, Stage::SettingAside)?;
        durable::rename(&src, &bak, SHORT).map_err(at(Stage::SettingAside))?;
    }

    enter(op, journal, fault, Stage::Linking)?;
    create_link(op.kind, &src, &dst).map_err(at(Stage::Linking))?;

    enter(op, journal, fault, Stage::VerifyingLink)?;
    verify_link(&src, &dst).map_err(at(Stage::VerifyingLink))?;
    Ok(())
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

#[cfg(all(test, windows))] // En Linux, en la etapa 4 (docs/linux.md).
mod tests {
    use super::*;
    use crate::core::preflight::strip_verbatim;
    use crate::core::safe_fs::test_util::{precious_dir, TempDir};
    use std::collections::BTreeMap;
    use std::path::PathBuf;
    use walkdir::WalkDir;

    const CROSS_STAGES: [Stage; 7] = [
        Stage::CreatingParent,
        Stage::Copying,
        Stage::Verifying,
        Stage::RenamingCopy,
        Stage::SettingAside,
        Stage::Linking,
        Stage::VerifyingLink,
    ];
    const SAME_STAGES: [Stage; 4] = [
        Stage::CreatingParent,
        Stage::Moving,
        Stage::Linking,
        Stage::VerifyingLink,
    ];

    struct Fixture {
        tmp: TempDir,
        src: PathBuf,
        dst: PathBuf,
        outside_file: PathBuf,
        journal: Journal,
        original: BTreeMap<String, String>,
    }

    impl Fixture {
        fn journal_path(&self) -> PathBuf {
            self.tmp.path().join("journal.json")
        }
    }

    /// Carpeta de app realista: subcarpetas, archivo grande, solo lectura y un enlace interno.
    fn fixture() -> Fixture {
        let tmp = TempDir::new();
        let (outside, outside_file) = precious_dir(tmp.path());
        let src = tmp.path().join("Roaming").join("App");
        fs::create_dir_all(src.join("cache").join("hondo")).unwrap();
        fs::write(src.join("config.json"), br#"{"tema":"oscuro"}"#).unwrap();
        fs::write(src.join("cache").join("hondo").join("blob.bin"), vec![42u8; 50_000]).unwrap();
        let ro = src.join("solo-lectura.txt");
        fs::write(&ro, b"ro").unwrap();
        let mut perms = fs::metadata(&ro).unwrap().permissions();
        perms.set_readonly(true);
        fs::set_permissions(&ro, perms).unwrap();
        crate::core::safe_fs::test_util::link(&outside, src.join("enlace-interno")).unwrap();

        let dst = tmp.path().join("OtroDisco").join("Datos").join("App");
        let journal = Journal::open(tmp.path().join("journal.json")).unwrap();
        let original = snapshot(&src);
        Fixture {
            tmp,
            src,
            dst,
            outside_file,
            journal,
            original,
        }
    }

    fn op(f: &Fixture, same_volume: bool) -> Operation {
        Operation {
            id: 1,
            source: f.src.clone(),
            dest: f.dst.clone(),
            kind: LinkKind::Junction,
            same_volume,
            stage: Stage::Planned,
            created_dirs: Vec::new(),
            error: None,
            bytes: 0,
            space_released: false,
            dest_volume: None,
            registered: false,
            in_master: false,
        }
    }

    /// Mueve con éxito y devuelve el id (1).
    fn moved(f: &mut Fixture, same_volume: bool) -> u64 {
        let o = op(f, same_volume);
        perform(o, &mut f.journal, &AtomicU64::new(0), &Cancel::default(), &no_fault).unwrap();
        1
    }

    /// Simula que la app escribió datos nuevos después de mover (van al destino).
    fn app_writes_after_move(f: &Fixture) -> BTreeMap<String, String> {
        fs::write(f.src.join("config.json"), br#"{"tema":"claro"}"#).unwrap();
        fs::write(f.src.join("nuevo.txt"), b"escrito tras mover").unwrap();
        snapshot(&f.dst)
    }

    fn fail_at(stage: Stage) -> impl Fn(Stage) -> io::Result<()> {
        move |s| {
            if s == stage {
                Err(io::Error::other("fallo simulado"))
            } else {
                Ok(())
            }
        }
    }

    /// Contenido de un árbol (ruta relativa -> resumen), sin seguir enlaces internos.
    fn snapshot(root: &Path) -> BTreeMap<String, String> {
        WalkDir::new(root)
            .follow_links(false)
            .min_depth(1)
            .into_iter()
            .map(|e| {
                let e = e.unwrap();
                let rel = e.path().strip_prefix(root).unwrap().display().to_string();
                let ft = e.file_type();
                let value = if ft.is_symlink() {
                    let t = strip_verbatim(&fs::read_link(e.path()).unwrap());
                    format!("-> {}", t.display().to_string().to_lowercase())
                } else if ft.is_dir() {
                    "<dir>".to_owned()
                } else {
                    let data = fs::read(e.path()).unwrap();
                    let sum: u64 = data.iter().map(|&b| u64::from(b)).sum();
                    format!("{} bytes, suma {sum}", data.len())
                };
                (rel, value)
            })
            .collect()
    }

    fn assert_original_intact(f: &Fixture, ctx: &str) {
        assert!(!safe_fs::is_link(&f.src).unwrap(), "{ctx}: el origen no debe ser un enlace");
        assert_eq!(snapshot(&f.src), f.original, "{ctx}: contenido del origen");
        assert!(!present(&f.dst), "{ctx}: el destino debe desaparecer");
        assert!(!present(&with_suffix(&f.dst, STAGING_SUFFIX)), "{ctx}: copia temporal");
        assert!(!present(&with_suffix(&f.src, BACKUP_SUFFIX)), "{ctx}: .bak");
        assert!(
            !present(&f.tmp.path().join("OtroDisco")),
            "{ctx}: las carpetas creadas se quitan"
        );
        assert_eq!(fs::read(&f.outside_file).unwrap(), b"no me borres", "{ctx}");
    }

    fn assert_linked(f: &Fixture) {
        assert!(safe_fs::is_link(&f.src).unwrap());
        assert!(same_path(&fs::read_link(&f.src).unwrap(), &f.dst));
        assert_eq!(snapshot(&f.dst), f.original);
        // A través del enlace se ve exactamente lo mismo.
        assert_eq!(snapshot(&f.src), f.original);
        assert_eq!(fs::read(&f.outside_file).unwrap(), b"no me borres");
    }

    #[test]
    fn cross_volume_success() {
        let mut f = fixture();
        let o = op(&f, false);
        let done = perform(o, &mut f.journal, &AtomicU64::new(0), &Cancel::default(), &no_fault).unwrap();

        assert_eq!(done.stage, Stage::Done);
        assert_linked(&f);
        // El original queda apartado, intacto, hasta "Liberar espacio".
        assert_eq!(snapshot(&with_suffix(&f.src, BACKUP_SUFFIX)), f.original);
        let reloaded = Journal::open(f.journal_path()).unwrap();
        assert_eq!(reloaded.get(1).unwrap().stage, Stage::Done);
    }

    #[test]
    fn same_volume_success() {
        let mut f = fixture();
        let o = op(&f, true);
        perform(o, &mut f.journal, &AtomicU64::new(0), &Cancel::default(), &no_fault).unwrap();
        assert_linked(&f);
        assert!(!present(&with_suffix(&f.src, BACKUP_SUFFIX)));
    }

    #[test]
    fn failure_at_any_step_restores_everything() {
        for (same_volume, stages) in [(false, &CROSS_STAGES[..]), (true, &SAME_STAGES[..])] {
            for &stage in stages {
                let ctx = format!("mismo disco={same_volume}, fallo en {stage:?}");
                let mut f = fixture();
                let o = op(&f, same_volume);
                let err = perform(o, &mut f.journal, &AtomicU64::new(0), &Cancel::default(), &fail_at(stage))
                    .unwrap_err();
                match err {
                    MoveError::Failed {
                        stage: s, rollback, ..
                    } => {
                        assert_eq!(s, stage, "{ctx}");
                        assert!(rollback.is_ok(), "{ctx}: {rollback:?}");
                    }
                    other => panic!("{ctx}: error inesperado {other}"),
                }
                assert_original_intact(&f, &ctx);
                assert_eq!(f.journal.get(1).unwrap().stage, Stage::RolledBack, "{ctx}");
            }
        }
    }

    #[test]
    fn cancelling_while_copying_leaves_no_trace() {
        for stage in [Stage::CreatingParent, Stage::Copying, Stage::Verifying] {
            let mut f = fixture();
            let (o, cancel) = (op(&f, false), Cancel::default());
            let ask = |s: Stage| {
                if s == stage {
                    assert!(cancel.ask());
                }
                Ok(())
            };
            let err = perform(o, &mut f.journal, &AtomicU64::new(0), &cancel, &ask).unwrap_err();
            assert!(matches!(err, MoveError::Cancelled), "{stage:?}: {err}");
            assert_original_intact(&f, &format!("cancelada en {stage:?}"));
            assert_eq!(f.journal.get(1).unwrap().stage, Stage::RolledBack);
        }
    }

    #[test]
    fn it_is_too_late_to_cancel_once_the_copy_is_good() {
        for (same_volume, stage) in [(false, Stage::RenamingCopy), (false, Stage::SettingAside), (false, Stage::Linking), (true, Stage::Moving)] {
            let mut f = fixture();
            let (o, cancel) = (op(&f, same_volume), Cancel::default());
            let ask = |s: Stage| {
                if s == stage {
                    assert!(!cancel.ask(), "{stage:?}");
                }
                Ok(())
            };
            let done = perform(o, &mut f.journal, &AtomicU64::new(0), &cancel, &ask).unwrap();
            assert_eq!(done.stage, Stage::Done);
            assert_linked(&f);
        }
    }

    #[test]
    fn a_failure_after_the_copy_is_not_a_cancellation() {
        let mut f = fixture();
        let (o, cancel) = (op(&f, false), Cancel::default());
        let fail = |s: Stage| {
            if s == Stage::Linking {
                cancel.ask();
                return Err(io::Error::other("fallo"));
            }
            Ok(())
        };
        let err = perform(o, &mut f.journal, &AtomicU64::new(0), &cancel, &fail).unwrap_err();
        assert!(matches!(err, MoveError::Failed { rollback: Ok(()), .. }), "{err}");
        assert_original_intact(&f, "tarde");
    }

    #[test]
    fn crash_mid_operation_is_recovered_on_restart() {
        for (same_volume, stages) in [(false, &CROSS_STAGES[..]), (true, &SAME_STAGES[..])] {
            for &stage in stages {
                let ctx = format!("mismo disco={same_volume}, apagón en {stage:?}");
                let mut f = fixture();
                let mut o = op(&f, same_volume);
                f.journal.put(&o).unwrap();
                // "Apagón": el paso falla y nadie revierte.
                run_steps(&mut o, &mut f.journal, &AtomicU64::new(0), &Cancel::default(), &fail_at(stage))
                    .unwrap_err();

                // Al volver a abrir la app:
                let mut journal = Journal::open(f.journal_path()).unwrap();
                let pending: Vec<u64> = journal.incomplete().map(|o| o.id).collect();
                assert_eq!(pending, vec![1], "{ctx}");
                rollback_incomplete(&mut journal, 1).unwrap();
                assert_original_intact(&f, &ctx);
            }
        }
    }

    #[test]
    fn crash_during_copy_removes_partial_copy() {
        let mut f = fixture();
        let mut o = op(&f, false);
        o.stage = Stage::Copying;
        let staging = with_suffix(&f.dst, STAGING_SUFFIX);
        fs::create_dir_all(staging.join("a-medias")).unwrap();
        fs::write(staging.join("a-medias").join("trozo.bin"), b"123").unwrap();
        o.created_dirs = vec![
            f.tmp.path().join("OtroDisco").join("Datos"),
            f.tmp.path().join("OtroDisco"),
        ];
        f.journal.put(&o).unwrap();

        rollback_incomplete(&mut f.journal, 1).unwrap();
        assert_original_intact(&f, "copia a medias");
    }

    #[test]
    fn rollback_never_deletes_copy_when_original_is_missing() {
        let mut f = fixture();
        // Situación anómala: hay copia en destino pero el original no está ni en su sitio ni en .bak.
        fs::create_dir_all(f.dst.parent().unwrap()).unwrap();
        copier::copy_tree(&f.src, &f.dst, &AtomicU64::new(0), &Cancel::default()).unwrap();
        fs::rename(&f.src, f.tmp.path().join("perdido")).unwrap();
        let mut o = op(&f, false);
        o.stage = Stage::Linking;
        f.journal.put(&o).unwrap();

        assert!(rollback_incomplete(&mut f.journal, 1).is_err());
        assert_eq!(snapshot(&f.dst), f.original, "la copia debe seguir intacta");
        assert_eq!(f.journal.get(1).unwrap().stage, Stage::RollbackFailed);
    }

    #[test]
    fn rollback_leaves_foreign_link_alone() {
        let mut f = fixture();
        let elsewhere = f.tmp.path().join("otra-cosa");
        fs::rename(&f.src, &elsewhere).unwrap();
        crate::core::safe_fs::test_util::link(&elsewhere, &f.src).unwrap();
        let mut o = op(&f, false);
        o.stage = Stage::Linking;
        f.journal.put(&o).unwrap();

        assert!(rollback_incomplete(&mut f.journal, 1).is_err());
        assert!(safe_fs::is_link(&f.src).unwrap(), "el enlace ajeno sigue ahí");
        assert_eq!(snapshot(&elsewhere), f.original);
    }

    #[test]
    fn execute_refuses_when_preflight_blocks() {
        let mut f = fixture();
        fs::create_dir_all(&f.dst).unwrap(); // el destino ya existe
        let err = execute(
            &f.src,
            &f.dst,
            LinkKind::Junction,
            preflight::Options::default(),
            &mut f.journal,
            &AtomicU64::new(0), &Cancel::default(),
            &no_fault,
        )
        .unwrap_err();
        assert!(matches!(err, MoveError::Blocked(_)), "{err}");
        assert!(f.journal.ops().is_empty());
        assert_eq!(snapshot(&f.src), f.original);
    }

    #[test]
    fn undo_brings_back_the_latest_data() {
        for same_volume in [false, true] {
            let mut f = fixture();
            let id = moved(&mut f, same_volume);
            let latest = app_writes_after_move(&f);
            assert_ne!(latest, f.original);

            undo(&mut f.journal, id, &AtomicU64::new(0), &no_fault).unwrap();

            assert!(!safe_fs::is_link(&f.src).unwrap(), "ya no es un enlace");
            assert_eq!(snapshot(&f.src), latest, "volvieron los datos MÁS RECIENTES");
            assert!(!present(&with_suffix(&f.src, STAGING_SUFFIX)));
            assert_eq!(f.journal.get(id).unwrap().stage, Stage::Undone);
            if !same_volume {
                // Los sobrantes siguen ahí hasta que el usuario los mande a la Papelera.
                assert_eq!(snapshot(&f.dst), latest);
                let found = leftovers(f.journal.get(id).unwrap());
                assert_eq!(found.len(), 2, "{found:?}"); // .bak + copia del destino
            }
            assert_eq!(fs::read(&f.outside_file).unwrap(), b"no me borres");
        }
    }

    #[test]
    fn failed_undo_keeps_the_link_working() {
        for same_volume in [false, true] {
            let mut f = fixture();
            let id = moved(&mut f, same_volume);
            let latest = app_writes_after_move(&f);

            let r = undo(&mut f.journal, id, &AtomicU64::new(0), &fail_at(Stage::Undoing));

            assert!(r.is_err());
            let o = f.journal.get(id).unwrap().clone();
            assert_eq!(o.stage, Stage::Done);
            check_link(&o).unwrap();
            assert_eq!(snapshot(&f.src), latest);
            assert!(!present(&with_suffix(&f.src, STAGING_SUFFIX)), "sin restos");
        }
    }

    #[test]
    fn crash_during_undo_before_switching_keeps_link() {
        let mut f = fixture();
        let id = moved(&mut f, false);
        // Apagón mientras se copiaba de vuelta: copia a medias, enlace intacto.
        let restore = with_suffix(&f.src, STAGING_SUFFIX);
        fs::create_dir_all(&restore).unwrap();
        fs::write(restore.join("trozo"), b"12").unwrap();
        let mut o = f.journal.get(id).unwrap().clone();
        o.stage = Stage::Undoing;
        f.journal.put(&o).unwrap();

        rollback_incomplete(&mut f.journal, id).unwrap();

        let o = f.journal.get(id).unwrap().clone();
        assert_eq!(o.stage, Stage::Done);
        check_link(&o).unwrap();
        assert!(!present(&restore));
    }

    #[test]
    fn crash_during_undo_after_removing_link_finishes_undo() {
        let mut f = fixture();
        let id = moved(&mut f, false);
        let latest = app_writes_after_move(&f);
        // Apagón justo después de quitar el enlace (la copia ya estaba verificada).
        let restore = with_suffix(&f.src, STAGING_SUFFIX);
        copier::copy_tree(&f.dst, &restore, &AtomicU64::new(0), &Cancel::default()).unwrap();
        safe_fs::remove_link(&f.src).unwrap();
        let mut o = f.journal.get(id).unwrap().clone();
        o.stage = Stage::Undoing;
        f.journal.put(&o).unwrap();

        rollback_incomplete(&mut f.journal, id).unwrap();

        assert_eq!(f.journal.get(id).unwrap().stage, Stage::Undone);
        assert!(is_real_dir(&f.src));
        assert_eq!(snapshot(&f.src), latest);
    }

    #[test]
    fn release_and_discard_refuse_unsafe_states() {
        let mut f = fixture();
        let id = moved(&mut f, false);
        // Enlace roto: no se puede liberar el respaldo.
        safe_fs::remove_link(&f.src).unwrap();
        assert!(release_space(&mut f.journal, id, true).is_err());
        assert_eq!(snapshot(&with_suffix(&f.src, BACKUP_SUFFIX)), f.original);
        // Operación sin deshacer: no hay sobrantes que descartar.
        assert!(discard_leftovers(&mut f.journal, id, true).is_err());
        assert!(is_real_dir(&f.dst));
    }

    #[test]
    fn permanent_release_and_discard_delete_only_backups() {
        let mut f = fixture();
        let id = moved(&mut f, false);
        let bak = with_suffix(&f.src, BACKUP_SUFFIX);
        release_space(&mut f.journal, id, true).unwrap();
        assert!(!present(&bak), "respaldo borrado para siempre");
        check_link(f.journal.get(id).unwrap()).unwrap();
        assert_eq!(snapshot(&f.src), f.original, "los datos siguen accesibles por el enlace");

        undo(&mut f.journal, id, &AtomicU64::new(0), &no_fault).unwrap();
        discard_leftovers(&mut f.journal, id, true).unwrap();
        assert!(!present(&f.dst));
        assert!(!present(&with_suffix(&f.dst, OLD_SUFFIX)));
        assert_eq!(snapshot(&f.src), f.original, "los datos volvieron y siguen ahí");
        assert_eq!(fs::read(&f.outside_file).unwrap(), b"no me borres");
    }

    #[test]
    fn old_undone_op_does_not_claim_newer_backups() {
        let mut f = fixture();
        let id = moved(&mut f, false);
        undo(&mut f.journal, id, &AtomicU64::new(0), &no_fault).unwrap();
        // El usuario vuelve a mover la misma carpeta a otro sitio.
        let dst2 = f.tmp.path().join("OtroDisco").join("App");
        let mut o2 = op(&f, false);
        o2.id = 2;
        o2.dest = dst2;
        let bak = with_suffix(&f.src, BACKUP_SUFFIX);
        let old_bak = f.tmp.path().join("bak-viejo");
        fs::rename(&bak, &old_bak).unwrap(); // que el .bak viejo no estorbe
        perform(o2, &mut f.journal, &AtomicU64::new(0), &Cancel::default(), &no_fault).unwrap();
        assert!(is_real_dir(&bak), "el .bak ahora es de la operación 2");

        assert_eq!(superseded(f.journal.ops()), [id].into());
        assert!(discard_leftovers(&mut f.journal, id, true).is_err());
        assert!(is_real_dir(&bak), "no se tocó el respaldo de la operación nueva");
        assert!(is_real_dir(&f.dst));
    }

    #[test]
    fn only_finished_ops_without_leftovers_leave_the_history() {
        let mut f = fixture();
        let id = moved(&mut f, false);
        // Completada: tiene un enlace vivo, no se olvida.
        assert!(forget(&mut f.journal, id).is_err());
        undo(&mut f.journal, id, &AtomicU64::new(0), &no_fault).unwrap();
        // Deshecha pero con copias sobrantes en disco: tampoco.
        assert!(!mover_leftovers_empty(&f, id));
        assert!(forget(&mut f.journal, id).is_err());
        discard_leftovers(&mut f.journal, id, true).unwrap();
        // Ya no queda nada: se quita del registro y el disco no cambia.
        let before = snapshot(&f.src);
        forget(&mut f.journal, id).unwrap();
        assert!(f.journal.get(id).is_none());
        assert_eq!(snapshot(&f.src), before);
        assert_eq!(fs::read(&f.outside_file).unwrap(), b"no me borres");
        // Y se guardó: al reabrir el registro sigue sin estar.
        let reopened = Journal::open(f.journal_path()).unwrap();
        assert!(reopened.get(id).is_none());
    }

    fn mover_leftovers_empty(f: &Fixture, id: u64) -> bool {
        leftovers(f.journal.get(id).unwrap()).is_empty()
    }

    #[test]
    fn registered_link_is_watched_but_never_undone_or_released() {
        let tmp = TempDir::new();
        let (data, file) = precious_dir(tmp.path());
        let link = tmp.path().join("Ajeno");
        crate::core::safe_fs::test_util::link(&data, &link).unwrap();
        let mut journal = Journal::open(tmp.path().join("j.json")).unwrap();

        let id = register(&mut journal, &link, &data, LinkKind::Junction).unwrap();
        assert!(register(&mut journal, &link, &data, LinkKind::Junction).is_err(), "ya registrado");
        let op = journal.get(id).unwrap().clone();
        assert!(op.registered && op.stage == Stage::Done);
        check_link(&op).unwrap();

        assert!(undo(&mut journal, id, &AtomicU64::new(0), &no_fault).is_err());
        assert!(release_space(&mut journal, id, true).is_err());
        assert!(safe_fs::is_link(&link).unwrap());

        unregister(&mut journal, id).unwrap();
        assert!(journal.get(id).is_none());
        assert!(safe_fs::is_link(&link).unwrap(), "el enlace sigue ahí");
        assert!(file.exists());
    }

    #[test]
    fn register_refuses_a_changed_link_and_unregister_refuses_moves() {
        let mut f = fixture();
        let id = moved(&mut f, false);
        assert!(unregister(&mut f.journal, id).is_err(), "una operación real no se olvida");
        let elsewhere = f.tmp.path().join("otro");
        assert!(register(&mut f.journal, &f.src, &elsewhere, LinkKind::Junction).is_err());
    }

    #[test]
    fn what_a_program_saves_while_copying_is_never_left_behind() {
        let mut f = fixture();
        let file = f.src.join("config.json");
        let save = |s: Stage| if s == Stage::Verifying { fs::write(&file, b"lo ultimo que guardo") } else { Ok(()) };
        let op = op(&f, false);
        let err = perform(op, &mut f.journal, &AtomicU64::new(0), &Cancel::default(), &save).unwrap_err();
        assert!(matches!(&err, MoveError::Failed { rollback: Ok(()), error, .. } if error.contains("config.json")), "{err}");
        assert!(!safe_fs::is_link(&f.src).unwrap() && !present(&f.dst), "sigue en su sitio");
        assert_eq!(fs::read(f.src.join("config.json")).unwrap(), b"lo ultimo que guardo");

        // Al deshacer, lo mismo: el enlace sigue y nada se pierde.
        let mut f = fixture();
        let id = moved(&mut f, false);
        let file = f.src.join("config.json");
        let save = |s: Stage| if s == Stage::Undoing { fs::write(&file, b"lo ultimo que guardo") } else { Ok(()) };
        assert!(undo(&mut f.journal, id, &AtomicU64::new(0), &save).is_err());
        assert!(safe_fs::is_link(&f.src).unwrap());
        assert_eq!(fs::read(f.src.join("config.json")).unwrap(), b"lo ultimo que guardo");
    }

    #[test]
    fn program_that_opens_the_folder_while_copying_is_named() {
        for (same_volume, stage) in [(false, Stage::SettingAside), (true, Stage::Moving)] {
            let mut f = fixture();
            let op = op(&f, same_volume);
            let held = std::cell::RefCell::new(None);
            let file = f.src.join("config.json");
            let open_late = |s: Stage| {
                if s == stage {
                    *held.borrow_mut() = Some(fs::File::open(&file)?);
                }
                Ok(())
            };
            let err = perform(op, &mut f.journal, &AtomicU64::new(0), &Cancel::default(), &open_late).unwrap_err();
            held.take();
            let me = std::env::current_exe().unwrap();
            let me = me.file_name().unwrap().to_string_lossy().into_owned();
            assert!(err.to_string().contains(&me), "{err}");
            assert!(matches!(err, MoveError::Failed { rollback: Ok(()), .. }));
            assert_original_intact(&f, "en uso");
        }
    }

    #[test]
    fn execute_refuses_an_open_folder_before_copying() {
        let mut f = fixture();
        let held = fs::File::open(f.src.join("config.json")).unwrap();
        let (src, dst) = (f.src.clone(), f.dst.clone());
        let run = |f: &mut Fixture| {
            let copied = AtomicU64::new(0);
            execute(&src, &dst, LinkKind::Junction, Default::default(), &mut f.journal, &copied, &Cancel::default(), &no_fault)
        };
        assert!(matches!(run(&mut f), Err(MoveError::Blocked(_))));
        assert!(f.journal.ops().is_empty() && !dst.exists());
        drop(held);
        run(&mut f).unwrap();
    }

    #[test]
    fn execute_end_to_end() {
        let mut f = fixture();
        let done = execute(
            &f.src,
            &f.dst,
            LinkKind::Junction,
            preflight::Options::default(),
            &mut f.journal,
            &AtomicU64::new(0), &Cancel::default(),
            &no_fault,
        )
        .unwrap();
        assert_eq!(done.stage, Stage::Done);
        assert_linked(&f);
    }
}
