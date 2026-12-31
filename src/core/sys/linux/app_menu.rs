//! PathShift en el menú de aplicaciones, con su icono: un archivo `.desktop` en la carpeta del usuario. Con Wayland, de ahí
//! sale también el icono de la ventana y el de la barra de tareas.
//!
//! Solo para el usuario actual y solo si lo activa en Configuración.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use super::places::data_home;
use crate::core::{durable, safe_fs};
use crate::tr;

/// Se llama como la ventana (`app_id`): así sabe el escritorio que son lo mismo.
const ENTRY: &str = "applications/pathshift.desktop";
const ICON: &str = "icons/hicolor/256x256/apps/pathshift.png";
/// Lo que solo está en la entrada que pone PathShift.
const OURS: &str = "X-PathShift-Entry=true";

pub fn is_on() -> bool {
    data_home().is_some_and(|home| is_ours(&home.join(ENTRY)))
}

pub fn turn_on() -> io::Result<()> {
    put(&data_home().ok_or(io::ErrorKind::NotFound)?, &program()?)
}

pub fn turn_off() -> io::Result<()> {
    data_home().map_or(Ok(()), |home| take_out(&home))
}

/// Si está puesta, la pone al día: el programa pudo cambiar de carpeta.
pub fn refresh() {
    let Some(home) = data_home().filter(|h| is_ours(&h.join(ENTRY))) else { return };
    let Ok(program) = program() else { return };
    let same = entry(&program, &home.join(ICON)).is_ok_and(|new| fs::read_to_string(home.join(ENTRY)).is_ok_and(|old| old == new));
    if !same {
        let _ = put(&home, &program);
    }
}

fn is_ours(entry: &Path) -> bool {
    fs::read_to_string(entry).is_ok_and(|text| text.lines().any(|l| l == OURS))
}

fn put(home: &Path, program: &Path) -> io::Result<()> {
    let (place, icon) = (home.join(ENTRY), home.join(ICON));
    if fs::symlink_metadata(&place).is_ok() && !is_ours(&place) {
        return Err(io::Error::other(tr!("ya hay otro {}, que no puso PathShift", "there is already another {}, not made by PathShift", place.display())));
    }
    let text = entry(program, &icon)?;
    let done = durable::save(&icon, include_bytes!("../../../../assets/icon.png")).and_then(|()| durable::save(&place, text.as_bytes()));
    if done.is_err() {
        // Mejor nada que una entrada a medias.
        let _ = take_out(home);
    }
    done
}

fn take_out(home: &Path) -> io::Result<()> {
    let (place, icon) = (home.join(ENTRY), home.join(ICON));
    if is_ours(&place) {
        safe_fs::remove_menu_file(&place).map_err(io::Error::other)?;
    } else if fs::symlink_metadata(&place).is_ok() {
        // La de otro usa su icono.
        return Ok(());
    }
    if icon.is_file() {
        safe_fs::remove_menu_file(&icon).map_err(io::Error::other)?;
    }
    Ok(())
}

/// Lo que se abre al pulsar. En una AppImage es el archivo entero: lo de dentro solo existe mientras está abierta.
fn program() -> io::Result<PathBuf> {
    let var = |name| std::env::var_os(name).map(PathBuf::from);
    let program = whole(std::env::current_exe()?, var("APPDIR"), var("APPIMAGE"));
    // Si se cambió por otra versión con esta abierta, Linux ya no sabe dónde está.
    if program.is_file() { Ok(program) } else { Err(io::ErrorKind::NotFound.into()) }
}

/// Otra AppImage que abriera PathShift también deja esas dos: solo valen si estamos dentro.
fn whole(exe: PathBuf, inside: Option<PathBuf>, image: Option<PathBuf>) -> PathBuf {
    image.filter(|_| inside.is_some_and(|dir| exe.starts_with(dir))).unwrap_or(exe)
}

