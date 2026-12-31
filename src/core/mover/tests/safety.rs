//! Situaciones raras en las que se podían perder datos o contar algo que no era: cada prueba provoca una.

use super::*;
use crate::core::mover::release::release_with;
use crate::core::safe_fs::REPLACED_SUFFIX;
use crate::core::health::{self, Health};

/// Un programa vuelve a crear su carpeta, casi vacía.
fn recreate(src: &Path) -> io::Result<()> {
    fs::create_dir(src)?;
    fs::write(src.join("config.json"), b"de cero")
}

fn backup(f: &Fixture) -> PathBuf {
    with_suffix(&f.src, BACKUP_SUFFIX)
}

fn is_the_new_one(folder: &Path) {
    assert_eq!(fs::read(folder.join("config.json")).unwrap(), b"de cero", "{}", folder.display());
    assert_eq!(snapshot(folder).len(), 1);
}

/// Con el original ya apartado, un programa crea otra carpeta en su sitio: se aparta, y los datos vuelven.
#[test]
fn a_folder_created_in_the_way_is_set_aside_and_the_data_comes_back() {
    for same_volume in [false, true] {
        let mut f = fixture();
        let (o, src) = (op(&f, same_volume), f.src.clone());
        let late = |s: Stage| if s == Stage::Linking { recreate(&src) } else { Ok(()) };
        let err = perform(o, &mut f.journal, &AtomicU64::new(0), &Cancel::default(), &late).unwrap_err();
        let aside = with_suffix(&f.src, REPLACED_SUFFIX);
        assert!(matches!(&err, MoveError::Failed { rollback: Ok(Some(new)), .. } if *new == aside), "{err}");
        assert!(err.to_string().contains(&aside.display().to_string()), "se dice dónde quedó: {err}");
        assert_original_intact(&f, "carpeta en medio");
        is_the_new_one(&aside);
        assert_eq!(f.journal.get(1).unwrap().stage, Stage::RolledBack);
    }
}

/// Lo mismo con un apagón en medio, también antes de apuntar el paso siguiente.
#[test]
fn after_a_power_cut_the_new_folder_is_not_taken_for_the_original() {
    for (same_volume, stage) in [(false, Stage::SettingAside), (false, Stage::Linking), (true, Stage::Moving), (true, Stage::Linking)] {
        let mut f = fixture();
        let mut o = op(&f, same_volume);
        o.home = files::id(&f.src).ok();
        run_steps(&mut o, &mut f.journal, &AtomicU64::new(0), &Cancel::default(), &fail_at(Stage::Linking)).unwrap_err();
        o.stage = stage;
        f.journal.put(&o).unwrap();
        recreate(&f.src).unwrap();
        let aside = rollback_incomplete(&mut f.journal, 1).unwrap().expect("se aparta");
        assert_original_intact(&f, &format!("{stage:?}"));
        is_the_new_one(&aside);
    }
}

/// Si la nueva no se puede apartar, no se toca nada y se dice dónde está todo.
#[cfg(windows)]
#[test]
fn a_new_folder_in_use_stops_the_way_back_until_it_is_closed() {
    let mut f = fixture();
    let (o, src) = (op(&f, false), f.src.clone());
    let held = std::cell::RefCell::new(None);
    let late = |s: Stage| {
        if s == Stage::Linking {
            recreate(&src)?;
            *held.borrow_mut() = Some(fs::File::open(src.join("config.json"))?);
        }
        Ok(())
    };
    let err = perform(o, &mut f.journal, &AtomicU64::new(0), &Cancel::default(), &late).unwrap_err();
    assert!(matches!(&err, MoveError::Failed { rollback: Err(why), .. } if why.contains("un programa creó otra carpeta en")), "{err}");
    assert_eq!(snapshot(&backup(&f)), f.original);
    assert_eq!(snapshot(&f.dst), f.original);
    is_the_new_one(&f.src);
    held.take();
    is_the_new_one(&rollback_incomplete(&mut f.journal, 1).unwrap().unwrap());
    assert_original_intact(&f, "ya cerrada");
}

