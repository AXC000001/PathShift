//! Copiar con todo lo que lleva cada cosa: contenido, huecos, dueño, etiquetas, permisos, fechas y nombres dobles. Lo
//! que el disco de destino no sabe guardar se deja pasar (la revisión previa ya avisó); un fallo al escribir, nunca.

use std::collections::HashMap;
use std::fs::{self, DirBuilder, File, Metadata, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use rustix::fs::{
    chmodat, fchmod, fchown, fgetxattr, flistxattr, fsetxattr, futimens, linkat, mknodat, syncfs, AtFlags, FileType, Gid, Mode, OFlags, Timespec, Timestamps, Uid,
    XattrFlags, CWD,
};
use rustix::io::Errno;

use super::files::flush_tree;
use crate::core::copier::Cancel;

/// De cuánto en cuánto se lee.
const PIECE: usize = 1 << 20;
/// El hueco más pequeño que se busca.
const HOLE: usize = 1 << 16;
/// Cada cuánto se lleva al disco lo copiado. Linux lo guarda en memoria y dice que ya está: el avance mentiría, y al
/// final habría que esperar de golpe por varios GB sin poder cancelar.
const FLUSH_EVERY: u64 = 512 << 20;

/// La copia de una carpeta, en marcha.
pub struct Copying {
    top: PathBuf,
    buffer: Vec<u8>,
    /// Los archivos con más de un nombre (enlaces duros), y dónde quedó su copia: los demás nombres van a esa misma.
    twins: HashMap<(u64, u64), PathBuf>,
    /// Las carpetas creadas y de cuál son. Sus permisos y fechas van al final: una de solo lectura no dejaría llenarla.
    folders: Vec<(PathBuf, PathBuf)>,
    /// Lo escrito desde la última vez que se llevó al disco.
    waiting: u64,
}

impl Copying {
    /// Empieza a copiar `from` en `to`, que no debe existir.
    pub fn start(from: &Path, to: &Path) -> io::Result<Self> {
        let mut new = Self { top: to.to_path_buf(), buffer: vec![0; PIECE], twins: HashMap::new(), folders: Vec::new(), waiting: 0 };
        new.folder(from, to)?;
        Ok(new)
    }

    /// Mientras se llena, solo la puede abrir su dueño.
    pub fn folder(&mut self, from: &Path, to: &Path) -> io::Result<()> {
        DirBuilder::new().mode(0o700).create(to)?;
        self.folders.push((from.to_path_buf(), to.to_path_buf()));
        Ok(())
    }

    /// Copia un archivo y dice cuánto ocupa. Si se corta, el trozo lo quita quien llama.
    pub fn file(&mut self, from: &Path, to: &Path, copied_bytes: &AtomicU64, cancel: &Cancel) -> io::Result<u64> {
        let meta = fs::symlink_metadata(from)?;
        let kind = FileType::from_raw_mode(meta.mode());
        if kind != FileType::RegularFile {
            // Por donde se hablan los programas: no llevan nada dentro, y abrirlos esperaría para siempre.
            mknodat(CWD, to, kind, Mode::RUSR | Mode::WUSR, meta.rdev())?;
            tolerate(chmodat(CWD, to, Mode::from_raw_mode(meta.mode() & 0o777), AtFlags::empty()))?;
            return Ok(0);
        }
        let id = (meta.dev(), meta.ino());
        if let Some(first) = self.twins.get(&id) {
            // Si ese disco no admite dos nombres, va otra copia.
            if linkat(CWD, first, CWD, to, AtFlags::empty()).is_ok() {
                copied_bytes.fetch_add(meta.len(), Ordering::Relaxed);
                return Ok(meta.len());
            }
        }
        let source = open(from, OFlags::NONBLOCK)?;
        let target = OpenOptions::new().write(true).create_new(true).mode(0o600).open(to)?;
        let size = self.pour(&source, &target, meta.blocks() * 512 < meta.len(), copied_bytes, cancel)?;
        dress(&source, &target, &meta)?;
        if meta.nlink() > 1 {
            self.twins.insert(id, to.to_path_buf());
        }
        Ok(size)
    }

    /// Copia el contenido y dice cuánto había. `holes`: mide más de lo que ocupa (discos virtuales, descargas a medias),
    /// y escribir sus huecos podría llenar el disco. Se leen igual, que es la única forma de saber que están vacíos.
    fn pour(&mut self, mut source: &File, mut target: &File, holes: bool, copied_bytes: &AtomicU64, cancel: &Cancel) -> io::Result<u64> {
        let mut done = 0;
        loop {
            cancel.check()?;
            let n = match source.read(&mut self.buffer) {
                Ok(0) => break,
                Ok(n) => n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            };
            for part in self.buffer[..n].chunks(if holes { HOLE } else { PIECE }) {
                if holes && empty(part) {
                    target.seek(SeekFrom::Current(part.len() as i64))?;
                } else {
                    target.write_all(part)?;
                    self.waiting += part.len() as u64;
                }
            }
            done += n as u64;
            copied_bytes.fetch_add(n as u64, Ordering::Relaxed);
            if self.waiting >= FLUSH_EVERY {
                syncfs(target)?;
                self.waiting = 0;
            }
        }
        if holes {
            target.set_len(done)?;
        }
        Ok(done)
    }

    /// Permisos y fechas de las carpetas, las de más adentro primero, y todo al disco: hasta que no está ahí, el
    /// original no se toca.
    pub fn finish(self) -> io::Result<()> {
        for (from, to) in self.folders.iter().rev() {
            let source = match open(from, OFlags::DIRECTORY) {
                // La borró un programa mientras tanto: se queda la copia.
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                opened => opened?,
            };
            dress(&source, &open(to, OFlags::DIRECTORY)?, &source.metadata()?)?;
        }
        flush_tree(&self.top)
    }
}

/// Abre para leer. Si justo ahora lo cambiaran por un enlace o por algo que hace esperar, ni se sigue ni se espera.
fn open(path: &Path, how: OFlags) -> io::Result<File> {
    OpenOptions::new().read(true).custom_flags((how | OFlags::NOFOLLOW).bits() as i32).open(path)
}

/// ¿Son todo ceros? Comparado consigo mismo una posición más allá, que es lo más rápido.
fn empty(part: &[u8]) -> bool {
    part.first() == Some(&0) && part[1..] == part[..part.len() - 1]
}

/// Da por bueno lo que el disco de destino no sabe guardar. Lo acabamos de crear nosotros: que no deje no es falta de
/// permiso, es que su formato no lo tiene.
fn tolerate(done: Result<(), Errno>) -> io::Result<()> {
    match done {
        Err(Errno::PERM | Errno::NOTSUP | Errno::NOSYS | Errno::INVAL) => Ok(()),
        done => done.map_err(Into::into),
    }
}

/// Le pone a `target` lo que no es contenido. En este orden: cambiar el dueño quita permisos, un archivo de solo lectura
/// no admite etiquetas, y todo ello cambia la fecha.
fn dress(source: &File, target: &File, like: &Metadata) -> io::Result<()> {
    let mut mode = like.mode() & 0o7777;
    let now = target.metadata()?;
    if (now.uid(), now.gid()) != (like.uid(), like.gid()) {
        let group = Some(Gid::from_raw(like.gid()));
        if fchown(target, Some(Uid::from_raw(like.uid())), group).is_err() {
            // Sin ser administrador solo se puede poner el grupo, y si es uno de los nuestros.
            let _ = fchown(target, None, group);
            // «Ejecutar como su dueño» sería ejecutar como otro.
            mode &= 0o1777;
        }
    }
    labels(source, target)?;
    tolerate(fchmod(target, Mode::from_raw_mode(mode)))?;
    let time = |tv_sec, tv_nsec| Timespec { tv_sec, tv_nsec };
    tolerate(futimens(target, &Timestamps { last_access: time(like.atime(), like.atime_nsec()), last_modification: time(like.mtime(), like.mtime_nsec()) }))
}

/// Las etiquetas que cuelgan de un archivo (atributos extendidos): las de los programas y los permisos por usuario. Las
/// demás son del sistema, que pone las suyas.
fn labels(source: &File, target: &File) -> io::Result<()> {
    let names = match whole(|buffer| flistxattr(source, buffer)) {
        Err(Errno::NOTSUP | Errno::NOSYS) => return Ok(()),
        names => names?,
    };
    for name in names.split(|b| *b == 0) {
        if name.starts_with(b"user.") || name.starts_with(b"system.posix_acl_") || name == b"security.capability" {
            match whole(|buffer| fgetxattr(source, name, buffer)) {
                Ok(value) => tolerate(fsetxattr(target, name, &value, XattrFlags::empty()))?,
                // La quitaron justo ahora.
                Err(Errno::NODATA) => {}
                Err(e) => return Err(e.into()),
            }
        }
    }
    Ok(())
}

/// Lee algo que no se sabe cuánto mide: si no cabe, con más sitio.
fn whole(read: impl Fn(&mut [u8]) -> Result<usize, Errno>) -> Result<Vec<u8>, Errno> {
    let mut buffer = vec![0; 1 << 10];
    loop {
        match read(&mut buffer) {
            Err(Errno::RANGE) if buffer.len() < 1 << 20 => buffer.resize(buffer.len() * 4, 0),
            done => {
                buffer.truncate(done?);
                return Ok(buffer);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::copier::copy_tree;
    use crate::core::safe_fs::test_util::TempDir;
    use std::os::unix::fs::{FileExt, PermissionsExt};

    /// Una carpeta con de todo, y su copia. Devuelve también lo que contó el avance.
    fn copied(fill: impl Fn(&Path)) -> (TempDir, PathBuf, PathBuf, u64) {
        let tmp = TempDir::new();
        let (from, to) = (tmp.path().join("de"), tmp.path().join("a"));
        fs::create_dir(&from).unwrap();
        fill(&from);
        let bytes = AtomicU64::new(0);
        copy_tree(&from, &to, &bytes, &Cancel::default()).unwrap();
        (tmp, from, to, bytes.into_inner())
    }

    fn set_mode(path: &Path, mode: u32) {
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
    }

    #[test]
    fn permissions_and_dates_go_with_the_copy() {
        let old = std::time::UNIX_EPOCH + std::time::Duration::new(1_000_000_000, 123_456_789);
        let (_tmp, from, to, _) = copied(|dir| {
            fs::create_dir_all(dir.join("cerrada/dentro")).unwrap();
            for (name, mode) in [("privado", 0o600), ("programa", 0o755), ("lectura", 0o444), ("cerrada/dentro/x", 0o640)] {
                fs::write(dir.join(name), name).unwrap();
                File::open(dir.join(name)).unwrap().set_modified(old).unwrap();
                set_mode(&dir.join(name), mode);
            }
            File::open(dir.join("cerrada/dentro")).unwrap().set_modified(old).unwrap();
            // De solo lectura, como las que deja Go: hay que llenarlas antes de cerrarlas.
            set_mode(&dir.join("cerrada/dentro"), 0o555);
            set_mode(&dir.join("cerrada"), 0o500);
            set_mode(dir, 0o710);
        });
        for name in ["", "privado", "programa", "lectura", "cerrada", "cerrada/dentro", "cerrada/dentro/x"] {
            let look = |root: &Path| fs::metadata(root.join(name)).map(|m| (m.mode(), m.modified().unwrap())).unwrap();
            assert_eq!(look(&from), look(&to), "{name}");
        }
        assert_eq!(fs::read(to.join("cerrada/dentro/x")).unwrap(), b"cerrada/dentro/x");
    }

    #[test]
    fn labels_go_with_the_copy_if_the_drive_takes_them() {
        let (_tmp, from, to, _) = copied(|dir| {
            fs::write(dir.join("x"), "x").unwrap();
            for path in [dir.to_path_buf(), dir.join("x")] {
                let _ = fsetxattr(File::open(path).unwrap(), "user.pathshift", &[7; 3000], XattrFlags::empty());
            }
            set_mode(&dir.join("x"), 0o400);
        });
        for name in ["", "x"] {
            let read = |root: &Path| whole(|b| fgetxattr(File::open(root.join(name)).unwrap(), "user.pathshift", b)).ok();
            assert_eq!(read(&from), read(&to));
        }
    }

    #[test]
    fn two_names_of_one_file_stay_together() {
        let (_tmp, _, to, bytes) = copied(|dir| {
            fs::write(dir.join("uno"), "mismo").unwrap();
            fs::create_dir(dir.join("sub")).unwrap();
            fs::hard_link(dir.join("uno"), dir.join("sub/dos")).unwrap();
        });
        let number = |name: &str| fs::metadata(to.join(name)).unwrap().ino();
        assert_eq!((number("uno"), bytes), (number("sub/dos"), 10));
        assert_eq!(fs::read(to.join("sub/dos")).unwrap(), b"mismo");
    }

    #[test]
    fn holes_are_not_filled() {
        const SIZE: u64 = 64 << 20;
        let (_tmp, from, to, bytes) = copied(|dir| {
            let file = File::create(dir.join("disco")).unwrap();
            file.write_all_at(b"principio", 0).unwrap();
            file.write_all_at(b"medio", SIZE / 2 + 5).unwrap();
            file.set_len(SIZE).unwrap();
            File::create(dir.join("vacío")).unwrap().set_len(SIZE).unwrap();
        });
        for name in ["disco", "vacío"] {
            let meta = fs::metadata(to.join(name)).unwrap();
            assert_eq!(meta.len(), SIZE);
            assert!(meta.blocks() * 512 < SIZE / 4, "{name}: {}", meta.blocks());
            assert!(fs::read(from.join(name)).unwrap() == fs::read(to.join(name)).unwrap(), "{name}");
        }
        assert_eq!(bytes, 2 * SIZE, "el avance cuenta también los huecos");
        assert!(empty(&[0; 9]) && empty(&[0]) && !empty(&[0, 0, 1]) && !empty(&[1, 0, 0]) && !empty(&[]));
    }

    /// Un «tubo» no se abre (esperaría para siempre) y sigue siendo un tubo.
    #[test]
    fn what_programs_talk_through_is_made_again() {
        let (_tmp, _, to, _) = copied(|dir| {
            mknodat(CWD, dir.join("tubo"), FileType::Fifo, Mode::RUSR | Mode::WUSR, 0).unwrap();
            drop(std::os::unix::net::UnixListener::bind(dir.join("enchufe")).unwrap());
        });
        let kind = |name: &str| FileType::from_raw_mode(fs::symlink_metadata(to.join(name)).unwrap().mode());
        assert_eq!((kind("tubo"), kind("enchufe")), (FileType::Fifo, FileType::Socket));
    }

    #[test]
    fn it_works_between_two_drives() {
        let (tmp, other) = (TempDir::new(), TempDir::on_another_drive());
        let from = tmp.path().join("de");
        fs::create_dir(&from).unwrap();
        fs::write(from.join("x"), vec![9; 3 * PIECE + 7]).unwrap();
        copy_tree(&from, &other.path().join("a"), &AtomicU64::new(0), &Cancel::default()).unwrap();
        assert!(fs::read(other.path().join("a/x")).unwrap() == vec![9; 3 * PIECE + 7]);
    }
}
