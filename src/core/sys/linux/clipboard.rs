//! Los archivos copiados en el gestor de archivos: en Linux llegan también como texto (rutas o `file://…`), que ya entiende
//! `clipboard::paths_in`. Pedirlos aparte no añade nada.

use std::path::PathBuf;

pub fn files() -> Vec<PathBuf> {
    Vec::new()
}