/// La copia ya se comprobó y un programa guarda algo antes de que se aparte el original.
#[test]
fn what_is_saved_after_checking_the_copy_is_not_left_in_the_backup() {
    for stage in [Stage::RenamingCopy, Stage::SettingAside] {
        let mut f = fixture();
        let (o, file) = (op(&f, false), f.src.join("config.json"));
        let save = |s: Stage| if s == stage { fs::write(&file, b"lo ultimo que guardo") } else { Ok(()) };
        let err = perform(o, &mut f.journal, &AtomicU64::new(0), &Cancel::default(), &save).unwrap_err();
        assert!(matches!(&err, MoveError::Failed { rollback: Ok(None), error, .. } if error.contains("config.json")), "{stage:?}: {err}");
        assert!(is_real_dir(&f.src) && !present(&backup(&f)) && !present(&f.dst), "{stage:?}");
        assert_eq!(fs::read(&file).unwrap(), b"lo ultimo que guardo", "{stage:?}");
    }
}

/// Lo que se guarda en el respaldo, o en la copia que sobra tras deshacer, no está en ningún otro sitio.
#[test]
fn a_spare_copy_that_changed_is_never_removed() {
    let mut f = fixture();
    let id = moved(&mut f, false);
    let bak = backup(&f);
    fs::write(bak.join("tarde.txt"), b"solo esta aqui").unwrap();
    let e = release_space(&mut f.journal, id, true).unwrap_err();
    assert!(e.to_string().starts_with("Algo cambió en"), "{e}");
    undo(&mut f.journal, id, &AtomicU64::new(0), &no_fault).unwrap();
    assert!(discard_leftovers(&mut f.journal, id, true).is_err());
    assert_eq!(fs::read(bak.join("tarde.txt")).unwrap(), b"solo esta aqui");
    assert!(is_real_dir(&f.dst), "ni la otra copia");
    fs::rename(bak.join("tarde.txt"), f.tmp.path().join("rescatado")).unwrap();

    // Un programa que buscó sus archivos sin pasar por el enlace sigue guardando allí.
    fs::write(f.dst.join("tarde.txt"), b"solo esta aqui").unwrap();
    assert!(discard_leftovers(&mut f.journal, id, true).is_err());
    assert_eq!(fs::read(f.dst.join("tarde.txt")).unwrap(), b"solo esta aqui");
    assert!(is_real_dir(&bak));
    fs::rename(f.dst.join("tarde.txt"), f.tmp.path().join("rescatado 2")).unwrap();
    discard_leftovers(&mut f.journal, id, true).unwrap();
    assert!(!present(&bak) && !present(&f.dst));
}

/// Apagón al deshacer con el enlace ya quitado y, al encender, el programa crea su carpeta.
#[test]
fn a_new_folder_is_not_taken_for_the_data_that_was_coming_back() {
    for same_volume in [false, true] {
        for copied_back in [false, true] {
            let ctx = format!("mismo disco={same_volume}, copia de vuelta={copied_back}");
            let mut f = fixture();
            let id = moved(&mut f, same_volume);
            let latest = app_writes_after_move(&f);
            let mut o = f.journal.get(id).unwrap().clone();
            (o.stage, o.home) = (Stage::Undoing, None);
            let restore = with_suffix(&f.src, STAGING_SUFFIX);
            if !same_volume {
                copier::copy_tree(&f.dst, &restore, &AtomicU64::new(0), &Cancel::default()).unwrap();
                if copied_back {
                    o.home = files::id(&restore).ok();
                } else {
                    // Se apagó copiando: le falta algo, y quien quitó el enlace fue el programa.
                    fs::rename(restore.join("nuevo.txt"), f.tmp.path().join("falta")).unwrap();
                }
            }
            f.journal.put(&o).unwrap();
            safe_fs::remove_link(&f.src).unwrap();
            recreate(&f.src).unwrap();

            let aside = rollback_incomplete(&mut f.journal, id).unwrap().expect("se aparta");
            is_the_new_one(&aside);
            assert_eq!(snapshot(&f.src), latest, "{ctx}: por el enlace o de vuelta, los datos de verdad");
            assert!(!present(&restore), "{ctx}");
            let o = f.journal.get(id).unwrap().clone();
            let back = same_volume || copied_back;
            assert_eq!(o.stage, if back { Stage::Undone } else { Stage::Done }, "{ctx}");
            assert_eq!(leftovers(&o).contains(&f.dst), back && !same_volume, "{ctx}: solo sobra si ya volvió");
            if !back {
                assert!(health::check(&o, &[]) == Health::Ok, "{ctx}");
            }
        }
    }
}

