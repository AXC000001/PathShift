//! Lo que se le pregunta o se le pide al sistema: rutas, discos, enlaces, procesos… Cada sistema tiene su
//! carpeta, con las mismas piezas y los mismos nombres; al compilar se elige una. El resto del motor no sabe
//! en cuál está. Lo que borra no va aquí, sino en `safe_fs`.

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::*;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub use linux::*;
