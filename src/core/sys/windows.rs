//! Las piezas de Windows.

pub mod alert;
pub mod awake;
pub mod causes;
pub mod clipboard;
pub mod copy;
pub mod desktop;
pub mod disks;
pub mod elevate;
pub mod files;
pub mod in_use;
pub mod links;
pub mod paths;
pub mod places;
pub mod power;
pub mod processes;
pub mod shell_menu;
pub mod tools;

/// ¿Ya sabe mover carpetas en este sistema?
pub const MOVES: bool = true;
