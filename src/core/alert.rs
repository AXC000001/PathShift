//! Avisos de Windows para cuando no hay ventana de PathShift donde decirlo. Sin ellos, el programa
//! no abre o desaparece sin explicar nada.

use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK, MB_SETFOREGROUND};

use super::i18n::t;
use crate::tr;

/// Muestra el aviso y espera a que se cierre.
fn show(text: &str) {
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (text, title) = (wide(text), wide("PathShift"));
    // SAFETY: cadenas terminadas en 0, válidas durante la llamada; sin ventana dueña.
    unsafe { MessageBoxW(std::ptr::null_mut(), text.as_ptr(), title.as_ptr(), MB_OK | MB_ICONERROR | MB_SETFOREGROUND) };
}

/// La ventana no se pudo crear: casi siempre falta el driver de la tarjeta de video.
pub fn no_window(why: &str) {
    show(&no_window_text(why));
}

fn no_window_text(why: &str) -> String {
    tr!(
        "PathShift no pudo abrir su ventana.\n\n\
         Casi siempre es porque falta el driver de la tarjeta de video. Instálalo desde Windows Update o desde la página \
         de su fabricante, reinicia la PC y vuelve a abrir PathShift. En una máquina virtual, activa la aceleración 3D.\n\n\
         No se tocó ninguna carpeta.\n\nDetalle: {why}",
        "PathShift could not open its window.\n\n\
         This is almost always because the graphics driver is missing. Install it from Windows Update or from the \
         manufacturer's page, restart the computer and open PathShift again. In a virtual machine, turn on 3D acceleration.\n\n\
         No folder was touched.\n\nDetails: {why}"
    )
}

/// Si PathShift falla por un error propio, lo dice antes de cerrarse.
pub fn on_crash() {
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        before(info);
        show(&crash_text(&info.to_string()));
    }));
}

fn crash_text(why: &str) -> String {
    format!(
        "{}\n\n{why}",
        t(
            "PathShift tuvo un error y se va a cerrar.\n\n\
             Si estaba moviendo una carpeta, tus datos siguen en su sitio o justo al lado, con otro nombre. Vuelve a abrir \
             PathShift: si algo quedó a medias, te ofrecerá «Revertir».\n\n\
             Para contarlo, pulsa Ctrl + C aquí y pega el texto en la página de PathShift en GitHub:",
            "PathShift had an error and is about to close.\n\n\
             If it was moving a folder, your data is still in its place or right next to it, under another name. Open \
             PathShift again: if something was left unfinished, it will offer «Revert».\n\n\
             To report it, press Ctrl + C here and paste the text on PathShift's GitHub page:"
        )
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn they_say_what_to_do_and_why() {
        assert!(no_window_text("opengl 2.0").contains("driver") && no_window_text("opengl 2.0").ends_with("opengl 2.0"));
        assert!(crash_text("x.rs:1").contains("Revertir") && crash_text("x.rs:1").ends_with("x.rs:1"));
    }
}
