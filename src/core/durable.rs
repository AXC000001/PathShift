//! Que lo escrito aguante un apagón, y paciencia con quien tiene un archivo abierto un instante
//! (el antivirus o el indexador, justo después de copiar).

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::Path;
use std::time::{Duration, Instant};

use super::cause::Cause;
use super::preflight::strip_verbatim;
pub use super::sys::files::flush_tree;
use super::sys::files::{rename_new, sync_dir};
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
    patiently(SHORT, || fs::rename(&tmp, path), || !path.is_dir())?;
    path.parent().map_or(Ok(()), sync_dir)
}

/// Renombra una carpeta sin pisar nada; si está ocupada o el sistema no deja, lo intenta otra vez durante `patience`.
pub fn rename(from: &Path, to: &Path, patience: Duration) -> io::Result<()> {
    // Una carpeta que ya está ahí no se va a ir.
    patiently(patience, || rename_new(from, to), || !to.is_dir())?;
    for dir in [from, to].into_iter().filter_map(Path::parent) {
        // El nombre ya cambió: decir que falló sería mentir. Tras un apagón se mira cómo está el disco.
        let _ = sync_dir(dir);
    }
    Ok(())
}

/// Lo intenta hasta que salga, mientras lo que falle pueda ser cosa de un momento.
fn patiently(patience: Duration, rename: impl Fn() -> io::Result<()>, may_pass: impl Fn() -> bool) -> io::Result<()> {
    let limit = Instant::now() + patience;
    loop {
        match rename() {
            Err(e) if matches!(Cause::of(&e), Some(Cause::Denied | Cause::InUse)) && Instant::now() < limit && may_pass() => {
                std::thread::sleep(Duration::from_millis(100));
            }
            done => return done,
        }
    }
}

/// Un fallo del disco al guardar `path`.
pub(crate) fn failed(path: &Path, e: &io::Error) -> io::Error {
    io::Error::other(tr!("el disco no terminó de guardar {}: {e}", "the drive did not finish saving {}: {e}", strip_verbatim(path).display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::OpenOptions;
    use crate::core::safe_fs::test_util::TempDir;
    use crate::core::sys::files::open_alone;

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
    #[cfg_attr(not(windows), ignore = "comprueba cosas de Windows")]
    fn a_rename_waits_for_who_has_it_for_a_moment_but_not_forever() {
        let tmp = TempDir::new();
        let (dir, to) = (tmp.path().join("copia"), tmp.path().join("final"));
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("a.txt"), "a").unwrap();
        // Como el antivirus: sin compartir, y lo suelta solo.
        let open = || open_alone(OpenOptions::new().read(true), &dir.join("a.txt")).unwrap();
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
