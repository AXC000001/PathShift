//! Lo que solo pasa en Linux: deja apartar una carpeta en uso, y dos rutas parecidas pueden ser dos discos.

use super::*;
use crate::core::busy::all_open;
use crate::core::sys::places::trash;

#[test]
fn a_drive_that_only_looked_the_same_is_copied() {
    let mut f = fixture();
    let other = TempDir::on_another_drive();
    f.dst = other.path().join("Datos").join("App");
    let o = op(&f, true);
    let done = perform(o, &mut f.journal, &AtomicU64::new(0), &Cancel::default(), &no_fault).unwrap();
    assert!(!done.same_volume && done.backup_mark.is_some());
    assert_linked(&f);
    assert_eq!(snapshot(&with_suffix(&f.src, BACKUP_SUFFIX)), f.original);
    undo(&mut f.journal, 1, &AtomicU64::new(0), &no_fault).unwrap();
    assert_eq!(snapshot(&f.src), f.original);
}

#[test]
fn what_is_open_stops_undoing_and_freeing() {
    let mut f = fixture();
    let id = moved(&mut f, false);
    let bak = with_suffix(&f.src, BACKUP_SUFFIX);
    let held = fs::File::open(bak.join("config.json")).unwrap();
    assert!(release_space(&mut f.journal, id, true).unwrap_err().to_string().contains("está en uso por"));
    drop(held);
    // Abierto por el enlace, como lo haría cualquier programa.
    let held = fs::File::open(f.src.join("config.json")).unwrap();
    assert!(undo(&mut f.journal, id, &AtomicU64::new(0), &no_fault).unwrap_err().to_string().contains("está en uso por"));
    check_link(f.journal.get(id).unwrap()).unwrap();
    drop(held);
    undo(&mut f.journal, id, &AtomicU64::new(0), &no_fault).unwrap();
    assert_eq!(snapshot(&f.src), f.original);
}

/// Discos de verdad, conectados por `ci.yml`: cada carpeta de `PATHSHIFT_DISKS` es uno.
#[test]
#[ignore = "necesita otros discos (ci.yml)"]
fn real_drives_there_and_back() {
    let bin = trash().unwrap();
    assert!(bin.starts_with(std::env::temp_dir()), "nunca la Papelera de verdad: {}", bin.display());
    let disks: Vec<PathBuf> = std::env::split_paths(&std::env::var_os("PATHSHIFT_DISKS").unwrap()).collect();
    assert!(disks.len() > 1);
    for disk in disks {
        println!("{}", disk.display());
        let mut f = fixture();
        f.dst = disk.join("Datos").join("App");
        // FAT no guarda enlaces: con uno dentro se bloquea antes de copiar.
        let run = |f: &mut Fixture| {
            let (src, dst) = (f.src.clone(), f.dst.clone());
            execute(&src, &dst, USUAL, Default::default(), &mut f.journal, &AtomicU64::new(0), &Cancel::default(), &no_fault)
        };
        if disk.ends_with("vfat") {
            assert!(matches!(run(&mut f), Err(MoveError::Blocked(_))));
            assert!(!disk.join("Datos").exists());
            fs::rename(f.src.join("enlace-interno"), f.tmp.path().join("enlace")).unwrap();
            // FAT quita el punto final: la copia no vale y todo vuelve.
            fs::create_dir(f.src.join("R.E.M.")).unwrap();
            let e = run(&mut f).unwrap_err();
            assert!(matches!(&e, MoveError::Failed { rollback: Ok(kept), error, .. } if kept.is_empty() && error.contains("los mismos nombres")), "{e}");
            assert!(!disk.join("Datos").exists() && f.src.join("R.E.M.").exists());
            fs::rename(f.src.join("R.E.M."), f.tmp.path().join("R.E.M.")).unwrap();
            f.original = snapshot(&f.src);
        }
        let done = run(&mut f).unwrap();
        assert!(!done.same_volume && done.dest_volume.is_some(), "se sabe qué disco es");
        assert_linked(&f);
        assert_eq!(all_open(&f.dst).unwrap(), Vec::<PathBuf>::new());

        release_space(&mut f.journal, done.id, false).unwrap();
        assert!(!present(&with_suffix(&f.src, BACKUP_SUFFIX)));
        undo(&mut f.journal, done.id, &AtomicU64::new(0), &no_fault).unwrap();
        assert_eq!(snapshot(&f.src), f.original);
        // Lo de ese disco va a la Papelera de ese disco.
        discard_leftovers(&mut f.journal, done.id, false).unwrap();
        assert!(!present(&f.dst) && !present(&with_suffix(&f.dst, OLD_SUFFIX)));
        let own = disk.join(format!(".Trash-{}", rustix::process::geteuid().as_raw()));
        assert_eq!(snapshot(&own.join("files").join("App.pathshift-old")), f.original);
        assert!(own.join("info").join("App.pathshift-old.trashinfo").exists());
    }
    assert!(fs::read_dir(bin.join("files")).unwrap().count() > 1, "los respaldos, a la del usuario");
}

/// Con otro disco conectado dentro, ni se copia ni se borra: se llevaría lo de ese disco.
#[test]
#[ignore = "necesita otros discos (ci.yml)"]
fn a_drive_connected_inside_is_never_touched() {
    let inside = PathBuf::from(std::env::var_os("PATHSHIFT_INSIDE").unwrap());
    let folder = inside.parent().unwrap();
    fs::write(inside.join("ajeno.txt"), b"de otro disco").unwrap();
    let tmp = TempDir::new();
    let plan = preflight::build_plan(folder, &tmp.path().join("x"), USUAL, Default::default(), &AtomicU64::new(0));
    assert!(plan.checks.iter().any(|c| c.level == Level::Block && c.msg.contains("Hay otro disco conectado en")), "{:?}", plan.checks);
    assert!(copier::copy_tree(folder, &tmp.path().join("x"), &AtomicU64::new(0), &Cancel::default()).is_err());
    assert!(folder.to_string_lossy().ends_with(STAGING_SUFFIX) && safe_fs::remove_staging(folder).is_err());
    assert_eq!(fs::read(inside.join("ajeno.txt")).unwrap(), b"de otro disco");
}
