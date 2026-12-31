//! Pruebas de mover, deshacer y revertir, con un fallo o un apagón en cada paso.

use super::*;
use crate::core::preflight::strip_verbatim;
use crate::core::safe_fs::test_util::{precious_dir, TempDir};
use crate::core::sys::links::USUAL;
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
        kind: USUAL,
        same_volume,
        stage: Stage::Planned,
        created_dirs: Vec::new(),
        error: None,
        bytes: 0,
        space_released: false,
        dest_volume: None,
        registered: false,
        in_master: false,
        backup_mark: None,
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
        USUAL,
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

    let id = register(&mut journal, &link, &data, USUAL).unwrap();
    assert!(register(&mut journal, &link, &data, USUAL).is_err(), "ya registrado");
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
    assert!(register(&mut f.journal, &f.src, &elsewhere, USUAL).is_err());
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
        let result = perform(op, &mut f.journal, &AtomicU64::new(0), &Cancel::default(), &open_late);
        held.take();
        // En el mismo disco no se copia: donde se puede mover algo abierto, sigue siendo el mismo archivo y no se pierde nada.
        if same_volume && !BLOCKS_RENAME {
            result.unwrap();
            assert_linked(&f);
            continue;
        }
        let err = result.unwrap_err();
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
        execute(&src, &dst, USUAL, Default::default(), &mut f.journal, &copied, &Cancel::default(), &no_fault)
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
        USUAL,
        preflight::Options::default(),
        &mut f.journal,
        &AtomicU64::new(0), &Cancel::default(),
        &no_fault,
    )
    .unwrap();
    assert_eq!(done.stage, Stage::Done);
    assert_linked(&f);
}

/// La carpeta ya se apartó y, antes de poner el enlace, un programa crea otra en su sitio.
#[test]
fn a_folder_created_in_the_way_never_costs_the_data() {
    for same_volume in [false, true] {
        let mut f = fixture();
        let (o, src) = (op(&f, same_volume), f.src.clone());
        let recreate = |s: Stage| {
            if s == Stage::Linking {
                fs::create_dir(&src)?;
                fs::write(src.join("nuevo.txt"), b"de cero")?;
            }
            Ok(())
        };
        let err = perform(o, &mut f.journal, &AtomicU64::new(0), &Cancel::default(), &recreate).unwrap_err();
        assert!(matches!(&err, MoveError::Failed { rollback: Err(why), .. } if why.contains("un programa creó otra carpeta")), "{err}");
        let away = if same_volume { f.dst.clone() } else { with_suffix(&f.src, BACKUP_SUFFIX) };
        assert_eq!(snapshot(&away), f.original, "los datos siguen enteros");
        assert_eq!(snapshot(&f.dst), f.original);
        assert_eq!(fs::read(f.src.join("nuevo.txt")).unwrap(), b"de cero");
        // Quitada de en medio, se revierte como siempre.
        fs::rename(&f.src, f.tmp.path().join("la nueva")).unwrap();
        rollback_incomplete(&mut f.journal, 1).unwrap();
        assert_original_intact(&f, "carpeta en medio");
    }
}

#[test]
fn a_backup_that_changed_after_moving_is_never_removed() {
    let mut f = fixture();
    let id = moved(&mut f, false);
    let bak = with_suffix(&f.src, BACKUP_SUFFIX);
    let mut o = f.journal.get(id).unwrap().clone();
    assert_eq!(o.backup_mark.is_some(), !BLOCKS_RENAME);
    o.backup_mark = Some(copier::mark(&bak).unwrap());
    f.journal.put(&o).unwrap();
    // Un programa que no se vio seguía guardando en la carpeta de antes.
    fs::write(bak.join("tarde.txt"), b"solo esta aqui").unwrap();
    let e = release_space(&mut f.journal, id, true).unwrap_err();
    assert!(e.to_string().starts_with("Algo cambió en"), "{e}");
    undo(&mut f.journal, id, &AtomicU64::new(0), &no_fault).unwrap();
    assert!(discard_leftovers(&mut f.journal, id, true).is_err());
    assert_eq!(fs::read(bak.join("tarde.txt")).unwrap(), b"solo esta aqui");
    assert!(is_real_dir(&f.dst), "ni la otra copia");
    fs::rename(bak.join("tarde.txt"), f.tmp.path().join("rescatado")).unwrap();
    discard_leftovers(&mut f.journal, id, true).unwrap();
    assert!(!present(&bak) && !present(&f.dst));
}

#[cfg(target_os = "linux")]
mod linux;
