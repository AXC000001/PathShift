//! Ejecuta "Mover y enlazar" paso a paso, con journal y rollback automático.
//!
//! Garantías (ver CLAUDE.md):
//! - Antes de ejecutar se repite el preflight: si algo bloquea, no se toca nada.
//! - Cada paso se apunta en el journal ANTES de hacerlo.
//! - Si un paso falla, se revierte todo lo anterior.
//! - La copia solo se borra cuando el original está de vuelta en su sitio.
#![cfg_attr(not(test), allow(dead_code))] // se conecta a la UI en el paso 4b

use std::fmt;
use std::fs;
use std::io;
use std::path::Path;
use std::sync::atomic::AtomicU64;
use std::time::{SystemTime, UNIX_EPOCH};

use super::journal::{Journal, Operation, Stage};
use super::preflight::{self, same_path, with_suffix, Level, BACKUP_SUFFIX};
use super::safe_fs::{self, STAGING_SUFFIX};
use super::{copier, count, human_bytes, LinkKind};

/// Se llama antes de cada paso. En producción no hace nada; los tests lo usan
/// para simular un fallo en un paso concreto.
pub type Fault<'a> = &'a dyn Fn(Stage) -> io::Result<()>;

pub fn no_fault(_: Stage) -> io::Result<()> {
    Ok(())
}

#[derive(Debug)]
pub enum MoveError {
    /// El preflight encontró problemas: no se hizo nada.
    Blocked(Vec<String>),
    /// No se pudo escribir el journal al empezar: no se hizo nada.
    Journal(io::Error),
    /// Falló un paso. `rollback` dice si se pudo dejar todo como estaba.
    Failed {
        stage: Stage,
        error: String,
        rollback: Result<(), String>,
    },
}

impl fmt::Display for MoveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MoveError::Blocked(reasons) => {
                write!(f, "No se hizo nada. Problemas: {}", reasons.join(" "))
            }
            MoveError::Journal(e) => write!(
                f,
                "No se pudo escribir el registro de operaciones ({e}). No se hizo nada."
            ),
            MoveError::Failed {
                stage,
                error,
                rollback: Ok(()),
            } => write!(
                f,
                "Falló el paso «{}»: {error}. Se revirtió todo: tus datos están como al principio.",
                stage.label()
            ),
            MoveError::Failed {
                stage,
                error,
                rollback: Err(r),
            } => write!(
                f,
                "Falló el paso «{}»: {error}. La reversión automática no pudo terminar ({r}). \
                 No se borró ningún dato; la operación queda pendiente de revisión.",
                stage.label()
            ),
        }
    }
}

/// Mueve `source` a `dest` y deja un enlace en `source`.
pub fn execute(
    source: &Path,
    dest: &Path,
    kind: LinkKind,
    journal: &mut Journal,
    copied_bytes: &AtomicU64,
    fault: Fault,
) -> Result<Operation, MoveError> {
    let plan = preflight::build_plan(source, dest, kind, &AtomicU64::new(0));
    let Some(spec) = plan.spec else {
        let reasons = plan
            .checks
            .into_iter()
            .filter(|c| c.level == Level::Block)
            .map(|c| c.msg)
            .collect();
        return Err(MoveError::Blocked(reasons));
    };
    let mut id = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64);
    while journal.get(id).is_some() {
        id += 1;
    }
    let op = Operation {
        id,
        source: spec.source,
        dest: spec.dest,
        kind,
        same_volume: spec.same_volume,
        stage: Stage::Planned,
        created_dirs: Vec::new(),
        error: None,
    };
    perform(op, journal, copied_bytes, fault)
}

/// Revierte una operación que quedó a medias (p. ej. la app se cerró en medio).
pub fn rollback_incomplete(journal: &mut Journal, id: u64) -> io::Result<()> {
    let mut op = journal
        .get(id)
        .cloned()
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "operación no encontrada"))?;
    rollback(&mut op, journal)
}

fn perform(
    mut op: Operation,
    journal: &mut Journal,
    copied_bytes: &AtomicU64,
    fault: Fault,
) -> Result<Operation, MoveError> {
    journal.put(&op).map_err(MoveError::Journal)?;
    match run_steps(&mut op, journal, copied_bytes, fault) {
        Ok(()) => {
            op.stage = Stage::Done;
            // Si esto fallara, al reabrir la operación saldría como pendiente y
            // revertirla sigue siendo seguro.
            let _ = journal.put(&op);
            Ok(op)
        }
        Err((stage, e)) => {
            op.error = Some(e.to_string());
            let rollback = rollback(&mut op, journal).map_err(|e| e.to_string());
            Err(MoveError::Failed {
                stage,
                error: e.to_string(),
                rollback,
            })
        }
    }
}

