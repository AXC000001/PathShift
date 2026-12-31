//! Lo que la interfaz le pide al sistema: la barra de la ventana, la bandeja, las ventanitas… Cada sistema tiene su
//! carpeta, con las mismas piezas y los mismos nombres. Qué se dibuja y cuándo se decide fuera.

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::*;
