//! Archivos: que lleguen al disco, abrirlos solo para nosotros y lo que dice Linux de ellos.

use std::fs::{self, File, Metadata, OpenOptions};
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

use rustix::fs::{flock, renameat_with, syncfs, FlockOperation, RenameFlags, CWD};
use rustix::io::Errno;

use crate::core::cause::Cause;
use crate::core::durable::failed;

/// Lleva al disco lo que quede en memoria del disco entero donde está la carpeta, nombres incluidos. Se llama antes de
/// quitar la otra copia. Uno a uno serían miles de esperas, y se saltaría lo que no se deja abrir.
pub fn flush_tree(root: &Path) -> io::Result<()> {
    let dir = File::open(root)?;
    syncfs(&dir).map_err(|e| failed(root, &e.into()))
}

/// Que el nombre nuevo de algo de `dir` aguante un apagón: en Linux los nombres los guarda la carpeta.
pub fn sync_dir(dir: &Path) -> io::Result<()> {
    match File::open(dir)?.sync_all() {
        // Ese formato no sabe hacerlo con una carpeta.
        Err(e) if [Errno::INVAL, Errno::NOTSUP].iter().any(|n| e.raw_os_error() == Some(n.raw_os_error())) => Ok(()),
        done => done,
    }
}

/// Cambia el nombre sin pisar nunca lo que haya: por su cuenta, Linux sustituye una carpeta vacía sin avisar.
pub fn rename_new(from: &Path, to: &Path) -> io::Result<()> {
    match renameat_with(CWD, from, CWD, to, RenameFlags::NOREPLACE) {
        // Algunos formatos no saben prometerlo: se mira antes, que es lo más que se puede.
        Err(Errno::INVAL | Errno::NOSYS | Errno::NOTSUP) if fs::symlink_metadata(to).is_err() => fs::rename(from, to),
        Err(Errno::INVAL | Errno::NOSYS | Errno::NOTSUP) => Err(Cause::Exists.into()),
        done => done.map_err(Into::into),
    }
}

/// Abre un archivo solo para nosotros. En Linux es un acuerdo entre quienes lo piden así: vale entre dos PathShift, no
/// contra otros programas. Se suelta solo al cerrarlo, aunque la app se caiga.
pub fn open_alone(how: &mut OpenOptions, path: &Path) -> io::Result<File> {
    let file = how.open(path)?;
    flock(&file, FlockOperation::NonBlockingLockExclusive)?;
    Ok(file)
}

/// Tamaño y fecha del último cambio. La fecha es la que lleva el sistema (`ctime`), que un programa no puede disimular.
pub fn stamp(meta: &Metadata) -> (u64, u64) {
    let nanos = i128::from(meta.ctime()) * 1_000_000_000 + i128::from(meta.ctime_nsec());
    (meta.len(), nanos as u64)
}

/// En Linux no hay archivos a medias en la nube que se distingan de los demás.
pub fn only_online(_meta: &Metadata) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::safe_fs::test_util::{precious_dir, TempDir};

    #[test]
    fn a_rename_never_replaces_anything() {
        let tmp = TempDir::new();
        let (dir, file) = precious_dir(tmp.path());
        let empty = tmp.path().join("vacía");
        fs::create_dir(&empty).unwrap();
        let e = rename_new(&dir, &empty).unwrap_err();
        assert_eq!(Cause::of(&e), Some(Cause::Exists), "{e}");
        assert!(file.exists() && empty.exists());
        rename_new(&dir, &tmp.path().join("libre")).unwrap();
        assert!(!dir.exists() && tmp.path().join("libre/importante.txt").exists());
    }

    #[test]
    fn a_file_is_ours_until_we_close_it() {
        let tmp = TempDir::new();
        let path = tmp.path().join("candado");
        let open = || open_alone(OpenOptions::new().write(true).create(true).truncate(false), &path);
        let ours = open().unwrap();
        assert_eq!(Cause::of(&open().unwrap_err()), Some(Cause::InUse));
        drop(ours);
        open().unwrap();
    }

    #[test]
    fn a_change_shows_even_with_the_same_size_and_date() {
        let tmp = TempDir::new();
        let (_, file) = precious_dir(tmp.path());
        let meta = fs::metadata(&file).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(30));
        fs::write(&file, b"no me BORRES").unwrap();
        File::options().write(true).open(&file).unwrap().set_modified(meta.modified().unwrap()).unwrap();
        assert_ne!(stamp(&fs::metadata(&file).unwrap()), stamp(&meta));
        flush_tree(tmp.path()).unwrap();
        sync_dir(tmp.path()).unwrap();
    }
}
