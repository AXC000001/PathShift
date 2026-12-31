//! El gestor de archivos.

use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

use zbus::blocking::{connection::Builder, Connection};

use crate::core::sys::paths::file_uri;

/// Cómo se llama, para el escritorio, el gestor de archivos que se use: Dolphin, Archivos, Thunar…
const MANAGER: &str = "org.freedesktop.FileManager1";
/// Lo que se espera a que conteste. Si no estaba abierto, primero tiene que arrancar.
const PATIENCE: Duration = Duration::from_secs(10);

/// Abre el gestor de archivos con `path` seleccionado (se ve el propio enlace, dentro de su carpeta). No espera a que termine.
pub fn show(path: &Path) {
    let path = path.to_path_buf();
    std::thread::spawn(move || {
        let desktop = Builder::session().and_then(|b| b.method_timeout(PATIENCE).build());
        if desktop.and_then(|d| select(&d, &path)).is_err() {
            open_folder(&path);
        }
    });
}

/// Falla si el escritorio no tiene un gestor de archivos que sepa hacerlo.
fn select(desktop: &Connection, path: &Path) -> zbus::Result<()> {
    desktop.call_method(Some(MANAGER), "/org/freedesktop/FileManager1", Some(MANAGER), "ShowItems", &([file_uri(path)].as_slice(), "")).map(drop)
}

/// Al menos, la carpeta donde está.
fn open_folder(path: &Path) {
    let _ = Command::new("xdg-open").arg(path.parent().unwrap_or(path)).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{TcpListener, TcpStream};
    use std::sync::mpsc;

    /// Un gestor de archivos de mentira: apunta lo que se le pide.
    struct Manager(mpsc::SyncSender<(Vec<String>, String)>);

    #[zbus::interface(name = "org.freedesktop.FileManager1")]
    impl Manager {
        fn show_items(&self, uris: Vec<String>, startup_id: String) {
            self.0.send((uris, startup_id)).unwrap();
        }
    }

    /// Los dos hablan directamente, sin escritorio de por medio.
    fn desktop(with: impl FnOnce(Builder<'static>) -> Builder<'static> + Send + 'static) -> (Connection, Connection) {
        let door = TcpListener::bind("127.0.0.1:0").unwrap();
        let ours = TcpStream::connect(door.local_addr().unwrap()).unwrap();
        let theirs = door.accept().unwrap().0;
        let other = std::thread::spawn(move || with(Builder::async_io_tcp_stream(theirs).server(zbus::Guid::generate()).unwrap().p2p()).build().unwrap());
        (Builder::async_io_tcp_stream(ours).p2p().method_timeout(Duration::from_secs(5)).build().unwrap(), other.join().unwrap())
    }

    #[test]
    fn the_file_manager_is_told_what_to_select() {
        let (tx, asked) = mpsc::sync_channel(1);
        let (desktop, _manager) = desktop(|b| b.serve_at("/org/freedesktop/FileManager1", Manager(tx)).unwrap());
        select(&desktop, Path::new("/home/ana/Mis cosas/100% ñ")).unwrap();
        assert_eq!(asked.recv().unwrap(), (vec!["file:///home/ana/Mis%20cosas/100%25%20%C3%B1".to_owned()], String::new()));
    }

    /// Entonces se abre la carpeta, sin seleccionar nada.
    #[test]
    fn without_a_file_manager_it_says_so() {
        let (tx, asked) = mpsc::sync_channel(1);
        let (desktop, _other) = desktop(|b| b.serve_at("/otra/cosa", Manager(tx)).unwrap());
        assert!(select(&desktop, Path::new("/home/ana")).is_err() && asked.try_recv().is_err());
    }
}
