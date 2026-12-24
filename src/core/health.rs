//! Vigilar y reparar los enlaces de las operaciones completadas.
//!
//! La reparación solo toca el ENLACE (quitar uno roto y crear otro); nunca los datos.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use super::journal::{Journal, Operation, Stage};
use super::mover::{create_link, get_op, is_real_dir, present, verify_link};
use super::busy;
use super::preflight::{same_path, strip_verbatim, with_suffix};
use super::safe_fs::REPLACED_SUFFIX;
use super::i18n::t;
use super::safe_fs;
use crate::tr;
use super::volume::{self, VolumeId};

#[derive(Debug, Clone, PartialEq)]
pub enum Health {
    /// El enlace funciona.
    Ok,
    /// El enlace apunta a un destino que ya no está.
    TargetMissing {
        /// ¿Sigue conectada la unidad (letra) original?
        drive_present: bool,
        /// Dónde están ahora los datos (p. ej. el disco cambió de letra).
        found: Vec<PathBuf>,
    },
    /// En el origen ya no hay nada (alguien borró el enlace).
    SourceMissing { found: Vec<PathBuf> },
    /// En el origen hay una carpeta normal: probablemente la app creó una nueva.
    SourceReplaced,
    /// El enlace apunta a otro sitio distinto del registrado.
    PointsElsewhere(PathBuf),
    Other(String),
}

impl Health {
    pub fn is_ok(&self) -> bool {
        *self == Health::Ok
    }

    /// Rutas a las que se puede reparar el enlace.
    pub fn repair_targets(&self) -> &[PathBuf] {
        match self {
            Health::TargetMissing { found, .. } | Health::SourceMissing { found } => found,
            _ => &[],
        }
    }
}

/// Diagnostica el enlace de una operación completada. `volumes` son las
/// unidades montadas (normalmente `volume::mounted()`).
pub fn check(op: &Operation, volumes: &[(PathBuf, Option<VolumeId>)]) -> Health {
    let meta = match fs::symlink_metadata(&op.source) {
        Ok(m) => m,
        Err(_) => {
            let found = if is_real_dir(&op.dest) {
                vec![op.dest.clone()]
            } else {
                relocated(op, volumes)
            };
            return Health::SourceMissing { found };
        }
    };
    if !meta.file_type().is_symlink() {
        return Health::SourceReplaced;
    }
    let target = match fs::read_link(&op.source) {
        Ok(t) => strip_verbatim(&t),
        Err(e) => return Health::Other(e.to_string()),
    };
    if !same_path(&target, &op.dest) {
        return Health::PointsElsewhere(target);
    }
    if is_real_dir(&op.dest) {
        return match fs::read_dir(&op.source) {
            Ok(_) => Health::Ok,
            Err(e) => Health::Other(e.to_string()),
        };
    }
    let drive_present = volume::drive_root(&op.dest).is_some_and(|r| r.exists());
    Health::TargetMissing {
        drive_present,
        found: relocated(op, volumes),
    }
}

/// Busca la misma ruta (sin la letra) en las demás unidades. Si conocemos el
/// nº de serie del disco original, solo se aceptan unidades con ese mismo nº.
fn relocated(op: &Operation, volumes: &[(PathBuf, Option<VolumeId>)]) -> Vec<PathBuf> {
    let rel = volume::strip_root(&op.dest);
    if rel.as_os_str().is_empty() {
        return Vec::new();
    }
    volumes
        .iter()
        .filter(|(_, id)| match (&op.dest_volume, id) {
            (Some(want), Some(have)) => want.serial == have.serial,
            (Some(_), None) => false,
            (None, _) => true,
        })
        .map(|(root, _)| root.join(&rel))
        .filter(|candidate| !same_path(candidate, &op.dest) && is_real_dir(candidate))
        .collect()
}

/// Rehace el enlace de una operación para que apunte a `new_dest`.
/// Solo quita un enlace (roto); se niega si en el origen hay una carpeta real.
pub fn repair(journal: &mut Journal, id: u64, new_dest: &Path) -> io::Result<()> {
    let mut op = get_op(journal, id)?;
    if op.stage != Stage::Done {
        return Err(io::Error::other(t(
            "solo se reparan operaciones completadas",
            "only completed operations can be repaired",
        )));
    }
    if !is_real_dir(new_dest) {
        return Err(io::Error::other(tr!(
            "{} no es una carpeta con tus datos",
            "{} is not a folder with your data",
            new_dest.display()
        )));
    }
    if present(&op.source) {
        if !safe_fs::is_link(&op.source)? {
            return Err(io::Error::other(tr!(
                "en {} hay una carpeta normal; no se toca",
                "there is a normal folder at {}; it is left untouched",
                op.source.display()
            )));
        }
        safe_fs::remove_link(&op.source).map_err(io::Error::other)?;
    }
    create_link(op.kind, &op.source, new_dest)?;
    if let Err(e) = verify_link(&op.source, new_dest) {
        let _ = safe_fs::remove_link(&op.source);
        return Err(e);
    }
    op.dest = new_dest.to_path_buf();
    op.dest_volume = volume::volume_of(new_dest).or(op.dest_volume);
    op.error = None;
    journal.put(&op)
}

