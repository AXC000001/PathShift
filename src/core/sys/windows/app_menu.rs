//! PathShift en el menú Inicio: un acceso directo en la carpeta del usuario.
//!
//! Solo para el usuario actual y solo si lo activa en Configuración.

use std::ffi::{c_void, OsString};
use std::io;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};

use windows_sys::core::{GUID, HRESULT};
use windows_sys::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_INPROC_SERVER};
use windows_sys::Win32::UI::Shell::{FOLDERID_Programs, SHGetKnownFolderPath};

use crate::core::i18n::t;
use crate::core::safe_fs;

const LINK: &str = "PathShift.lnk";

pub fn is_on() -> bool {
    place().is_ok_and(|p| p.is_file())
}

pub fn turn_on() -> io::Result<()> {
    write(&place()?, &std::env::current_exe()?)
}

pub fn turn_off() -> io::Result<()> {
    let place = place()?;
    if place.is_file() { safe_fs::remove_menu_file(&place).map_err(io::Error::other) } else { Ok(()) }
}

/// Si está puesto, lo pone al día: el .exe pudo cambiar de carpeta.
pub fn refresh() {
    let (Ok(place), Ok(exe)) = (place(), std::env::current_exe()) else { return };
    if place.is_file() && target(&place).ok().as_ref() != Some(&exe) {
        let _ = write(&place, &exe);
    }
}

fn place() -> io::Result<PathBuf> {
    let mut text = std::ptr::null_mut();
    // SAFETY: identificador y puntero de salida válidos.
    check(unsafe { SHGetKnownFolderPath(&FOLDERID_Programs, 0, std::ptr::null_mut(), &mut text) })?;
    // SAFETY: Windows devolvió un texto terminado en 0, que se copia antes de soltarlo una sola vez.
    let folder = unsafe {
        let len = (0..).take_while(|&i| *text.add(i) != 0).count();
        let folder = OsString::from_wide(std::slice::from_raw_parts(text, len));
        CoTaskMemFree(text.cast());
        folder
    };
    Ok(PathBuf::from(folder).join(LINK))
}

const CLSID_SHELL_LINK: GUID = GUID::from_u128(0x00021401_0000_0000_c000_000000000046);
const IID_SHELL_LINK: GUID = GUID::from_u128(0x000214f9_0000_0000_c000_000000000046);
const IID_PERSIST_FILE: GUID = GUID::from_u128(0x0000010b_0000_0000_c000_000000000046);
/// La ruta tal como se guardó.
const RAW_PATH: u32 = 4;

/// Con lo que empieza la tabla de cualquier objeto COM.
#[repr(C)]
struct Unknown {
    query_interface: unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
    add_ref: usize,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
}

/// `IShellLinkW`: lo que dice el acceso directo (el orden es fijo).
#[repr(C)]
struct ShellLink {
    base: Unknown,
    get_path: unsafe extern "system" fn(*mut c_void, *mut u16, i32, *mut c_void, u32) -> HRESULT,
    /// GetIDList, SetIDList, GetDescription.
    unused: [usize; 3],
    set_description: unsafe extern "system" fn(*mut c_void, *const u16) -> HRESULT,
    /// Carpeta de trabajo, argumentos, tecla, ventana e icono (leer y poner cada uno), SetRelativePath y Resolve.
    unused_too: [usize; 12],
    set_path: unsafe extern "system" fn(*mut c_void, *const u16) -> HRESULT,
}

/// `IPersistFile`: leerlo y guardarlo.
#[repr(C)]
struct PersistFile {
    base: Unknown,
    /// GetClassID, IsDirty.
    unused: [usize; 2],
    load: unsafe extern "system" fn(*mut c_void, *const u16, u32) -> HRESULT,
    save: unsafe extern "system" fn(*mut c_void, *const u16, i32) -> HRESULT,
}

/// Un objeto COM cuya tabla empieza como `T`. Se suelta solo.
struct Com<T>(*mut c_void, std::marker::PhantomData<T>);

impl<T> Com<T> {
    fn new(object: *mut c_void) -> Self {
        Self(object, std::marker::PhantomData)
    }

