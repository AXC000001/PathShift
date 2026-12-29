//! Filas de una lista larga que quedan lejos de lo que se ve: no se dibujan, solo se deja su hueco. Con cientos,
//! dibujarlas todas se comía casi todo el tiempo de cada fotograma. Sirve para las que, quietas, miden lo mismo.

use std::collections::HashMap;

use eframe::egui::{self, Id};

/// Cuánto tiene que llevar una fila sin cambiar de alto: si no, puede estar abriéndose o cerrándose.
const CALM: f64 = 0.5;

/// Lo que midió una fila y desde cuándo mide eso.
#[derive(Clone, Copy)]
struct Tall {
    height: f32,
    since: f64,
}

#[derive(Clone, Default)]
struct Known {
    rows: HashMap<Id, Tall>,
    /// Lo que mide cualquiera de ellas en reposo.
    each: Option<f32>,
}

pub struct Unseen {
    id: Id,
    was: Known,
    now: Known,
    time: f64,
}

impl Unseen {
    pub fn begin(ui: &egui::Ui, id: impl std::hash::Hash) -> Self {
        let id = Id::new(("unseen", id));
        let was = ui.data(|d| d.get_temp::<Known>(id)).unwrap_or_default();
        let now = Known { rows: HashMap::with_capacity(was.rows.len()), each: was.each };
        Self { id, was, now, time: ui.input(|i| i.time) }
    }

    /// El hueco de la fila que toca, si basta con él. Se dibuja hasta una pantalla más allá de lo que se ve: por
    /// donde llegan la rueda y el tabulador.
    pub fn gap(&mut self, ui: &egui::Ui, key: Id) -> Option<f32> {
        let each = self.was.each?;
        let calm = self.was.rows.get(&key).is_none_or(|t| (t.height - each).abs() < 0.1 && self.time - t.since > CALM);
        let (top, view) = (ui.cursor().top(), ui.clip_rect());
        let far = top > view.bottom() + view.height() || top + each < view.top() - view.height();
        if !calm || !far {
            return None;
        }
        if let Some(t) = self.was.rows.get(&key) {
            self.now.rows.insert(key, *t);
        }
        Some(each)
    }

    /// Lo que midió una fila que sí se dibujó. `plain`: es de las que miden lo mismo.
    pub fn drawn(&mut self, key: Id, height: f32, plain: bool) {
        let before = self.was.rows.get(&key).filter(|t| (t.height - height).abs() < 0.1);
        let tall = before.copied().unwrap_or(Tall { height, since: self.time });
        if plain && self.time - tall.since > CALM {
            self.now.each = Some(height);
        }
        self.now.rows.insert(key, tall);
    }

    pub fn end(self, ui: &egui::Ui) {
        ui.data_mut(|d| d.insert_temp(self.id, self.now));
    }
}
