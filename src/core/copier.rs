//! Copia de carpetas que nunca entra en enlaces: los recrea como enlaces.

use std::collections::HashMap;
use std::fmt;
use std::fs::{self, Metadata};
use std::hash::{BuildHasher, RandomState};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicU8, Ordering};
use std::time::UNIX_EPOCH;

use walkdir::WalkDir;

use super::cause::Cause;
use super::preflight::{strip_verbatim, verbatim};
use super::place;
use super::sys::{copy::Copying, files, links};
use crate::tr;
use super::i18n::SYSTEM;

/// Si se puede cancelar una copia, y si ya se pidió. Lo comparten quien copia y quien mira: lo que
/// llegue antes gana, así que nunca se cancela algo que ya siguió adelante.
#[derive(Debug, Default)]
pub struct Cancel(AtomicU8);

impl Cancel {
    const OPEN: u8 = 0;
    const ASKED: u8 = 1;
    const CLOSED: u8 = 2;

    fn swap_open(&self, to: u8) -> bool {
        self.0.compare_exchange(Self::OPEN, to, Ordering::SeqCst, Ordering::SeqCst).is_ok()
    }

    /// Pide cancelar. `false` si ya no se puede.
    pub fn ask(&self) -> bool {
        self.swap_open(Self::ASKED) || self.asked()
    }

    pub fn asked(&self) -> bool {
        self.0.load(Ordering::SeqCst) == Self::ASKED
    }

    /// Todavía se puede cancelar.
    pub fn open(&self) -> bool {
        self.0.load(Ordering::SeqCst) == Self::OPEN
    }

    /// Desde aquí ya no se puede cancelar. Falla si se pidió antes.
    pub fn close(&self) -> io::Result<()> {
        self.swap_open(Self::CLOSED);
        self.check()
    }

    /// Para otra operación, que se podrá cancelar.
    pub fn reset(&self) {
        self.0.store(Self::OPEN, Ordering::SeqCst);
    }

    /// Falla si se pidió cancelar.
    pub fn check(&self) -> io::Result<()> {
        if self.asked() { Err(Cause::Cancelled.into()) } else { Ok(()) }
    }
}

/// Recuento de lo que hay (o se copió) en un árbol de carpetas.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Tally {
    pub files: u64,
    pub dirs: u64,
    pub links: u64,
    pub bytes: u64,
}

/// Qué no se pudo copiar y por qué, para poder decirlo.
#[derive(Debug)]
struct NotCopied {
    path: PathBuf,
    error: io::Error,
}

impl fmt::Display for NotCopied {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let path = self.path.display();
        f.write_str(&match Cause::of(&self.error) {
            Some(Cause::Denied) => tr!("{SYSTEM} no dejó copiar {path} (acceso denegado)", "{SYSTEM} did not allow copying {path} (access denied)"),
            _ => tr!("no se pudo copiar {path}: {}", "{path} could not be copied: {}", self.error),
        })
    }
}

impl std::error::Error for NotCopied {}

fn not_copied(path: &Path) -> impl Fn(io::Error) -> io::Error + '_ {
    move |error| io::Error::new(error.kind(), NotCopied { path: strip_verbatim(path), error })
}

/// La causa de un error, también si viene de copiar un archivo.
pub fn cause(e: &io::Error) -> Option<Cause> {
    let inner = e.get_ref().and_then(|e| e.downcast_ref::<NotCopied>());
    Cause::of(inner.map_or(e, |n| &n.error))
}

/// Cómo estaba el origen al copiarlo, para saber si un programa lo cambió después.
#[derive(Debug, Default)]
pub struct Seen {
    hasher: RandomState,
    /// Tamaño y fecha de cada cosa, por su ruta (resumida: puede haber millones).
    items: HashMap<u64, (u64, u64)>,
}

impl Seen {
    fn stamp(meta: &Metadata) -> (u64, u64) {
        // De una carpeta solo importa que esté: lo de dentro se mira aparte.
        if meta.is_dir() { (0, 0) } else { files::stamp(meta) }
    }

