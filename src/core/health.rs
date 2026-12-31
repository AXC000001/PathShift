//! Vigilar y reparar los enlaces de las operaciones completadas.
//!
//! La reparación solo toca el ENLACE (quitar uno roto y crear otro); nunca los datos.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use super::journal::{Journal, Operation, Stage};
use super::mover::{create_link, get_op, is_real_dir, present, verify_link};
use super::busy;
use super::durable::{self, SHORT};
use super::batch;
use super::preflight::{is_inside, same_path, strip_verbatim, with_suffix};
use super::safe_fs::{BACKUP_SUFFIX, OLD_SUFFIX, REPLACED_SUFFIX, STAGING_SUFFIX};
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
    let here = volume::is_here(&op.dest, op.dest_volume.as_ref());
    // Sin saber qué disco era, encontrar la maestra con otro nombre también dice que está.
    let renamed = if here || op.dest_volume.is_none() { renamed_master(op) } else { None };
    Health::TargetMissing {
        drive_present: here || renamed.is_some(),
        found: renamed.into_iter().chain(relocated(op, volumes)).collect(),
    }
}

/// ¿Ya no queda nada que cuidar? Ni el enlace ni los datos están, tampoco un respaldo, y los
/// discos son los de siempre. Ante la duda (disco desconectado, sin permiso…) es que no.
pub fn is_gone(op: &Operation, volumes: &[(PathBuf, Option<VolumeId>)]) -> bool {
    let absent = |p: &Path| fs::symlink_metadata(p).is_err_and(|e| e.kind() == io::ErrorKind::NotFound);
    // Puede haber otro disco con la misma letra.
    let same_disk = op.dest_volume.as_ref().is_none_or(|v| volume::volume_of(&op.dest).is_some_and(|now| now.serial == v.serial));
    let copies = [with_suffix(&op.source, BACKUP_SUFFIX), with_suffix(&op.source, STAGING_SUFFIX), with_suffix(&op.dest, OLD_SUFFIX)];
    op.stage == Stage::Done
        && volume::is_here(&op.source, None)
        && volume::is_here(&op.dest, op.dest_volume.as_ref())
        && same_disk
        && absent(&op.source)
        && absent(&op.dest)
        && copies.iter().all(|p| absent(p))
        && set_aside(&op.source).is_empty()
        && renamed_master(op).is_none()
        && relocated(op, volumes).is_empty()
}

/// Quita del registro los enlaces que ya no existen; no toca el disco. Lo comprueba otra vez:
/// los que hayan vuelto se quedan. Devuelve cuántos quitó.
pub fn forget_gone(journal: &mut Journal, ids: &[u64]) -> io::Result<usize> {
    let volumes = volume::mounted();
    let gone: Vec<u64> = journal.ops().iter().filter(|o| ids.contains(&o.id) && is_gone(o, &volumes)).map(|o| o.id).collect();
    journal.remove_all(&gone)?;
    Ok(gone.len())
}

/// Si alguien renombró a mano la carpeta maestra, los datos están en una de sus vecinas.
fn renamed_master(op: &Operation) -> Option<PathBuf> {
    let (master, name) = (op.master()?, op.dest.file_name()?);
    if present(master) {
        return None;
    }
    let mut found = fs::read_dir(master.parent()?).ok()?.flatten().map(|e| e.path()).filter(|p| is_real_dir(p)).map(|p| p.join(name)).filter(|p| is_real_dir(p));
    // Con dos candidatas no se sabe cuál es.
    let first = found.next()?;
    found.next().is_none().then_some(first)
}