type StepResult = Result<(), (Stage, io::Error)>;

/// Apunta el paso en el journal (antes de hacerlo) y da la oportunidad de simular un fallo.
fn enter(op: &mut Operation, journal: &mut Journal, fault: Fault, stage: Stage) -> StepResult {
    op.stage = stage;
    journal.put(op).map_err(|e| (stage, e))?;
    fault(stage).map_err(|e| (stage, e))
}

fn at(stage: Stage) -> impl Fn(io::Error) -> (Stage, io::Error) {
    move |e| (stage, e)
}

fn run_steps(
    op: &mut Operation,
    journal: &mut Journal,
    copied_bytes: &AtomicU64,
    fault: Fault,
) -> StepResult {
    let src = op.source.clone();
    let dst = op.dest.clone();

    enter(op, journal, fault, Stage::CreatingParent)?;
    if let Some(parent) = dst.parent() {
        op.created_dirs = parent
            .ancestors()
            .take_while(|a| !present(a))
            .map(Path::to_path_buf)
            .collect();
        journal.put(op).map_err(at(Stage::CreatingParent))?;
        fs::create_dir_all(parent).map_err(at(Stage::CreatingParent))?;
    }

    if op.same_volume {
        enter(op, journal, fault, Stage::Moving)?;
        fs::rename(&src, &dst).map_err(at(Stage::Moving))?;
    } else {
        let staging = with_suffix(&dst, STAGING_SUFFIX);
        let bak = with_suffix(&src, BACKUP_SUFFIX);

        enter(op, journal, fault, Stage::Copying)?;
        let copied = copier::copy_tree(&src, &staging, copied_bytes).map_err(at(Stage::Copying))?;

        enter(op, journal, fault, Stage::Verifying)?;
        let found = copier::tally(&staging).map_err(at(Stage::Verifying))?;
        if found != copied {
            return Err((
                Stage::Verifying,
                io::Error::other(format!(
                    "la copia no coincide: se copiaron {} ({}) pero hay {} ({})",
                    count(copied.files, "archivo", "archivos"),
                    human_bytes(copied.bytes),
                    count(found.files, "archivo", "archivos"),
                    human_bytes(found.bytes)
                )),
            ));
        }

        enter(op, journal, fault, Stage::RenamingCopy)?;
        fs::rename(&staging, &dst).map_err(at(Stage::RenamingCopy))?;

        enter(op, journal, fault, Stage::SettingAside)?;
        fs::rename(&src, &bak).map_err(at(Stage::SettingAside))?;
    }

    enter(op, journal, fault, Stage::Linking)?;
    create_link(op.kind, &src, &dst).map_err(at(Stage::Linking))?;

    enter(op, journal, fault, Stage::VerifyingLink)?;
    verify_link(&src, &dst).map_err(at(Stage::VerifyingLink))?;
    Ok(())
}

fn create_link(kind: LinkKind, link: &Path, target: &Path) -> io::Result<()> {
    match kind {
        LinkKind::Symlink => std::os::windows::fs::symlink_dir(target, link),
        LinkKind::Junction => junction::create(target, link),
        LinkKind::Hardlink => Err(io::Error::other("un hardlink no sirve para carpetas")),
    }
}

/// El enlace existe, apunta exactamente al destino y se puede leer a través de él.
fn verify_link(link: &Path, target: &Path) -> io::Result<()> {
    if !safe_fs::is_link(link)? {
        return Err(io::Error::other(format!("{} no es un enlace", link.display())));
    }
    let actual = fs::read_link(link)?;
    if !same_path(&actual, target) {
        return Err(io::Error::other(format!(
            "el enlace apunta a {} en vez de a {}",
            actual.display(),
            target.display()
        )));
    }
    fs::read_dir(link)?;
    Ok(())
}

/// Deja el disco como estaba antes de la operación y lo apunta en el journal.
fn rollback(op: &mut Operation, journal: &mut Journal) -> io::Result<()> {
    let result = undo_on_disk(op);
    match &result {
        Ok(()) => op.stage = Stage::RolledBack,
        Err(e) => {
            op.stage = Stage::RollbackFailed;
            let before = op.error.take().unwrap_or_default();
            op.error = Some(format!("{before} | reversión: {e}"));
        }
    }
    journal.put(op)?;
    result
}