/// Un programa cambió el enlace por una carpeta normal: la aparta (renombrar, sin
/// borrar nada) y vuelve a poner el enlace a los datos movidos. Devuelve dónde
/// quedó la carpeta apartada.
///
/// Si se corta la luz entre los dos pasos queda «enlace desaparecido», que ya se
/// sabe reparar; las dos carpetas siguen enteras.
pub fn relink_replaced(journal: &mut Journal, id: u64) -> io::Result<PathBuf> {
    let mut op = get_op(journal, id)?;
    if check(&op, &[]) != Health::SourceReplaced || op.stage != Stage::Done || !is_real_dir(&op.source) {
        return Err(io::Error::other(t("esto ya no hace falta: pulsa «Revisar»", "this is no longer needed: press «Check»")));
    }
    if !is_real_dir(&op.dest) {
        return Err(io::Error::other(tr!("no se encuentran tus datos en {}", "your data cannot be found at {}", op.dest.display())));
    }
    let aside = free_aside(&op.source)
        .ok_or_else(|| io::Error::other(t("hay demasiadas carpetas apartadas", "there are too many set-aside folders")))?;
    fs::rename(&op.source, &aside).map_err(|e| match busy::find(&op.source) {
        Some(b) => io::Error::other(b.explain().trim_end_matches('.').to_owned()),
        None => e,
    })?;
    let linked = create_link(op.kind, &op.source, &op.dest).and_then(|()| verify_link(&op.source, &op.dest));
    if let Err(e) = linked {
        if safe_fs::is_link(&op.source).unwrap_or(false) {
            let _ = safe_fs::remove_link(&op.source);
        }
        return Err(match fs::rename(&aside, &op.source) {
            Ok(()) => e,
            Err(_) => io::Error::other(tr!("{e} (la carpeta quedó en {})", "{e} (the folder is at {})", aside.display())),
        });
    }
    op.error = None;
    journal.put(&op)?;
    Ok(aside)
}

/// Carpetas apartadas por `relink_replaced` que siguen en disco.
pub fn set_aside(source: &Path) -> Vec<PathBuf> {
    aside_names(source).filter(|p| present(p)).collect()
}

fn free_aside(source: &Path) -> Option<PathBuf> {
    aside_names(source).find(|p| !present(p))
}

fn aside_names(source: &Path) -> impl Iterator<Item = PathBuf> {
    let first = with_suffix(source, REPLACED_SUFFIX);
    (1..100).map(move |i| if i == 1 { first.clone() } else { with_suffix(&first, &format!("-{i}")) })
}

#[cfg(test)]
mod tests {

    use super::*;
    use crate::core::safe_fs::test_util::{precious_dir, TempDir};
    use crate::core::LinkKind;

    struct Setup {
        tmp: TempDir,
        journal: Journal,
        op: Operation,
        file: PathBuf,
    }

    /// Simula una operación ya hecha: origen = junction -> destino con datos.
    fn moved() -> Setup {
        let tmp = TempDir::new();
        let (dest, file) = precious_dir(tmp.path());
        let source = tmp.path().join("App");
        junction::create(&dest, &source).unwrap();
        let op = Operation {
            id: 7,
            source,
            dest,
            kind: LinkKind::Junction,
            same_volume: false,
            stage: Stage::Done,
            created_dirs: vec![],
            error: None,
            bytes: 12,
            space_released: false,
            dest_volume: Some(VolumeId {
                serial: 0xABCD,
                label: "HDD".into(),
            }),
            registered: false,
        };
        let mut journal = Journal::open(tmp.path().join("journal.json")).unwrap();
        journal.put(&op).unwrap();
        Setup {
            tmp,
            journal,
            op,
            file,
        }
    }

    /// Simula que el disco cambió de letra: los datos aparecen bajo otra "raíz".
    fn change_drive_letter(s: &Setup, new_root: &Path) -> PathBuf {
        let new_dest = new_root.join(volume::strip_root(&s.op.dest));
        fs::create_dir_all(new_dest.parent().unwrap()).unwrap();
        fs::rename(&s.op.dest, &new_dest).unwrap();
        new_dest
    }

