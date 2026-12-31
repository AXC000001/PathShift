//! «Revertir»: dejar todo como estaba cuando un movimiento falla o se queda a medias.
//!
//! Se mira el estado real del disco, así vale tras un fallo y tras un apagón en cualquier paso. Nunca se borran datos
//! originales, y del destino solo se quita la copia que hizo PathShift y tal como la dejó.

use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use super::aside::{clear_the_way, kept_at};
use super::undo::recover_undo;
use super::{check_link, get_op, is_real_dir, present};
use crate::core::durable::{self, FRESH, SHORT};
use crate::core::journal::{Journal, Operation, Stage};
use crate::core::preflight::{same_path, with_suffix, BACKUP_SUFFIX};
use crate::core::safe_fs::{self, STAGING_SUFFIX};
use crate::core::sys::files;
use crate::core::{busy, copier, volume};
use crate::tr;

/// Cómo acabó.
#[derive(Debug, PartialEq, Eq)]
pub enum Reverted {
    /// Todo volvió a su sitio, y esto se quedó en el disco.
    Back(Vec<Kept>),
    /// No había nada que revertir: el movimiento había terminado.
    Finished,
}

/// Lo que se quedó en el disco al revertir, para decir dónde está.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kept {
    /// La carpeta que un programa creó en medio, ya apartada.
    New(PathBuf),
    /// Lo que hay en el destino: no es la copia que se hizo, o cambió después.
    Changed(PathBuf),
    /// La copia, en un disco que no está conectado.
    Unplugged(PathBuf),
}

impl fmt::Display for Kept {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&match self {
            Kept::New(path) => kept_at(path),
            Kept::Changed(path) => tr!(
                "Lo que hay en {} no se borró, porque no es la copia que hizo PathShift o cambió después: mira si te hace falta algo de ahí.",
                "What is at {} was not deleted, because it is not the copy that PathShift made or it changed afterwards: check if you need anything from there.",
                path.display()
            ),
            Kept::Unplugged(path) => tr!(
                "El disco de {} no está conectado, y puede quedar ahí una copia: cuando lo conectes, puedes borrarla.",
                "The drive of {} is not connected, and a copy may be left there: once you connect it, you can delete it.",
                path.display()
            ),
        })
    }
}

/// Deja en un estado coherente una operación que quedó a medias
/// (p. ej. la app se cerró en medio de mover o de deshacer).
pub fn rollback_incomplete(journal: &mut Journal, id: u64) -> io::Result<Reverted> {
    let mut op = get_op(journal, id)?;
    if op.stage == Stage::Undoing {
        return recover_undo(&mut op, journal).map(Reverted::Back);
    }
    if already_linked(&op) {
        op.stage = Stage::Done;
        op.error = None;
        journal.put(&op)?;
        return Ok(Reverted::Finished);
    }
    rollback(&mut op, journal).map(Reverted::Back)
}

/// ¿Está puesto el enlace? Entonces el movimiento terminó, aunque no diera tiempo a apuntarlo: desde ahí los programas
/// guardan en el destino, y volver al original de antes perdería eso. Con el disco desconectado también: lo dirá
/// «Mis enlaces». Si el destino ya no existe y su disco sí está, queda el respaldo: se revierte.
fn already_linked(op: &Operation) -> bool {
    let ours = safe_fs::is_link(&op.source).unwrap_or(false) && fs::read_link(&op.source).is_ok_and(|to| same_path(&to, &op.dest));
    ours && (check_link(op).is_ok() || unplugged(op))
}

/// ¿Falta el disco del destino? Si no se apuntó cuál era, no se sabe.
fn unplugged(op: &Operation) -> bool {
    op.dest_volume.as_ref().is_some_and(|disk| !volume::is_connected(&op.dest, disk))
}

/// ¿Es `path` la carpeta que tiene que acabar en el origen? Si no se llegó a apuntar cuál es, no.
pub(super) fn is_home(op: &Operation, path: &Path) -> bool {
    op.home.is_some_and(|home| files::id(path).is_ok_and(|id| id == home))
}

/// Deja el disco como estaba antes de la operación y lo apunta en el journal.
pub(super) fn rollback(op: &mut Operation, journal: &mut Journal) -> io::Result<Vec<Kept>> {
    let result = undo_on_disk(op);
    match &result {
        Ok(_) => op.stage = Stage::RolledBack,
        Err(e) => {
            op.stage = Stage::RollbackFailed;
            let before = op.error.take().unwrap_or_default();
            op.error = Some(tr!("{before} | reversión: {e}", "{before} | rollback: {e}"));
        }
    }
    journal.put(op)?;
    result
}

fn undo_on_disk(op: &Operation) -> io::Result<Vec<Kept>> {
    let (src, dst) = (&op.source, &op.dest);
    let mut kept = Vec::new();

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
    if op.stage >= Stage::Moving && present(src) && present(&away) && !is_home(op, src) {
        kept.push(Kept::New(clear_the_way(src, &away)?));
    }

    // 2. Devolver el original a su sitio.
    if !present(src) && present(&away) && (!op.same_volume || op.stage >= Stage::Moving) {
        durable::rename(&away, src, SHORT)?;
    }
    if !is_real_dir(src) {
        return Err(io::Error::other(tr!(
            "el original no está en {}; no se borra nada", "the original is not at {}; nothing is deleted",
            src.display()
        )));
    }

    // 3. Quitar la copia (solo ahora que el original está a salvo).
    if !op.same_volume && op.stage >= Stage::Copying {
        kept.extend(if unplugged(op) { Some(Kept::Unplugged(dst.clone())) } else { remove_copy(op)? });
    }

    // 4. Quitar las carpetas padre que creamos, si quedaron vacías.
    for dir in &op.created_dirs {
        let _ = safe_fs::remove_empty_dir(dir);
    }
    Ok(kept)
}

/// Quita la copia del destino, y nada más: otra carpeta, o la copia con algo nuevo, puede no estar en ningún otro sitio.
fn remove_copy(op: &Operation) -> io::Result<Option<Kept>> {
    let dst = &op.dest;
    let staging = with_suffix(dst, STAGING_SUFFIX);
    let as_it_was = || op.spare_mark.is_some_and(|mark| copier::mark(dst).is_ok_and(|now| now == mark));
    // Si la copia sigue con su nombre de paso, lo del destino es de otro.
    if present(dst) && !present(&staging) && as_it_was() {
        // Es la copia, y un programa la usa: se dice cuál y se puede repetir, en vez de dejarla ahí olvidada.
        busy::must_be_free(dst)?;
        // Otra vez, por si guardó algo justo antes de soltarla.
        if as_it_was() {
            durable::rename(dst, &staging, FRESH)?;
        }
    }
    if present(&staging) {
        safe_fs::remove_staging(&staging).map_err(io::Error::other)?;
    }
    Ok(present(dst).then(|| Kept::Changed(dst.clone())))
}
