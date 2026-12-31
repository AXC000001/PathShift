//! Quitar el respaldo («Liberar espacio») y lo que sobra tras deshacer. Nada se quita sin comprobar antes la otra copia,
//! y si se queda a medias se dice.

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

use super::{check_link, get_op, is_real_dir, leftovers, present, superseded};
use crate::core::copier;
use crate::core::durable::{self, SHORT};
use crate::core::i18n::t;
use crate::core::journal::{Journal, Operation, Stage};
use crate::core::preflight::{with_suffix, BACKUP_SUFFIX};
use crate::core::safe_fs::{self, SafeFsError, OLD_SUFFIX};
use crate::core::{busy, count, human_bytes};
use crate::tr;

/// Se quitó una parte y el resto no: quien lo cuente no puede decir que no se borró nada.
#[derive(Debug)]
struct Halfway(String);

impl fmt::Display for Halfway {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Halfway {}

pub fn halfway(text: String) -> io::Error {
    io::Error::other(Halfway(text))
}

/// ¿Llegó a borrarse algo antes de fallar?
pub fn was_halfway(e: &io::Error) -> bool {
    e.get_ref().is_some_and(|e| e.is::<Halfway>())
}

/// Cómo se quita cada carpeta. Las pruebas ponen otra para que falle a la mitad.
pub(super) type Dispose<'a> = &'a dyn Fn(&Path) -> Result<(), SafeFsError>;

/// «Liberar espacio»: manda a la Papelera el original apartado (`.bak`).
/// Solo si la operación está completa y el enlace funciona.
/// Con `permanent` (modo experto) se borra para siempre en vez de a la Papelera.
pub fn release_space(journal: &mut Journal, id: u64, permanent: bool) -> io::Result<()> {
    release_with(journal, id, &|path| safe_fs::dispose_owned(path, permanent))
}

pub(super) fn release_with(journal: &mut Journal, id: u64, dispose: Dispose) -> io::Result<()> {
    let mut op = get_op(journal, id)?;
    if op.stage != Stage::Done || op.same_volume || op.registered {
        return Err(io::Error::other(t("esta operación no tiene respaldo que liberar", "this operation has no backup to free")));
    }
    check_link(&op)?;
    let bak = with_suffix(&op.source, BACKUP_SUFFIX);
    if !is_real_dir(&bak) {
        return Err(io::Error::other(tr!("no se encontró {}", "{} was not found", bak.display())));
    }
    check_spare(&bak, op.backup_mark)?;
    // Antes de quitar la otra copia, que esta esté en el disco y no solo en la memoria.
    durable::flush_tree(&op.dest)?;
    remove(&mut op, journal, &[bak], dispose)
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
        check_spare(&path, if path == bak { op.backup_mark } else { op.spare_mark })?;
    }
    // Antes de quitar la otra copia, que esta esté en el disco y no solo en la memoria.
    durable::flush_tree(&op.source)?;
    if !op.same_volume && is_real_dir(&op.dest) {
        // Se renombra para que en la Papelera quede claro qué es.
        durable::rename(&op.dest, &with_suffix(&op.dest, OLD_SUFFIX), SHORT)?;
    }
    let paths = leftovers(&op);
    remove(&mut op, journal, &paths, &|path| safe_fs::dispose_owned(path, permanent))
}

/// Lo que un programa guardó en una copia después de apartarla no está en ningún otro sitio: así no se quita.
fn check_spare(copy: &Path, mark: Option<u64>) -> io::Result<()> {
    busy::must_be_free(copy)?;
    match mark {
        Some(mark) if copier::mark(copy)? != mark => Err(io::Error::other(tr!(
            "Algo cambió en {} después de mover: puede que un programa siga guardando ahí",
            "Something changed in {} after moving: a program may still be saving there",
            copy.display()
        ))),
        _ => Ok(()),
    }
}

/// Quita `paths`, ya comprobadas, y lo apunta.
fn remove(op: &mut Operation, journal: &mut Journal, paths: &[PathBuf], dispose: Dispose) -> io::Result<()> {
    let left = || -> Vec<_> { paths.iter().map(|p| copier::tally(p).ok()).collect() };
    let before = left();
    // A medias ya no coincidiría con su marca, y no dejaría intentarlo otra vez. Se apunta antes: también vale tras un apagón.
    let marks = (op.backup_mark.take(), op.spare_mark.take());
    let removed = journal.put(op).and_then(|()| paths.iter().try_for_each(|p| dispose(p).map_err(io::Error::other)));
    let Err(e) = removed else {
        op.space_released = true;
        return journal.put(op);
    };
    let now = left();
    if now == before {
        (op.backup_mark, op.spare_mark) = marks;
        let _ = journal.put(op);
        return Err(e);
    }
    let (files, bytes) = now.iter().flatten().fold((0, 0), |(files, bytes), t| (files + t.files, bytes + t.bytes));
    let names: Vec<_> = paths.iter().filter(|p| present(p)).map(|p| p.display().to_string()).collect();
    Err(halfway(tr!(
        "solo se borró una parte: queda {} con {} ({}). Tus datos no se tocaron, y puedes volver a intentarlo. Falló por esto: {e}",
        "only a part was deleted: {} is left with {} ({}). Your data was not touched, and you can try again. It failed because of this: {e}",
        names.join(", "),
        count(files, t("archivo", "file"), t("archivos", "files")),
        human_bytes(bytes)
    )))
}