    fn note(&mut self, rel: &Path, meta: &Metadata) {
        self.items.insert(self.hasher.hash_one(rel.as_os_str()), Self::stamp(meta));
    }

    /// Cuenta la copia. Falla si algo quedó con otro nombre: hay discos que quitan el punto final, y al deshacer volvería así.
    pub fn tally(&self, copy: &Path, cancel: &Cancel) -> io::Result<Tally> {
        count_in(copy, cancel, |name| match self.items.contains_key(&self.hasher.hash_one(name.as_os_str())) {
            true => Ok(()),
            false => Err(io::Error::other(tr!(
                "la copia no salió con los mismos nombres: el disco de destino cambió uno por «{}»",
                "the copy did not keep the same names: the destination drive changed one to «{}»",
                name.display()
            ))),
        })
    }

    /// Lo primero de `root` que es nuevo o distinto de lo que se copió. Lo borrado no cuenta: está en la copia.
    pub fn changed(&self, root: &Path, cancel: &Cancel) -> io::Result<Option<PathBuf>> {
        let root = verbatim(root);
        for entry in WalkDir::new(&root).follow_links(false).min_depth(1) {
            cancel.check()?;
            let entry = entry.map_err(io::Error::from)?;
            let rel = entry.path().strip_prefix(&root).map_err(io::Error::other)?;
            let before = self.items.get(&self.hasher.hash_one(rel.as_os_str()));
            // La lista de la carpeta puede ir atrasada: si no cuadra, se mira el archivo.
            let same = |meta: &Metadata| before == Some(&Self::stamp(meta));
            if !entry.metadata().is_ok_and(|m| same(&m)) && !same(&fs::symlink_metadata(entry.path())?) {
                return Ok(Some(strip_verbatim(entry.path())));
            }
        }
        Ok(None)
    }
}

/// Un número que cambia si cambia algo de `root`: nombres, tamaños o fechas. Se guarda en el registro: no cambiar cómo se
/// calcula. Se suma lo de cada cosa (FNV-1a), así que da igual en qué orden salgan.
pub fn mark(root: &Path) -> io::Result<u64> {
    let add = |hash: u64, bytes: &[u8]| bytes.iter().fold(hash, |hash, b| (hash ^ u64::from(*b)).wrapping_mul(0x0000_0100_0000_01b3));
    let root = verbatim(root);
    let mut sum = 0u64;
    for entry in WalkDir::new(&root).follow_links(false).min_depth(1) {
        let entry = entry.map_err(io::Error::from)?;
        let rel = entry.path().strip_prefix(&root).map_err(io::Error::other)?;
        // Al archivo, no a la lista de la carpeta: en Windows puede ir atrasada, y la marca cambiaría sola.
        let meta = fs::symlink_metadata(entry.path())?;
        let mut hash = add(0xcbf2_9ce4_8422_2325, rel.as_os_str().as_encoded_bytes());
        // De una carpeta solo importa que esté: lo de dentro se mira aparte.
        if !meta.is_dir() {
            let when = meta.modified()?.duration_since(UNIX_EPOCH).unwrap_or_else(|before| before.duration());
            hash = add(add(hash, &meta.len().to_le_bytes()), &when.as_nanos().to_le_bytes());
        }
        sum = sum.wrapping_add(hash);
    }
    Ok(sum)
}