/// Cambia el nombre de una carpeta maestra y rehace los enlaces de lo que guarda. Si algo
/// falla, todo queda como estaba. Devuelve cuántos enlaces rehízo.
///
/// Si se corta la luz a medias, los enlaces salen rotos en «Mis enlaces» y se sabe reparar
/// (`renamed_master`): los datos no se tocan en ningún momento.
pub fn rename_master(journal: &mut Journal, old: &Path, name: &str) -> io::Result<usize> {
    let new = match old.parent() {
        Some(dir) if !name.is_empty() && batch::clean_name(name) == name && name.trim() == name && !name.ends_with('.') => dir.join(name),
        _ => return Err(io::Error::other(t("ese nombre no sirve para una carpeta", "that name cannot be used for a folder"))),
    };
    if new == old {
        return Ok(0);
    }
    if !is_real_dir(old) {
        return Err(io::Error::other(tr!("no se encuentra {}", "{} cannot be found", old.display())));
    }
    // Cambiar solo mayúsculas sí se puede.
    if !same_path(&new, old) && present(&new) {
        return Err(io::Error::other(tr!("ya existe {}", "{} already exists", new.display())));
    }
    let inside = |p: &Path| same_path(p, old) || is_inside(p, old);
    let ops = journal.ops();
    if ops.iter().any(|o| !o.stage.is_finished() && inside(&o.dest)) {
        return Err(io::Error::other(t("hay una operación a medias en esa carpeta", "there is an unfinished operation in that folder")));
    }
    if let Some(o) = ops.iter().find(|o| o.stage == Stage::Done && inside(&o.source)) {
        return Err(io::Error::other(tr!("dentro hay un enlace ({}); no se toca", "there is a link inside ({}); it is left untouched", o.source.display())));
    }
    let moved = |p: &Path| p.components().skip(old.components().count()).fold(new.clone(), |to, part| to.join(part));
    let mut changed = Vec::new();
    // Solo los enlaces que apuntan ahí; uno roto sigue roto, pero ya con la ruta nueva.
    let mut links: Vec<(Operation, PathBuf)> = Vec::new();
    for op in ops.iter().filter(|o| inside(&o.dest) || o.created_dirs.iter().any(|d| inside(d))) {
        let mut after = op.clone();
        after.created_dirs = op.created_dirs.iter().map(|d| if inside(d) { moved(d) } else { d.clone() }).collect();
        if inside(&op.dest) {
            after.dest = moved(&op.dest);
            let points = fs::read_link(&op.source).is_ok_and(|to| same_path(&strip_verbatim(&to), &op.dest));
            if op.stage == Stage::Done && points {
                links.push((op.clone(), after.dest.clone()));
            }
        }
        changed.push(after);
    }

    durable::rename(old, &new, SHORT).map_err(|e| match busy::find(old) {
        Some(b) => io::Error::other(b.explain().trim_end_matches('.').to_owned()),
        None => e,
    })?;
    let point = |op: &Operation, to: &Path| -> io::Result<()> {
        if present(&op.source) {
            safe_fs::remove_link(&op.source).map_err(io::Error::other)?;
        }
        create_link(op.kind, &op.source, to)?;
        verify_link(&op.source, to)
    };
    let mut done = 0;
    let result = links.iter().try_for_each(|(op, to)| {
        done += 1;
        point(op, to)
    });
    let Err(e) = result.and_then(|()| journal.put_all(&changed)) else { return Ok(links.len()) };
    // Todo atrás: primero la carpeta y luego los enlaces que se llegaron a tocar.
    if let Err(back) = durable::rename(&new, old, SHORT) {
        return Err(io::Error::other(tr!(
            "{e}. Tampoco se pudo devolver el nombre ({back}): tus datos están en {}. Usa «Reparar» en Mis enlaces",
            "{e}. The name could not be put back either ({back}): your data is at {}. Use «Repair» in My links",
            new.display()
        )));
    }
    for (op, _) in &links[..done] {
        // Si uno no se deja, sale en «Mis enlaces» para repararlo; los demás se rehacen igual.
        let _ = point(op, &op.dest);
    }
    Err(e)
}

