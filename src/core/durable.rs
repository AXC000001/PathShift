//! Que lo escrito aguante un apagón, y paciencia con quien tiene un archivo abierto un instante
//! (el antivirus o el indexador, justo después de copiar).

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::os::windows::io::AsRawHandle;
use std::path::Path;
use std::time::{Duration, Instant};

use walkdir::WalkDir;
use windows_sys::Wdk::Storage::FileSystem::NtFlushBuffersFileEx;
use windows_sys::Win32::System::IO::IO_STATUS_BLOCK;

use super::preflight::{strip_verbatim, verbatim};
use crate::tr;

/// Lo recién copiado: nadie más lo usa, así que si está ocupado es de paso.
pub const FRESH: Duration = Duration::from_secs(8);
/// Las carpetas del usuario: puede tenerlas abiertas un programa, y eso hay que decirlo pronto.
pub const SHORT: Duration = Duration::from_secs(2);

/// Escribe y no vuelve hasta que está en el disco, no solo en la memoria de Windows.
pub fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = File::create(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

/// Escritura atómica: archivo temporal + renombrar encima. Tras un apagón queda lo de antes o lo
/// nuevo, nunca un archivo vacío.
pub fn save(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("json.tmp");
    write(&tmp, bytes)?;
    rename(&tmp, path, SHORT)
}

/// Renombra; si está ocupado o Windows no deja, lo intenta otra vez durante `patience`.
pub fn rename(from: &Path, to: &Path, patience: Duration) -> io::Result<()> {
    let limit = Instant::now() + patience;
    loop {
        match fs::rename(from, to) {
            // ERROR_ACCESS_DENIED, ERROR_SHARING_VIOLATION y ERROR_LOCK_VIOLATION. Una carpeta que ya
            // está ahí no se va a ir.
            Err(e) if matches!(e.raw_os_error(), Some(5 | 32 | 33)) && Instant::now() < limit && !to.is_dir() => {
                std::thread::sleep(Duration::from_millis(100));
            }
            done => return done,
        }
    }
}

/// Lleva al disco lo que quede en memoria de una carpeta. Se llama antes de quitar la otra copia.
/// Lo que no se puede abrir (de solo lectura o en uso) se salta; un fallo del disco, no.
pub fn flush_tree(root: &Path) -> io::Result<()> {
    let mut last = None;
    for entry in WalkDir::new(verbatim(root)).follow_links(false) {
        let entry = entry.map_err(io::Error::from)?;
        if !entry.file_type().is_file() {
            continue;
        }
        let Ok(file) = OpenOptions::new().write(true).open(entry.path()) else { continue };
        flush(&file).map_err(|e| failed(entry.path(), &e))?;
        last = Some((file, entry.into_path()));
    }
    // Uno a uno solo se vacía la memoria de Windows; la del propio disco, una vez al final.
    last.map_or(Ok(()), |(file, path)| sync(&file).map_err(|e| failed(&path, &e)))
}

fn failed(path: &Path, e: &io::Error) -> io::Error {
    io::Error::other(tr!("el disco no terminó de guardar {}: {e}", "the drive did not finish saving {}: {e}", strip_verbatim(path).display()))
}

fn flush(file: &File) -> io::Result<()> {
    const FLUSH_FLAGS_NO_SYNC: u32 = 2;
    // SAFETY: estructura de solo datos, válida a ceros.
    let mut status: IO_STATUS_BLOCK = unsafe { std::mem::zeroed() };
    // SAFETY: el archivo sigue abierto durante la llamada, que no lleva parámetros.
    let code = unsafe { NtFlushBuffersFileEx(file.as_raw_handle().cast(), FLUSH_FLAGS_NO_SYNC, std::ptr::null(), 0, &mut status) };
    // Los discos que no son NTFS pueden no admitirlo: ahí, lo normal.
    if code >= 0 { Ok(()) } else { sync(file) }
}

fn sync(file: &File) -> io::Result<()> {
    match file.sync_all() {
        // ERROR_INVALID_FUNCTION y ERROR_NOT_SUPPORTED: ese disco no sabe hacerlo.
        Err(e) if matches!(e.raw_os_error(), Some(1 | 50)) => Ok(()),
        done => done,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::safe_fs::test_util::TempDir;
    use std::os::windows::fs::OpenOptionsExt;

    #[test]
    fn a_save_replaces_the_file_and_leaves_nothing_behind() {
        let tmp = TempDir::new();
        let path = tmp.path().join("nueva").join("journal.json");
        save(&path, b"uno").unwrap();
        save(&path, b"dos").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"dos");
        assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
    }

    #[test]
    fn a_rename_waits_for_who_has_it_for_a_moment_but_not_forever() {
        let tmp = TempDir::new();
        let (dir, to) = (tmp.path().join("copia"), tmp.path().join("final"));
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("a.txt"), "a").unwrap();
        // Como el antivirus: sin compartir, y lo suelta solo.
        let open = || OpenOptions::new().read(true).share_mode(0).open(dir.join("a.txt")).unwrap();
        let held = open();
        assert!(rename(&dir, &to, Duration::from_millis(150)).is_err());
        let thread = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            drop(held);
        });
        rename(&dir, &to, Duration::from_secs(20)).unwrap();
        thread.join().unwrap();
        assert!(to.join("a.txt").is_file() && !dir.exists());
        // Si el sitio está ocupado, no se espera.
        fs::create_dir(&dir).unwrap();
        let start = Instant::now();
        assert!(rename(&dir, &to, Duration::from_secs(20)).is_err());
        assert!(start.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn flushing_changes_nothing_and_skips_what_it_cannot_open() {
        let tmp = TempDir::new();
        let dir = tmp.path().join("datos");
        fs::create_dir_all(dir.join("dentro")).unwrap();
        for f in ["a.txt", r"dentro\b.txt", "lectura.txt"] {
            fs::write(dir.join(f), f).unwrap();
        }
        let read_only = |on: bool| {
            let mut p = fs::metadata(dir.join("lectura.txt")).unwrap().permissions();
            p.set_readonly(on);
            fs::set_permissions(dir.join("lectura.txt"), p).unwrap();
        };
        read_only(true);
        let when = || fs::metadata(dir.join("a.txt")).unwrap().modified().unwrap();
        let before = when();
        flush_tree(&dir).unwrap();
        assert_eq!((when(), fs::read(dir.join("a.txt")).unwrap()), (before, b"a.txt".to_vec()));
        read_only(false);
        flush_tree(&tmp.path().join("vacía")).unwrap_err();
    }
}