/// Copia `src` en `dst` (que no debe existir). Devuelve lo copiado, contado en el origen, y cómo estaba.
/// `copied_bytes` avanza a medida que se copia (para la barra de progreso). Con `cancel` se corta, también a
/// mitad de un archivo grande; lo copiado hasta entonces lo quita quien llama.
pub fn copy_tree(src: &Path, dst: &Path, copied_bytes: &AtomicU64, cancel: &Cancel) -> io::Result<(Tally, Seen)> {
    let (src, dst) = (&verbatim(src), &verbatim(dst));
    if let Some(why) = place::drive_inside(src) {
        return Err(io::Error::other(why));
    }
    let mut copying = Copying::start(src, dst)?;
    let (mut tally, mut seen) = (Tally::default(), Seen::default());
    for entry in WalkDir::new(src).follow_links(false).min_depth(1) {
        cancel.check()?;
        let entry = entry.map_err(io::Error::from)?;
        let rel = entry
            .path()
            .strip_prefix(src)
            .map_err(io::Error::other)?;
        let target = dst.join(rel);
        // Antes de copiarlo: si cambia a la mitad, se nota.
        seen.note(rel, &fs::symlink_metadata(entry.path()).map_err(not_copied(entry.path()))?);
        let ft = entry.file_type();
        if ft.is_symlink() {
            links::copy(entry.path(), &target).map_err(not_copied(entry.path()))?;
            tally.links += 1;
        } else if ft.is_dir() {
            copying.folder(entry.path(), &target).map_err(not_copied(entry.path()))?;
            tally.dirs += 1;
        } else {
            let n = copying.file(entry.path(), &target, copied_bytes, cancel).map_err(not_copied(entry.path()))?;
            tally.files += 1;
            tally.bytes += n;
        }
    }
    copying.finish()?;
    Ok((tally, seen))
}

/// Cuenta lo que hay en `root` sin seguir enlaces.
pub fn tally(root: &Path) -> io::Result<Tally> {
    count_in(root, &Cancel::default(), |_| Ok(()))
}

