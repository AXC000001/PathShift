//! «Deshacer» un movimiento terminado, quitar lo que sobra después y recuperarse de un apagón a la mitad.

use std::io;
use std::path::Path;
use std::sync::atomic::AtomicU64;

use super::{check_backup, check_link, create_link, get_op, is_real_dir, leftovers, present, superseded, Fault};
use crate::core::copier::{self, Cancel};
use crate::core::durable::{self, FRESH, SHORT};
use crate::core::i18n::t;
use crate::core::journal::{Journal, Operation, Stage};
use crate::core::preflight::{with_suffix, BACKUP_SUFFIX};
use crate::core::safe_fs::{self, OLD_SUFFIX, STAGING_SUFFIX};
use crate::core::sys::in_use::BLOCKS_RENAME;
use crate::core::busy;
use crate::tr;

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
    if !op.same_volume {
        busy::must_be_free(&op.dest)?;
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
        let found = seen.tally(restore, &Cancel::default())?;
        if found != copied {
            return Err(io::Error::other(t(
                "la copia de vuelta no coincide (¿alguna aplicación está escribiendo ahí?)", "the copy back does not match (is some application writing there?)",
            )));
        }
        fault(Stage::Undoing)?;
        nothing_saved(&seen, dst)?;
        Ok(seen)
    });
    let seen = match prepared {
        Ok(seen) => seen,
        Err(e) => {
            if present(restore) {
                safe_fs::remove_staging(restore).map_err(io::Error::other)?;
            }
            return Err(e);
        }
    };

    // Cambiar el enlace por la copia.
    safe_fs::remove_link(src).map_err(io::Error::other)?;
    // Sin el enlace ya no llega nadie más. En Linux, lo que se guardó en el último momento se ve ahora.
    let last = if BLOCKS_RENAME { Ok(()) } else { nothing_saved(&seen, dst) };
    if let Err(e) = last.and_then(|()| durable::rename(restore, src, FRESH)) {
        create_link(op.kind, src, dst)?;
        safe_fs::remove_staging(restore).map_err(io::Error::other)?;
        return Err(e);
    }
    Ok(())
}

/// Lo que un programa guarde en `dst` mientras se copia de vuelta no está en la copia.
fn nothing_saved(seen: &copier::Seen, dst: &Path) -> io::Result<()> {
    // En este orden: lo que se cierre entre medias ya se nota después.
    busy::must_be_free(dst)?;
    seen.changed(dst, &Cancel::default())?.map_or(Ok(()), |path| Err(io::Error::other(tr!(
        "la copia de vuelta no coincide: {} cambió mientras se copiaba. Cierra el programa que usa esa carpeta y vuelve a intentarlo",
        "the copy back does not match: {} changed while it was being copied. Close the program that uses that folder and try again",
        path.display()
    ))))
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
    let bak = with_suffix(&op.source, BACKUP_SUFFIX);
    for path in leftovers(&op) {
        if path == bak { check_backup(&op, &bak)? } else { busy::must_be_free(&path)? }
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
pub(super) fn recover_undo(op: &mut Operation, journal: &mut Journal) -> io::Result<()> {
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