/// Sin saber dónde están los datos no se da nada por terminado ni se toca nada.
#[test]
fn without_the_data_in_sight_nothing_is_finished() {
    let mut f = fixture();
    let id = moved(&mut f, false);
    let mut o = f.journal.get(id).unwrap().clone();
    (o.stage, o.home) = (Stage::Undoing, None);
    f.journal.put(&o).unwrap();
    safe_fs::remove_link(&f.src).unwrap();
    recreate(&f.src).unwrap();
    let away = f.tmp.path().join("disco desconectado");
    fs::rename(&f.dst, &away).unwrap();
    assert!(rollback_incomplete(&mut f.journal, id).is_err());
    assert_eq!(f.journal.get(id).unwrap().stage, Stage::Undoing);
    is_the_new_one(&f.src);
    // Al volver el disco, se termina.
    fs::rename(&away, &f.dst).unwrap();
    is_the_new_one(&rollback_incomplete(&mut f.journal, id).unwrap().unwrap());
    assert_eq!(snapshot(&f.src), f.original);
}

/// Se apagó con todo ya de vuelta, y el programa siguió trabajando antes de abrir PathShift.
#[test]
fn an_undo_that_had_finished_is_recognised_even_if_the_program_went_on() {
    let mut f = fixture();
    let id = moved(&mut f, false);
    undo(&mut f.journal, id, &AtomicU64::new(0), &no_fault).unwrap();
    let mut o = f.journal.get(id).unwrap().clone();
    o.stage = Stage::Undoing;
    f.journal.put(&o).unwrap();
    fs::write(f.src.join("config.json"), b"lo de hoy").unwrap();
    assert_eq!(rollback_incomplete(&mut f.journal, id).unwrap(), None);
    assert_eq!(f.journal.get(id).unwrap().stage, Stage::Undone);
    assert_eq!(fs::read(f.src.join("config.json")).unwrap(), b"lo de hoy");
}

/// Un borrado que falla a la mitad: se cuenta lo que pasó y se puede repetir.
#[test]
fn a_removal_that_stops_halfway_says_so_and_can_be_repeated() {
    let mut f = fixture();
    let id = moved(&mut f, false);
    let (bak, out) = (backup(&f), f.tmp.path().join("quitado"));
    let refuse = || Err(io::Error::from(io::ErrorKind::PermissionDenied).into());
    // Falla sin haber quitado nada.
    let e = release_with(&mut f.journal, id, &|_| refuse()).unwrap_err();
    assert!(!was_halfway(&e) && snapshot(&bak) == f.original, "{e}");
    assert!(f.journal.get(id).unwrap().backup_mark.is_some(), "se sigue sabiendo cómo quedó");
    // Falla con una parte ya quitada.
    let e = release_with(&mut f.journal, id, &|p| {
        fs::rename(p.join("cache"), &out)?;
        refuse()
    })
    .unwrap_err();
    assert!(was_halfway(&e) && e.to_string().contains("solo se borró una parte") && e.to_string().contains("2 archivos"), "{e}");
    let o = f.journal.get(id).unwrap().clone();
    assert!(o.stage == Stage::Done && !o.space_released);
    assert_eq!(snapshot(&f.src), f.original);
    release_space(&mut f.journal, id, true).unwrap();
    assert!(!present(&bak));
}

/// Lo mismo de verdad: un programa tiene abierto un archivo del respaldo y Windows no deja borrarlo.
#[cfg(windows)]
#[test]
fn a_file_in_use_leaves_the_backup_half_deleted_and_it_is_told() {
    use std::os::windows::fs::OpenOptionsExt;
    let mut f = fixture();
    let id = moved(&mut f, false);
    let bak = backup(&f);
    let held = fs::OpenOptions::new().read(true).share_mode(1).open(bak.join("solo-lectura.txt")).unwrap();
    let e = release_space(&mut f.journal, id, true).unwrap_err();
    assert!(snapshot(&bak).len() < f.original.len());
    assert!(was_halfway(&e), "{e}");
    drop(held);
    release_space(&mut f.journal, id, true).unwrap();
    assert!(!present(&bak) && snapshot(&f.src) == f.original);
}
