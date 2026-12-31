//! Cómo se juntan los enlaces en la lista: los de una misma carpeta maestra y los que se
//! llaman exactamente igual. Solo cambia lo que se ve; en el disco no se toca nada.

use std::path::PathBuf;

use crate::core::journal::{Operation, Stage};
use crate::core::settings::LinksOrder;

/// Qué tienen en común los de un grupo.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Master(PathBuf),
    /// El nombre, en minúsculas.
    Name(String),
}

/// Lo que ocupa un sitio en la lista: un enlace suelto (`kind`: `None`) o varios.
pub struct Entry<T> {
    pub kind: Option<Kind>,
    pub rows: Vec<T>,
}

/// Junta las filas sin cambiar su orden: el grupo va donde estaba su primera.
pub fn entries<T: Copy>(rows: &[T], op: impl Fn(T) -> Operation, order: LinksOrder) -> Vec<Entry<T>> {
    let mut all: Vec<Entry<T>> = Vec::new();
    for &row in rows {
        let kind = kind_of(&op(row));
        match all.iter_mut().find(|e| kind.is_some() && e.kind == kind) {
            Some(entry) => entry.rows.push(row),
            None => all.push(Entry { kind, rows: vec![row] }),
        }
    }
    for entry in &mut all {
        if entry.rows.len() < 2 {
            entry.kind = None;
        }
    }
    if order == LinksOrder::Size {
        all.sort_by_key(|e| std::cmp::Reverse(e.rows.iter().map(|r| op(*r).bytes).sum::<u64>()));
    }
    all
}

/// Lo que está a medias o deshecho va suelto: pide algo por su cuenta.
fn kind_of(op: &Operation) -> Option<Kind> {
    if op.stage != Stage::Done {
        return None;
    }
    if let Some(master) = op.master() {
        return Some(Kind::Master(master.to_string_lossy().to_lowercase().into()));
    }
    op.source.file_name().map(|n| Kind::Name(n.to_string_lossy().to_lowercase()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::LinkKind;

    fn op(id: u64, source: &str, dest: &str, bytes: u64, in_master: bool) -> Operation {
        Operation {
            id,
            source: source.into(),
            dest: dest.into(),
            kind: LinkKind::Junction,
            same_volume: false,
            stage: Stage::Done,
            created_dirs: vec![],
            error: None,
            bytes,
            space_released: false,
            dest_volume: None,
            registered: false,
            in_master,
            backup_mark: None,
            spare_mark: None,
            home: None,
        }
    }

    #[test]
    #[cfg_attr(not(windows), ignore = "etapa 5 (docs/linux.md)")]
    fn only_equal_names_and_masters_are_grouped() {
        let mut undone = op(8, r"C:\z\Google", r"D:\8", 1, false);
        undone.stage = Stage::Undone;
        let ops = [
            op(1, r"C:\a\Google", r"D:\1", 5, false),
            op(2, r"C:\a\Juego", r"D:\2", 9, false),
            op(3, r"C:\b\google", r"D:\3", 6, false),
            op(4, r"C:\b\Google Chrome", r"D:\4", 1, false),
            // En una maestra se juntan aunque se llamen distinto, y no con los de fuera.
            op(5, r"C:\c\Google", r"D:\Todo\Google", 1, true),
            op(6, r"C:\c\Otro", r"D:\todo\Otro", 1, true),
            op(7, r"C:\d\Solo", r"D:\Sola\Solo", 1, true),
            undone,
        ];
        let rows: Vec<&Operation> = ops.iter().collect();
        let ids = |order| entries(&rows, Clone::clone, order).iter().map(|e| (e.kind.is_some(), e.rows.iter().map(|r| r.id).collect::<Vec<_>>())).collect::<Vec<_>>();
        let expect = [(true, vec![1, 3]), (false, vec![2]), (false, vec![4]), (true, vec![5, 6]), (false, vec![7]), (false, vec![8])];
        assert_eq!(ids(LinksOrder::Recent), expect);
        // Por tamaño cuenta lo que ocupa el grupo entero.
        assert_eq!(ids(LinksOrder::Size)[..2], [(true, vec![1, 3]), (false, vec![2])]);
    }
}
