//! «Deshacer» un movimiento terminado, y recuperarse de un apagón a la mitad.

use std::io;
use std::path::Path;
use std::sync::atomic::AtomicU64;

use super::aside::clear_the_way;
use super::rollback::{is_home, Kept};
use super::{check_link, create_link, get_op, is_real_dir, present, Fault};
use crate::core::copier::{self, Cancel};
use crate::core::durable::{self, FRESH, SHORT};
use crate::core::i18n::t;
use crate::core::journal::{Journal, Operation, Stage};
use crate::core::preflight::with_suffix;
use crate::core::safe_fs::{self, STAGING_SUFFIX};
use crate::core::sys::{files, in_use::BLOCKS_RENAME};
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
    // En el mismo disco vuelve la propia carpeta. Si hay que copiar, se apunta cuál es cuando la copia sea buena.
    op.home = if op.same_volume { files::id(&op.dest).ok() } else { None };
    op.spare_mark = None;
    journal.put(&op)?;
    let result = undo_steps(&mut op, journal, &restore, copied_bytes, fault);
    op.stage = if result.is_ok() { Stage::Undone } else { Stage::Done };
    if let Err(e) = &result {
        op.error = Some(tr!("no se pudo deshacer: {e}", "could not undo: {e}"));
    }
    journal.put(&op)?;
    result
}

fn undo_steps(op: &mut Operation, journal: &mut Journal, restore: &Path, copied_bytes: &AtomicU64, fault: Fault) -> io::Result<()> {
    let (src, dst) = (&op.source.clone(), &op.dest.clone());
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
        op.spare_mark = Some(nothing_saved(&seen, dst)?);
        op.home = files::id(restore).ok();
        journal.put(op)?;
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
    let last = if BLOCKS_RENAME { Ok(()) } else { nothing_saved(&seen, dst).map(|_| ()) };
    if let Err(e) = last.and_then(|()| durable::rename(restore, src, FRESH)) {
        create_link(op.kind, src, dst)?;
        safe_fs::remove_staging(restore).map_err(io::Error::other)?;
        return Err(e);
    }
    Ok(())
}

/// Lo que un programa guarde en `dst` mientras se copia de vuelta no está en la copia. Devuelve la marca de cómo queda.
fn nothing_saved(seen: &copier::Seen, dst: &Path) -> io::Result<u64> {
    // En este orden: lo que se cierre o se guarde entre medias ya se nota después.
    busy::must_be_free(dst)?;
    let mark = copier::mark(dst)?;
    seen.changed(dst, &Cancel::default())?.map_or(Ok(mark), |path| Err(io::Error::other(tr!(
        "la copia de vuelta no coincide: {} cambió mientras se copiaba. Cierra el programa que usa esa carpeta y vuelve a intentarlo",
        "the copy back does not match: {} changed while it was being copied. Close the program that uses that folder and try again",
        path.display()
    ))))
}

/// Recuperación tras un apagón en medio de «Deshacer». Si un programa creó otra carpeta en el origen, devuelve dónde quedó.
///
/// Solo se da por deshecha si se comprueba que los datos volvieron. Si no, los buenos son los del destino, enteros: se
/// vuelve al enlace.
pub(super) fn recover_undo(op: &mut Operation, journal: &mut Journal) -> io::Result<Vec<Kept>> {
    let (src, dst) = (op.source.clone(), op.dest.clone());
    let restore = with_suffix(&src, STAGING_SUFFIX);
    let mut kept = Vec::new();
    op.stage = if safe_fs::is_link(&src).unwrap_or(false) {
        // No se llegó a cambiar el enlace: se descarta la copia a medias.
        if present(&restore) {
            safe_fs::remove_staging(&restore).map_err(io::Error::other)?;
        }
        Stage::Done
    } else if is_home(op, &src) || op.same_volume && is_real_dir(&src) && !present(&dst) {
        Stage::Undone // ya había terminado
    } else {
        // Lo que iba a volver, si estaba listo: en el mismo disco, la propia carpeta; si no, la copia ya comprobada.
        let ready = match op.same_volume {
            true => is_real_dir(&dst).then_some(&dst),
            false => is_home(op, &restore).then_some(&restore),
        };
        if ready.is_none() && !is_real_dir(&dst) {
            return Err(io::Error::other(tr!("no se encuentran tus datos en {}", "your data cannot be found at {}", dst.display())));
        }
        if present(&src) {
            kept.push(Kept::New(clear_the_way(&src, ready.unwrap_or(&dst))?));
        }
        if let Some(back) = ready {
            durable::rename(back, &src, FRESH)?;
            Stage::Undone
        } else {
            if present(&restore) {
                safe_fs::remove_staging(&restore).map_err(io::Error::other)?;
            }
            create_link(op.kind, &src, &dst)?;
            Stage::Done
        }
    };
    journal.put(op)?;
    Ok(kept)
}