    fn table(&self) -> &T {
        // SAFETY: todo objeto COM empieza por un puntero a su tabla, y es la de `T` porque así se pidió.
        unsafe { &**(self.0 as *const *const T) }
    }
}

impl<T> Drop for Com<T> {
    fn drop(&mut self) {
        // SAFETY: toda tabla empieza como `Unknown`; se suelta una sola vez la referencia que dio Windows.
        unsafe { ((**(self.0 as *const *const Unknown)).release)(self.0) };
    }
}

/// Un acceso directo vacío, y con qué se guarda. COM lo inicia winit en el hilo de la ventana.
fn new_link() -> io::Result<(Com<ShellLink>, Com<PersistFile>)> {
    let mut object = std::ptr::null_mut();
    // SAFETY: identificadores y puntero de salida válidos.
    check(unsafe { CoCreateInstance(&CLSID_SHELL_LINK, std::ptr::null_mut(), CLSCTX_INPROC_SERVER, &IID_SHELL_LINK, &mut object) })?;
    let link = Com::<ShellLink>::new(object);
    let mut object = std::ptr::null_mut();
    // SAFETY: `link` es válido; el identificador y el puntero de salida, también.
    check(unsafe { (link.table().base.query_interface)(link.0, &IID_PERSIST_FILE, &mut object) })?;
    Ok((link, Com::new(object)))
}

fn write(place: &Path, exe: &Path) -> io::Result<()> {
    let (link, file) = new_link()?;
    let what = wide(t("Mueve carpetas a otro disco y deja un enlace", "Moves folders to another drive and leaves a link").as_ref());
    let (exe, place) = (wide(exe), wide(place));
    // SAFETY: objetos válidos y cadenas terminadas en 0, vivas durante cada llamada.
    unsafe {
        check((link.table().set_path)(link.0, exe.as_ptr()))?;
        check((link.table().set_description)(link.0, what.as_ptr()))?;
        check((file.table().save)(file.0, place.as_ptr(), 1))
    }
}

/// Qué abre el acceso directo.
fn target(place: &Path) -> io::Result<PathBuf> {
    let (link, file) = new_link()?;
    let place = wide(place);
    let mut buf = [0u16; 1024];
    // SAFETY: objetos válidos, cadena terminada en 0 y búfer del tamaño que se dice.
    unsafe {
        check((file.table().load)(file.0, place.as_ptr(), 0))?;
        check((link.table().get_path)(link.0, buf.as_mut_ptr(), buf.len() as i32, std::ptr::null_mut(), RAW_PATH))?;
    }
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    Ok(OsString::from_wide(&buf[..len]).into())
}

fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain([0]).collect()
}

/// `0x8007xxxx` lleva dentro un error normal de Windows.
fn check(code: HRESULT) -> io::Result<()> {
    match code as u32 {
        _ if code >= 0 => Ok(()),
        c if c >> 16 == 0x8007 => Err(io::Error::from_raw_os_error((c & 0xffff) as i32)),
        _ => Err(io::Error::from_raw_os_error(code)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};

    use crate::core::safe_fs::test_util::TempDir;

    /// Pasa por todas las funciones de las tablas: un orden equivocado la haría caer.
    #[test]
    fn the_shortcut_opens_what_it_says() {
        // SAFETY: inicia COM en este hilo, que termina con la prueba.
        unsafe { CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32) };
        let tmp = TempDir::new();
        let place = tmp.path().join(LINK);
        for exe in [r"D:\Mis cosas\pathshift.exe", r"D:\Otra ñ\pathshift.exe"] {
            write(&place, Path::new(exe)).unwrap();
            assert_eq!(target(&place).unwrap(), Path::new(exe));
        }
        safe_fs::remove_menu_file(&place).unwrap();
        assert!(!place.exists());
        assert!(target(&place).is_err());
    }

    #[test]
    fn it_goes_in_the_start_menu() {
        let place = place().unwrap();
        assert!(place.is_absolute() && place.ends_with(LINK) && place.parent().unwrap().is_dir(), "{place:?}");
    }
}