/// El archivo entero. Lleva los dos idiomas: el escritorio elige el suyo.
fn entry(program: &Path, icon: &Path) -> io::Result<String> {
    let odd = || io::Error::other(tr!("la ruta de PathShift tiene letras que el menú no admite: {}", "the PathShift path has characters the menu does not take: {}", program.display()));
    let text = |p: &Path| p.to_str().filter(|s| !s.contains(char::is_control)).map(str::to_owned);
    let (program, icon) = text(program).zip(text(icon)).ok_or_else(odd)?;
    Ok(format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Version=1.0\n\
         Name=PathShift\n\
         GenericName=Folder mover\n\
         GenericName[es]=Mover carpetas\n\
         Comment=Moves folders to another drive and leaves a link in their place\n\
         Comment[es]=Mueve carpetas a otro disco y deja un enlace en su lugar\n\
         Exec={}\n\
         Icon={}\n\
         Terminal=false\n\
         Categories=Utility;FileTools;\n\
         Keywords=folder;link;symlink;drive;space;\n\
         Keywords[es]=carpeta;enlace;symlink;disco;espacio;\n\
         StartupWMClass=pathshift\n\
         {OURS}\n",
        quoted(&program),
        icon.replace('\\', r"\\"),
    ))
}

/// Una ruta como la pide `Exec`: entre comillas, con `%` doble y las letras especiales protegidas dos veces, una por ser una
/// orden y otra por estar en un archivo `.desktop`.
fn quoted(path: &str) -> String {
    let letter = |c| match c {
        '%' => "%%".to_owned(),
        '\\' => r"\\\\".to_owned(),
        '"' | '`' | '$' => format!(r"\\{c}"),
        _ => c.to_string(),
    };
    format!("\"{}\"", path.chars().map(letter).collect::<String>())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::safe_fs::test_util::TempDir;

    fn line(home: &Path, name: &str) -> String {
        let text = fs::read_to_string(home.join(ENTRY)).unwrap();
        text.lines().find_map(|l| l.strip_prefix(&format!("{name}="))).unwrap().to_owned()
    }

    #[test]
    fn it_is_put_moved_and_taken_out() {
        let tmp = TempDir::new();
        let home = tmp.path();
        put(home, Path::new("/home/ana/Mis cosas/pathshift")).unwrap();
        assert!(is_ours(&home.join(ENTRY)) && home.join(ICON).is_file());
        assert_eq!(line(home, "Exec"), r#""/home/ana/Mis cosas/pathshift""#);
        assert_eq!(line(home, "Icon"), home.join(ICON).to_str().unwrap().replace('\\', r"\\"));
        // Ya está: solo cambia de programa.
        put(home, Path::new("/opt/pathshift")).unwrap();
        assert_eq!(line(home, "Exec"), r#""/opt/pathshift""#);
        take_out(home).unwrap();
        assert!(!home.join(ENTRY).exists() && !home.join(ICON).exists());
        take_out(home).unwrap();
    }

    #[test]
    fn someone_elses_entry_is_left_alone() {
        let tmp = TempDir::new();
        let place = tmp.path().join(ENTRY);
        fs::create_dir_all(place.parent().unwrap()).unwrap();
        fs::write(&place, "[Desktop Entry]\nName=PathShift\n").unwrap();
        assert!(!is_ours(&place) && put(tmp.path(), Path::new("/opt/pathshift")).is_err());
        take_out(tmp.path()).unwrap();
        assert_eq!(fs::read_to_string(&place).unwrap(), "[Desktop Entry]\nName=PathShift\n");
        assert!(!tmp.path().join(ICON).exists());
    }

    #[test]
    fn odd_letters_in_the_path_are_protected() {
        assert_eq!(quoted(r#"/a b/100%/$x`"y\z"#), r#""/a b/100%%/\\$x\\`\\"y\\\\z""#);
        assert!(entry(Path::new("/a\nExec=otra"), Path::new("/i.png")).is_err());
    }

    #[test]
    fn an_appimage_is_opened_whole() {
        let (exe, image) = (PathBuf::from("/tmp/.mount_x/usr/bin/pathshift"), PathBuf::from("/home/ana/PathShift.AppImage"));
        assert_eq!(whole(exe.clone(), Some("/tmp/.mount_x".into()), Some(image.clone())), image);
        assert_eq!(whole(exe.clone(), Some("/tmp/.mount_otra".into()), Some(image.clone())), exe);
        assert_eq!(whole(exe.clone(), None, None), exe);
    }
}