/// Revierte mirando el estado real del disco, así funciona aunque la app se
/// haya caído en medio de cualquier paso. Nunca borra datos originales.
fn undo_on_disk(op: &Operation) -> io::Result<()> {
    let (src, dst) = (&op.source, &op.dest);

    // 1. Quitar el enlace del origen, solo si es el nuestro.
    if safe_fs::is_link(src).unwrap_or(false) {
        let target = fs::read_link(src)?;
        if !same_path(&target, dst) {
            return Err(io::Error::other(format!(
                "{} es un enlace que no apunta a {}; no se toca",
                src.display(),
                dst.display()
            )));
        }
        safe_fs::remove_link(src).map_err(io::Error::other)?;
    }

    // 2. Devolver el original a su sitio.
    if op.same_volume {
        if !present(src) && present(dst) && op.stage >= Stage::Moving {
            fs::rename(dst, src)?;
        }
    } else {
        let bak = with_suffix(src, BACKUP_SUFFIX);
        if !present(src) && present(&bak) {
            fs::rename(&bak, src)?;
        }
    }
    if !is_real_dir(src) {
        return Err(io::Error::other(format!(
            "el original no está en {}; no se borra nada",
            src.display()
        )));
    }

    // 3. Quitar la copia (solo ahora que el original está a salvo).
    if !op.same_volume {
        let staging = with_suffix(dst, STAGING_SUFFIX);
        // El destino solo es nuestro si llegamos a renombrar la copia (el
        // preflight comprobó que no existía al empezar).
        if present(dst) && op.stage >= Stage::RenamingCopy {
            fs::rename(dst, &staging)?;
        }
        if present(&staging) {
            safe_fs::remove_staging(&staging).map_err(io::Error::other)?;
        }
    }

    // 4. Quitar las carpetas padre que creamos, si quedaron vacías.
    for dir in &op.created_dirs {
        let _ = safe_fs::remove_empty_dir(dir);
    }
    Ok(())
}

fn present(p: &Path) -> bool {
    fs::symlink_metadata(p).is_ok()
}

fn is_real_dir(p: &Path) -> bool {
    fs::symlink_metadata(p).is_ok_and(|m| m.is_dir() && !m.file_type().is_symlink())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::preflight::strip_verbatim;
    use crate::core::safe_fs::test_util::{precious_dir, TempDir};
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
        junction::create(&outside, src.join("enlace-interno")).unwrap();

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
            kind: LinkKind::Junction,
            same_volume,
            stage: Stage::Planned,
            created_dirs: Vec::new(),
            error: None,
        }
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
        let done = perform(o, &mut f.journal, &AtomicU64::new(0), &no_fault).unwrap();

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
        perform(o, &mut f.journal, &AtomicU64::new(0), &no_fault).unwrap();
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
                let err = perform(o, &mut f.journal, &AtomicU64::new(0), &fail_at(stage))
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
    fn crash_mid_operation_is_recovered_on_restart() {
        for (same_volume, stages) in [(false, &CROSS_STAGES[..]), (true, &SAME_STAGES[..])] {
            for &stage in stages {
                let ctx = format!("mismo disco={same_volume}, apagón en {stage:?}");
                let mut f = fixture();
                let mut o = op(&f, same_volume);
                f.journal.put(&o).unwrap();
                // "Apagón": el paso falla y nadie revierte.
                run_steps(&mut o, &mut f.journal, &AtomicU64::new(0), &fail_at(stage))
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
        copier::copy_tree(&f.src, &f.dst, &AtomicU64::new(0)).unwrap();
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
        junction::create(&elsewhere, &f.src).unwrap();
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
            LinkKind::Junction,
            &mut f.journal,
            &AtomicU64::new(0),
            &no_fault,
        )
        .unwrap_err();
        assert!(matches!(err, MoveError::Blocked(_)), "{err}");
        assert!(f.journal.ops().is_empty());
        assert_eq!(snapshot(&f.src), f.original);
    }

    #[test]
    fn execute_end_to_end() {
        let mut f = fixture();
        let done = execute(
            &f.src,
            &f.dst,
            LinkKind::Junction,
            &mut f.journal,
            &AtomicU64::new(0),
            &no_fault,
        )
        .unwrap();
        assert_eq!(done.stage, Stage::Done);
        assert_linked(&f);
    }
}
