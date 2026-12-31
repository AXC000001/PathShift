//! Un mensaje sin ventana de PathShift. Por ahora, en la terminal; el del escritorio falta (etapa 5).

pub fn show(text: &str) {
    eprintln!("PathShift: {text}");
}