/// Busca la misma ruta (sin la letra) en las demás unidades. Si conocemos el
/// nº de serie del disco original, solo se aceptan unidades con ese mismo nº.
fn relocated(op: &Operation, volumes: &[(PathBuf, Option<VolumeId>)]) -> Vec<PathBuf> {
    let rel = volume::strip_root(&op.dest, op.dest_volume.as_ref());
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
    // En Linux se podría apartar igual, y lo que guardara el programa no llegaría a tus datos.
    busy::must_be_free(&op.source)?;
    durable::rename(&op.source, &aside, SHORT).map_err(|e| match busy::find(&op.source) {
        Some(b) => io::Error::other(b.explain().trim_end_matches('.').to_owned()),
        None => e,
    })?;
    let linked = create_link(op.kind, &op.source, &op.dest).and_then(|()| verify_link(&op.source, &op.dest));
    if let Err(e) = linked {
        if safe_fs::is_link(&op.source).unwrap_or(false) {
            let _ = safe_fs::remove_link(&op.source);
        }
        return Err(match durable::rename(&aside, &op.source, SHORT) {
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
    use crate::core::sys::links::USUAL;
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
        crate::core::safe_fs::test_util::link(&dest, &source).unwrap();
        let op = Operation {
            id: 7,
            source,
            dest,
            kind: USUAL,
            same_volume: false,
            stage: Stage::Done,
            created_dirs: vec![],
            error: None,
            bytes: 12,
            space_released: false,
            dest_volume: Some(VolumeId {
                serial: 0xABCD,
                label: "HDD".into(),
                root: None,
            }),
            registered: false,
            in_master: false,
            backup_mark: None,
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
        let new_dest = new_root.join(volume::strip_root(&s.op.dest, None));
        fs::create_dir_all(new_dest.parent().unwrap()).unwrap();
        fs::rename(&s.op.dest, &new_dest).unwrap();
        new_dest
    }

    fn hdd(serial: u32) -> Option<VolumeId> {
        Some(VolumeId {
            serial,
            label: "HDD".into(),
            root: None,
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

    /// Dos carpetas movidas dentro de «Google», con sus enlaces.
    fn mastered(tmp: &TempDir) -> Journal {
        let mut journal = Journal::open(tmp.path().join("journal.json")).unwrap();
        for (id, name) in [(1, "Google PF"), (2, "Google x86")] {
            let (source, dest) = (tmp.path().join(format!("enlace {id}")), tmp.path().join("Google").join(name));
            fs::create_dir_all(&dest).unwrap();
            fs::write(dest.join("dato.txt"), name).unwrap();
            crate::core::safe_fs::test_util::link(&dest, &source).unwrap();
            let op = Operation { id, source, dest, in_master: true, created_dirs: vec![tmp.path().join("Google")], dest_volume: None, ..moved().op };
            journal.put(&op).unwrap();
        }
        journal
    }

    fn all_ok(journal: &Journal) -> bool {
        journal.ops().iter().all(|o| check(o, &[]) == Health::Ok && o.source.join("dato.txt").exists())
    }

    #[test]
    fn a_master_folder_is_renamed_with_its_links() {
        let tmp = TempDir::new();
        let mut j = mastered(&tmp);
        let at = |n: &str| tmp.path().join(n);
        assert_eq!(rename_master(&mut j, &at("Google"), "Chrome").unwrap(), 2);
        assert!(all_ok(&j) && !at("Google").exists());
        assert!(j.ops().iter().all(|o| o.master() == Some(&at("Chrome")) && o.created_dirs == [at("Chrome")]));
        rename_master(&mut j, &at("Chrome"), "chrome").unwrap();
        assert!(all_ok(&j) && j.ops()[0].master().unwrap().ends_with("chrome"));
    }

    #[test]
    #[cfg_attr(not(windows), ignore = "comprueba cosas de Windows")]
    fn a_failed_rename_leaves_everything_as_it_was() {
        let tmp = TempDir::new();
        let mut j = mastered(&tmp);
        let google = tmp.path().join("Google");
        fs::create_dir(tmp.path().join("Ocupado")).unwrap();
        for bad in ["", "a\\b", "Ocupado", "punto.", " espacio"] {
            assert!(rename_master(&mut j, &google, bad).is_err(), "{bad}");
        }
        // Algo abierto dentro.
        let held = fs::File::open(google.join(r"Google PF\dato.txt")).unwrap();
        assert!(rename_master(&mut j, &google, "Chrome").is_err());
        drop(held);
        // El segundo enlace no se puede rehacer (un hardlink de carpeta no existe).
        let mut second = j.get(2).unwrap().clone();
        let good = second.clone();
        second.kind = LinkKind::Hardlink;
        j.put(&second).unwrap();
        assert!(rename_master(&mut j, &google, "Chrome").is_err());
        assert!(google.exists() && !tmp.path().join("Chrome").exists());
        assert_eq!(check(j.get(1).unwrap(), &[]), Health::Ok);
        repair(&mut j, 2, &good.dest).unwrap_err();
        j.put(&good).unwrap();
        repair(&mut j, 2, &good.dest).unwrap();
        // El registro no se puede guardar: una carpeta ocupa su sitio.
        let file = tmp.path().join("journal.json");
        fs::rename(&file, tmp.path().join("aparte")).unwrap();
        fs::create_dir(&file).unwrap();
        assert!(rename_master(&mut j, &google, "Chrome").is_err());
        assert!(all_ok(&j) && google.exists());
    }

    #[test]
    fn a_master_folder_renamed_by_hand_can_be_repaired() {
        let tmp = TempDir::new();
        let mut j = mastered(&tmp);
        fs::rename(tmp.path().join("Google"), tmp.path().join("A mano")).unwrap();
        for id in [1, 2] {
            let h = check(j.get(id).unwrap(), &[]);
            let found = h.repair_targets()[0].clone();
            assert!(found.starts_with(tmp.path().join("A mano")));
            repair(&mut j, id, &found).unwrap();
        }
        assert!(all_ok(&j));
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

    /// Ante cualquier duda, el enlace se queda en la lista.
    #[test]
    fn only_what_left_nothing_is_gone() {
        use crate::core::safe_fs::test_util::remove_empty;
        let tmp = TempDir::new();
        let (source, dest) = (tmp.path().join("enlace"), tmp.path().join("datos"));
        let op = Operation {
            id: 1,
            source: source.clone(),
            dest: dest.clone(),
            kind: USUAL,
            same_volume: false,
            stage: Stage::Done,
            created_dirs: vec![],
            error: None,
            bytes: 0,
            space_released: false,
            dest_volume: volume::volume_of(&dest),
            registered: false,
            in_master: false,
            backup_mark: None,
        };
        assert!(is_gone(&op, &[]));
        for left in [&source, &dest, &with_suffix(&source, BACKUP_SUFFIX), &with_suffix(&source, STAGING_SUFFIX), &with_suffix(&dest, OLD_SUFFIX), &with_suffix(&source, REPLACED_SUFFIX)] {
            fs::create_dir(left).unwrap();
            assert!(!is_gone(&op, &[]), "{}", left.display());
            remove_empty(left);
        }
        // El disco no está, o hay otro con su letra.
        assert!(!is_gone(&Operation { dest: r"B:\datos".into(), dest_volume: None, ..op.clone() }, &[]));
        let other = op.dest_volume.clone().map(|v| VolumeId { serial: v.serial.wrapping_add(1), ..v });
        assert!(other.is_some() && !is_gone(&Operation { dest_volume: other, ..op.clone() }, &[]));
        // Y si vuelve justo antes de quitarlo, tampoco se quita.
        let mut journal = Journal::open(tmp.path().join("journal.json")).unwrap();
        journal.put(&op).unwrap();
        fs::create_dir(&dest).unwrap();
        assert_eq!(forget_gone(&mut journal, &[1]).unwrap(), 0);
        remove_empty(&dest);
        assert_eq!(forget_gone(&mut journal, &[1]).unwrap(), 1);
        assert!(journal.ops().is_empty());
    }
}
