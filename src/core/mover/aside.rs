//! La carpeta que un programa crea donde va otra cosa: se aparta con otro nombre (`*.pathshift-new`) y nunca se borra.

use std::io;
use std::path::{Path, PathBuf};

use super::present;
use crate::core::busy;
use crate::core::durable::{self, SHORT};
use crate::core::i18n::t;
use crate::core::preflight::with_suffix;
use crate::core::safe_fs::REPLACED_SUFFIX;
use crate::tr;

/// Las que se apartaron de `source` y siguen en el disco.
pub fn set_aside(source: &Path) -> Vec<PathBuf> {
    names(source).filter(|p| present(p)).collect()
}

/// Un nombre libre para apartar lo que haya en `source`.
pub(crate) fn free_name(source: &Path) -> io::Result<PathBuf> {
    names(source).find(|p| !present(p)).ok_or_else(|| io::Error::other(t("hay demasiadas carpetas apartadas", "there are too many set-aside folders")))
}

fn names(source: &Path) -> impl Iterator<Item = PathBuf> {
    let first = with_suffix(source, REPLACED_SUFFIX);
    (1..100).map(move |i| if i == 1 { first.clone() } else { with_suffix(&first, &format!("-{i}")) })
}

/// Para decir dónde quedó.
pub(super) fn kept_at(aside: &Path) -> String {
    tr!(
        "Mientras tanto un programa creó una carpeta nueva con ese nombre: quedó en {}.", "Meanwhile a program created a new folder with that name: it is at {}.",
        aside.display()
    )
}

/// Aparta lo que un programa creó en `source`, para que vuelvan los datos que están en `data`. Devuelve dónde quedó.
pub(super) fn clear_the_way(source: &Path, data: &Path) -> io::Result<PathBuf> {
    let aside = free_name(source)?;
    durable::rename(source, &aside, SHORT).map_err(|e| {
        let why = busy::find(source).map_or_else(|| e.to_string(), |b| b.explain());
        io::Error::other(tr!(
            "un programa creó otra carpeta en {}, y tus datos están en {}. No se pudo apartar la nueva: {}",
            "a program created another folder at {}, and your data is at {}. The new one could not be set aside: {}",
            source.display(),
            data.display(),
            why.trim_end_matches('.')
        ))
    })?;
    Ok(aside)
}