    fn hdd(serial: u32) -> Option<VolumeId> {
        Some(VolumeId {
            serial,
            label: "HDD".into(),
        })
    }

    #[test]
    fn healthy_link_is_ok() {
        let s = moved();
        assert_eq!(check(&s.op, &[]), Health::Ok);
    }

    #[test]
    fn drive_letter_change_is_found_and_repaired() {
        let mut s = moved();
        let x = s.tmp.path().join("X");
        let new_dest = change_drive_letter(&s, &x);

        let h = check(&s.op, &[(x.clone(), hdd(0xABCD))]);
        assert_eq!(h.repair_targets(), std::slice::from_ref(&new_dest));

        repair(&mut s.journal, 7, &new_dest).unwrap();

        let op = s.journal.get(7).unwrap().clone();
        assert!(same_path(&op.dest, &new_dest));
        assert_eq!(check(&op, &[]), Health::Ok);
        let via_link = op.source.join("importante.txt");
        assert_eq!(fs::read(via_link).unwrap(), b"no me borres");
    }

    #[test]
    fn other_disk_with_same_folder_is_ignored() {
        let s = moved();
        let y = s.tmp.path().join("Y");
        change_drive_letter(&s, &y);
        // Mismo nombre de carpeta, pero el nº de serie no coincide.
        let h = check(&s.op, &[(y, hdd(0x1111))]);
        assert!(matches!(h, Health::TargetMissing { ref found, .. } if found.is_empty()));
    }

    #[test]
    fn source_replaced_by_app_is_detected_and_not_touched() {
        let mut s = moved();
        safe_fs::remove_link(&s.op.source).unwrap();
        fs::create_dir(&s.op.source).unwrap();
        fs::write(s.op.source.join("nuevo.txt"), b"la app empezo de cero").unwrap();

        assert_eq!(check(&s.op, &[]), Health::SourceReplaced);
        let dest = s.op.dest.clone();
        assert!(repair(&mut s.journal, 7, &dest).is_err());
        assert!(s.op.source.join("nuevo.txt").exists(), "no se toca la carpeta");
        assert!(s.file.exists());
    }

    #[test]
    fn replaced_link_is_restored_without_deleting_anything() {
        let mut s = moved();
        for round in 1..=2 {
            // La aplicación quita el enlace y empieza de cero en una carpeta normal.
            safe_fs::remove_link(&s.op.source).unwrap();
            fs::create_dir(&s.op.source).unwrap();
            fs::write(s.op.source.join("nuevo.txt"), format!("ronda {round}")).unwrap();

            let aside = relink_replaced(&mut s.journal, 7).unwrap();

            assert_eq!(fs::read_to_string(aside.join("nuevo.txt")).unwrap(), format!("ronda {round}"));
            assert_eq!(check(&s.op, &[]), Health::Ok);
            assert_eq!(fs::read(s.op.source.join("importante.txt")).unwrap(), b"no me borres");
            assert_eq!(set_aside(&s.op.source).len(), round);
        }
        assert!(s.file.exists());
    }

    #[test]
    fn relink_refuses_healthy_links_missing_data_and_open_folders() {
        let mut s = moved();
        assert!(relink_replaced(&mut s.journal, 7).is_err(), "el enlace está bien");

        safe_fs::remove_link(&s.op.source).unwrap();
        fs::create_dir(&s.op.source).unwrap();
        let new = s.op.source.join("nuevo.txt");
        fs::write(&new, b"x").unwrap();
        let open = fs::File::open(&new).unwrap();
        assert!(relink_replaced(&mut s.journal, 7).is_err(), "hay algo abierto dentro");
        assert!(new.exists() && set_aside(&s.op.source).is_empty());
        drop(open);

        fs::rename(&s.op.dest, s.tmp.path().join("otro-sitio")).unwrap();
        assert!(relink_replaced(&mut s.journal, 7).is_err(), "no están los datos");
        assert!(new.exists());
    }

    #[test]
    fn deleted_link_can_be_recreated() {
        let mut s = moved();
        safe_fs::remove_link(&s.op.source).unwrap();
        let h = check(&s.op, &[]);
        assert_eq!(h.repair_targets(), std::slice::from_ref(&s.op.dest));
        let dest = s.op.dest.clone();
        repair(&mut s.journal, 7, &dest).unwrap();
        assert_eq!(check(s.journal.get(7).unwrap(), &[]), Health::Ok);
    }

    #[test]
    fn repair_refuses_target_without_data() {
        let mut s = moved();
        let nowhere = s.tmp.path().join("no-existe");
        assert!(repair(&mut s.journal, 7, &nowhere).is_err());
        assert_eq!(check(&s.op, &[]), Health::Ok, "el enlace bueno sigue igual");
    }
}