/// Cuenta y pregunta por cada nombre, contado desde `root`.
fn count_in(root: &Path, cancel: &Cancel, check: impl Fn(&Path) -> io::Result<()>) -> io::Result<Tally> {
    let mut tally = Tally::default();
    let root = verbatim(root);
    for entry in WalkDir::new(&root).follow_links(false).min_depth(1) {
        cancel.check()?;
        let entry = entry.map_err(io::Error::from)?;
        check(entry.path().strip_prefix(&root).map_err(io::Error::other)?)?;
        let ft = entry.file_type();
        if ft.is_symlink() {
            tally.links += 1;
        } else if ft.is_dir() {
            tally.dirs += 1;
        } else {
            tally.files += 1;
            tally.bytes += entry.metadata().map_err(io::Error::from)?.len();
        }
    }
    Ok(tally)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::preflight::same_path;
    use crate::core::safe_fs::{is_link, test_util::{precious_dir, TempDir}};

    #[test]
    fn a_big_file_stops_in_the_middle_and_leaves_no_piece() {
        let tmp = TempDir::new();
        let (src, dst) = (tmp.path().join("grande.bin"), tmp.path().join("copia").join("grande.bin"));
        fs::write(&src, vec![7u8; 64 << 20]).unwrap();
        let (copied, cancel) = (AtomicU64::new(0), Cancel::default());
        let mut copying = Copying::start(tmp.path(), dst.parent().unwrap()).unwrap();
        let result = std::thread::scope(|s| {
            let copy = s.spawn(|| copying.file(&src, &dst, &copied, &cancel));
            while copied.load(Ordering::Relaxed) == 0 && !copy.is_finished() {
                std::hint::spin_loop();
            }
            assert!(cancel.ask());
            copy.join().unwrap()
        });
        // En un PC muy rápido puede acabar antes: entonces está entera. En Linux el trozo lo quita quien llama.
        match result {
            Err(e) => assert!(cause(&e) == Some(Cause::Cancelled) && !(cfg!(windows) && dst.exists()), "{e}"),
            Ok(n) => assert_eq!(n, 64 << 20),
        }
        assert_eq!(fs::metadata(&src).unwrap().len(), 64 << 20);
    }

    #[test]
    fn very_long_paths_keep_date_and_attributes() {
        let tmp = TempDir::new();
        let src = tmp.path().join("a".repeat(100)).join("b".repeat(100)).join("c".repeat(100));
        fs::create_dir_all(&src).unwrap();
        let file = src.join("dato.txt");
        fs::write(&file, b"hola").unwrap();
        let old = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000);
        fs::File::options().write(true).open(&file).unwrap().set_modified(old).unwrap();
        let mut only_read = fs::metadata(&file).unwrap().permissions();
        only_read.set_readonly(true);
        fs::set_permissions(&file, only_read.clone()).unwrap();
        let dst = tmp.path().join("z".repeat(120));
        let top = tmp.path().join("a".repeat(100));
        let copied = AtomicU64::new(0);
        copy_tree(&top, &dst, &copied, &Cancel::default()).unwrap();
        let there = dst.join("b".repeat(100)).join("c".repeat(100)).join("dato.txt");
        let meta = fs::metadata(&there).unwrap();
        assert_eq!((fs::read(&there).unwrap(), copied.into_inner()), (b"hola".to_vec(), 4));
        assert!(meta.modified().unwrap() == old && meta.permissions().readonly());
        #[allow(clippy::permissions_set_readonly_false)]
        only_read.set_readonly(false);
        fs::set_permissions(&file, only_read.clone()).unwrap();
        fs::set_permissions(&there, only_read).unwrap();
    }

    #[test]
    fn names_that_end_in_a_dot_or_a_space_are_not_mixed_up() {
        let tmp = TempDir::new();
        let (src, dst) = (tmp.path().join("src"), tmp.path().join("dst.pathshift-partial"));
        fs::create_dir(&src).unwrap();
        for (name, text) in [("a", "sin punto"), ("a.", "con punto"), ("b ", "con espacio")] {
            fs::write(verbatim(&src).join(name), text).unwrap();
        }
        fs::create_dir(verbatim(&src).join("carpeta.")).unwrap();
        let (copied, _) = copy_tree(&src, &dst, &AtomicU64::new(0), &Cancel::default()).unwrap();
        assert_eq!(copied, tally(&dst).unwrap());
        assert_eq!((copied.files, copied.dirs), (3, 1));
        assert_eq!(fs::read(verbatim(&dst).join("a.")).unwrap(), b"con punto");
        assert_eq!(fs::read(verbatim(&dst).join("a")).unwrap(), b"sin punto");
        crate::core::safe_fs::remove_staging(&dst).unwrap();
        assert!(!dst.exists());
        // Para que el resto se pueda limpiar.
        let owned = tmp.path().join("src.pathshift-bak");
        fs::rename(&src, &owned).unwrap();
        crate::core::safe_fs::delete_owned(&owned).unwrap();
    }

    #[test]
    fn what_changes_after_being_copied_is_noticed() {
        let tmp = TempDir::new();
        let src = tmp.path().join("src");
        fs::create_dir_all(src.join("sub")).unwrap();
        for name in ["uno", "dos", "sub/tres"] {
            fs::write(src.join(name), b"igual").unwrap();
        }
        let (_, seen) = copy_tree(&src, &tmp.path().join("dst"), &AtomicU64::new(0), &Cancel::default()).unwrap();
        let changed = || seen.changed(&src, &Cancel::default()).unwrap();
        assert_eq!(changed(), None);
        fs::create_dir(src.join("nueva")).unwrap();
        assert_eq!(changed(), Some(src.join("nueva")));
        fs::rename(src.join("nueva"), tmp.path().join("fuera")).unwrap();
        // Mismo tamaño, otra fecha.
        let file = fs::File::options().write(true).open(src.join("sub/tres")).unwrap();
        file.set_modified(std::time::SystemTime::now() + std::time::Duration::from_secs(5)).unwrap();
        drop(file);
        assert_eq!(changed(), Some(src.join("sub").join("tres")));
    }

    #[test]
    fn a_copy_with_another_name_is_not_good() {
        let tmp = TempDir::new();
        let (src, dst) = (tmp.path().join("src"), tmp.path().join("dst"));
        fs::create_dir_all(src.join("Discos").join("R.E.M")).unwrap();
        fs::write(src.join("Discos").join("lista.txt"), b"1").unwrap();
        let (copied, seen) = copy_tree(&src, &dst, &AtomicU64::new(0), &Cancel::default()).unwrap();
        assert_eq!(seen.tally(&dst, &Cancel::default()).unwrap(), copied);
        fs::rename(dst.join("Discos").join("R.E.M"), dst.join("Discos").join("REM")).unwrap();
        assert_eq!(tally(&dst).unwrap(), copied, "contando no se nota");
        assert!(seen.tally(&dst, &Cancel::default()).unwrap_err().to_string().contains("REM"));
    }

    #[test]
    fn the_mark_says_if_anything_changed() {
        let tmp = TempDir::new();
        let root = tmp.path().join("respaldo");
        fs::create_dir_all(root.join("sub")).unwrap();
        for name in ["uno", "dos", "sub/tres"] {
            fs::write(root.join(name), name).unwrap();
        }
        let first = mark(&root).unwrap();
        fs::rename(&root, tmp.path().join("otro nombre")).unwrap();
        let root = tmp.path().join("otro nombre");
        assert_eq!(mark(&root).unwrap(), first, "dónde esté da igual");
        fs::create_dir(root.join("nueva")).unwrap();
        assert_ne!(mark(&root).unwrap(), first);
        fs::rename(root.join("nueva"), tmp.path().join("fuera")).unwrap();
        fs::rename(root.join("uno"), root.join("UNO!")).unwrap();
        assert_ne!(mark(&root).unwrap(), first);
        fs::rename(root.join("UNO!"), root.join("uno")).unwrap();
        assert_eq!(mark(&root).unwrap(), first);
        // Mismo tamaño, otra fecha.
        let file = fs::File::options().write(true).open(root.join("sub/tres")).unwrap();
        file.set_modified(std::time::SystemTime::now() + std::time::Duration::from_secs(5)).unwrap();
        assert_ne!(mark(&root).unwrap(), first);
    }

    #[test]
    fn whoever_comes_first_wins() {
        let c = Cancel::default();
        assert!(c.open() && c.close().is_ok() && !c.ask() && !c.asked(), "ya no se puede");
        c.reset();
        assert!(c.ask() && c.ask() && c.close().is_err() && c.asked());
    }

    #[test]
    fn copies_files_dirs_and_links_as_links() {
        let tmp = TempDir::new();
        let (outside, _) = precious_dir(tmp.path());
        let src = tmp.path().join("src");
        fs::create_dir_all(src.join("a").join("b")).unwrap();
        fs::write(src.join("raiz.txt"), b"hola").unwrap();
        fs::write(src.join("a").join("b").join("hondo.bin"), [7u8; 1000]).unwrap();
        crate::core::safe_fs::test_util::link(&outside, src.join("a").join("enlace")).unwrap();

        let dst = tmp.path().join("dst");
        let progress = AtomicU64::new(0);
        let (copied, _) = copy_tree(&src, &dst, &progress, &Cancel::default()).unwrap();

        let expected = Tally {
            files: 2,
            dirs: 2,
            links: 1,
            bytes: 1004,
        };
        assert_eq!(copied, expected);
        assert_eq!(tally(&dst).unwrap(), expected);
        assert_eq!(progress.load(Ordering::Relaxed), 1004);
        assert_eq!(fs::read(dst.join("raiz.txt")).unwrap(), b"hola");

        // El enlace se copió como enlace al mismo sitio, sin duplicar su contenido.
        let new_link = dst.join("a").join("enlace");
        assert!(is_link(&new_link).unwrap());
        assert!(same_path(&fs::read_link(&new_link).unwrap(), &outside));
    }

    #[test]
    fn refuses_existing_destination() {
        let tmp = TempDir::new();
        let (dir, _) = precious_dir(tmp.path());
        let src = tmp.path().join("src");
        fs::create_dir(&src).unwrap();
        assert!(copy_tree(&src, &dir, &AtomicU64::new(0), &Cancel::default()).is_err());
        assert!(dir.join("importante.txt").exists());
    }
}
