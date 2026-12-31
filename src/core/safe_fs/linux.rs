//! Cómo borra y manda a la Papelera Linux. Solo lo usa `safe_fs`, después de comprobar que se puede.
//!
//! La Papelera es la que comparten todos los escritorios (norma de FreeDesktop): lo tirado va a `files` y, en `info`, una
//! ficha con el mismo nombre dice de dónde salió y cuándo. Cada disco tiene la suya: a la de otro habría que copiar.

use std::fs::{self, DirBuilder, File, Metadata, OpenOptions, Permissions};
use std::io::{self, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use rustix::process::geteuid;

use crate::core::cause::Cause;
use crate::core::i18n::BIN;
use crate::core::sys::files::rename_new;
use crate::core::sys::paths::{drive_root, real, same_disk};
use crate::core::sys::places::trash;
use crate::core::sys::tools::local_time;
use crate::tr;

/// La de Linux admite cualquier nombre.
pub(super) fn refused_by_recycle_bin(_root: &Path) -> Option<PathBuf> {
    None
}

/// Manda `path` a la Papelera de su disco. Nunca copia ni borra: si no puede, `path` se queda donde está.
pub(super) fn recycle(path: &Path) -> io::Result<()> {
    let path = real(path);
    throw(&path, trash().as_deref(), drive_root(&path).as_deref())
        .map_err(|e| io::Error::other(tr!("la Papelera rechazó la carpeta: {e}", "the {BIN} refused the folder: {e}")))
}

/// `home`: la Papelera del usuario. `top`: dónde está conectado el disco de `path`, para usar la de ese disco.
fn throw(path: &Path, home: Option<&Path>, top: Option<&Path>) -> io::Result<()> {
    // En la de un disco se apunta la ruta desde él, para que valga aunque se conecte en otro sitio.
    let (bin, from) = match (home, top) {
        (Some(home), _) if same_disk(path, home) => (home.to_path_buf(), path),
        (_, Some(top)) => (of_drive(top)?, path.strip_prefix(top).unwrap_or(path)),
        _ => return Err(Cause::NoDrive.into()),
    };
    let (files, info) = (bin.join("files"), bin.join("info"));
    for dir in [&files, &info] {
        DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
    }
    let card = format!("[Trash Info]\nPath={}\nDeletionDate={}\n", encoded(from), local_time()?);
    let name = path.file_name().ok_or(Cause::BadName)?;
    for n in 1.. {
        let mut name = name.to_os_string();
        if n > 1 {
            name.push(format!(".{n}"));
        }
        let mut card_name = name.clone();
        card_name.push(".trashinfo");
        let card_path = info.join(card_name);
        // Primero la ficha, que reserva el nombre: sin ella, lo tirado no se podría devolver a su sitio.
        let mut file = match OpenOptions::new().write(true).create_new(true).mode(0o600).open(&card_path) {
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            opened => opened?,
        };
        let moved = write(&mut file, &card).and_then(|()| rename_new(path, &files.join(&name)));
        match moved {
            Ok(()) => return Ok(()),
            Err(e) => {
                fs::remove_file(&card_path)?;
                // Algo sin ficha con ese nombre: se prueba otro.
                if Cause::of(&e) != Some(Cause::Exists) {
                    return Err(e);
                }
            }
        }
    }
    unreachable!("siempre queda un número libre")
}

fn write(file: &mut File, text: &str) -> io::Result<()> {
    file.write_all(text.as_bytes())?;
    file.sync_all()
}

/// La Papelera de un disco que no es el de la casa: la que preparó el administrador para todos o, si no, una nuestra.
fn of_drive(top: &Path) -> io::Result<PathBuf> {
    const STICKY: u32 = 0o1000;
    let me = geteuid().as_raw();
    let shared = top.join(".Trash");
    if fs::symlink_metadata(&shared).is_ok_and(|m| m.is_dir() && m.mode() & STICKY != 0) {
        let own = shared.join(me.to_string());
        if ours(&own, me).is_ok() {
            return Ok(own);
        }
    }
    let own = top.join(format!(".Trash-{me}"));
    ours(&own, me).map(|()| own)
}

/// La crea si falta. Una que sea un enlace, de otro o donde escriba cualquiera no vale: llevaría los datos a otro sitio.
fn ours(dir: &Path, me: u32) -> io::Result<()> {
    match DirBuilder::new().mode(0o700).create(dir) {
        Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(e),
        _ => {}
    }
    let meta = fs::symlink_metadata(dir)?;
    // Los discos con formato de Windows no guardan dueños ni permisos: dicen los de quien los conectó.
    if meta.is_dir() && meta.uid() == me { Ok(()) } else { Err(Cause::Denied.into()) }
}

/// La ruta como la pide la norma: lo que no sea una letra, un número o uno de estos signos, en `%20`.
fn encoded(path: &Path) -> String {
    let mut out = String::new();
    for b in path.as_os_str().as_bytes() {
        if b.is_ascii_alphanumeric() || b"/-_.~".contains(b) {
            out.push(char::from(*b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Borra una sola entrada. Si es un enlace, borra solo el enlace.
pub(super) fn remove_entry_no_follow(path: &Path) -> io::Result<()> {
    // Aquí un enlace nunca cuenta como carpeta, y así se quita.
    if fs::symlink_metadata(path)?.is_dir() { fs::remove_dir(path) } else { fs::remove_file(path) }
}

/// En Linux manda la carpeta: un archivo de solo lectura se deja borrar, pero lo de dentro de una carpeta así no.
pub(super) fn unlock(path: &Path, meta: &Metadata) -> io::Result<()> {
    const OWNER: u32 = 0o700;
    if !meta.is_dir() || meta.mode() & OWNER == OWNER {
        return Ok(());
    }
    fs::set_permissions(path, Permissions::from_mode(meta.mode() | OWNER))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::safe_fs::test_util::{link, precious_dir, TempDir};
    use crate::core::safe_fs::{delete_owned, BACKUP_SUFFIX};

    fn read(path: PathBuf) -> String {
        fs::read_to_string(path).unwrap()
    }

    #[test]
    fn what_is_thrown_can_be_found_and_put_back() {
        let tmp = TempDir::new();
        let bin = tmp.path().join("casa/Trash");
        let place = tmp.path().join("mis cosas ñ");
        for (n, name) in [(1, "App.pathshift-bak"), (2, "App.pathshift-bak.2")] {
            fs::create_dir_all(place.join("App.pathshift-bak")).unwrap();
            fs::write(place.join("App.pathshift-bak/dato.txt"), n.to_string()).unwrap();
            throw(&place.join("App.pathshift-bak"), Some(&bin), None).unwrap();
            assert!(!place.join("App.pathshift-bak").exists());
            assert_eq!(read(bin.join("files").join(name).join("dato.txt")), n.to_string(), "no se pisa lo de antes");
            let card = read(bin.join("info").join(format!("{name}.trashinfo")));
            let from = format!("{}/mis%20cosas%20%C3%B1/App.pathshift-bak", encoded(tmp.path()));
            assert!(card.starts_with(&format!("[Trash Info]\nPath={from}\nDeletionDate=2")), "{card}");
        }
        assert_eq!(fs::metadata(&bin).unwrap().mode() & 0o777, 0o700, "nadie más mira la Papelera");
    }

    #[test]
    fn another_drive_has_its_own_trash() {
        let (tmp, other) = (TempDir::new(), TempDir::on_another_drive());
        let (dir, file) = precious_dir(other.path());
        let own = other.path().join(format!(".Trash-{}", geteuid().as_raw()));
        // Una que lleva a otro sitio no se usa, y no se pierde nada.
        link(tmp.path(), &own).unwrap();
        assert!(throw(&dir, Some(&tmp.path().join("Trash")), Some(other.path())).is_err());
        assert!(file.exists() && fs::read_dir(tmp.path()).unwrap().next().is_none());
        fs::rename(&own, other.path().join("aparte")).unwrap();
        throw(&dir, Some(&tmp.path().join("Trash")), Some(other.path())).unwrap();
        assert_eq!(read(own.join("files/datos-reales/importante.txt")), "no me borres");
        assert!(read(own.join("info/datos-reales.trashinfo")).contains("\nPath=datos-reales\n"), "la ruta, desde ese disco");
        assert!(!dir.exists() && throw(&other.path().join("x"), None, None).is_err());
    }

    #[test]
    fn a_failure_leaves_the_folder_and_no_trace() {
        let tmp = TempDir::new();
        let (dir, file) = precious_dir(tmp.path());
        let bin = tmp.path().join("Trash");
        fs::create_dir_all(bin.join("info")).unwrap();
        fs::create_dir(bin.join("files")).unwrap();
        if geteuid().is_root() {
            return; // al administrador se le deja todo
        }
        fs::set_permissions(bin.join("files"), Permissions::from_mode(0o500)).unwrap();
        assert!(throw(&dir, Some(&bin), None).is_err());
        assert!(file.exists() && fs::read_dir(bin.join("info")).unwrap().next().is_none());
    }

    /// Como las que deja Go: no dejan borrar lo de dentro.
    #[test]
    fn folders_that_cannot_be_written_are_removed_too() {
        let tmp = TempDir::new();
        let (dir, _) = precious_dir(tmp.path());
        let bak = tmp.path().join(format!("App{BACKUP_SUFFIX}"));
        fs::create_dir(&bak).unwrap();
        fs::rename(&dir, bak.join("datos")).unwrap();
        for dir in [bak.join("datos"), bak.clone()] {
            fs::set_permissions(dir, Permissions::from_mode(0o500)).unwrap();
        }
        delete_owned(&bak).unwrap();
        assert!(!bak.exists());
    }
}
