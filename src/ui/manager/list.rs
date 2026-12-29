//! Qué enlaces salen y en qué orden.

use std::collections::HashMap;
use std::path::PathBuf;

use eframe::egui;

use crate::core::preflight;
use crate::core::health::Health;
use crate::core::i18n::t;
use crate::core::journal::{Operation, Stage};
use crate::core::settings::LinksOrder;
use crate::ui::theme;
use crate::ui::stepper::{self, Choice};
use super::{folder_name, ManagerState};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Shown {
    #[default]
    All,
    Problems,
    /// Con respaldos o copias que se pueden quitar.
    ToFree,
}

/// Qué se ve de la lista: cada filtro y cada orden es una página, que llega desde donde se eligió. Las filas no viajan
/// además a su nuevo sitio: serían dos animaciones a la vez.
pub(super) fn view(st: &ManagerState, order: LinksOrder) -> usize {
    st.shown as usize * 8 + order as usize
}

/// Una fila de la lista: la operación y las copias sobrantes que deja en disco.
pub(super) struct Row {
    pub(super) op: Operation,
    /// Solo en operaciones deshechas.
    pub(super) left: Vec<PathBuf>,
}

/// Separa los enlaces (y lo que aún pide algo) del historial: operaciones
/// deshechas o revertidas que ya no tienen nada que gestionar.
/// `ops` trae cada operación y si otra posterior la reemplazó.
pub(super) fn split(ops: Vec<(Operation, bool)>, leftovers: impl Fn(&Operation) -> Vec<PathBuf>) -> (Vec<Row>, Vec<Operation>) {
    let (mut rows, mut history) = (Vec::new(), Vec::new());
    for (op, superseded) in ops {
        let left = if op.stage == Stage::Undone && !superseded { leftovers(&op) } else { Vec::new() };
        if matches!(op.stage, Stage::Undone | Stage::RolledBack) && left.is_empty() {
            history.push(op);
        } else {
            rows.push(Row { op, left });
        }
    }
    (rows, history)
}

/// ¿Hay que enseñar algo más que la fila? (enlace con problemas, a medias o con sobrantes)
pub(super) fn needs_attention(row: &Row, health: &HashMap<u64, Health>) -> bool {
    row.op.stage != Stage::Done || health.get(&row.op.id).is_some_and(|h| !h.is_ok())
}

pub(super) fn is_shown(row: &Row, shown: Shown, health: &HashMap<u64, Health>, backup: bool) -> bool {
    match shown {
        Shown::All => true,
        // Una deshecha con copias sobrantes funciona bien: solo ocupa espacio.
        Shown::Problems => row.op.stage != Stage::Undone && needs_attention(row, health),
        Shown::ToFree => backup || !row.left.is_empty(),
    }
}

/// Ordena la lista, que llega con lo más reciente primero (y así quedan los empates).
pub(super) fn sort_rows(rows: &mut [Row], order: LinksOrder) {
    let name = |r: &Row| folder_name(&r.op).to_lowercase();
    match order {
        LinksOrder::Recent => {}
        LinksOrder::Name => rows.sort_by_cached_key(name),
        LinksOrder::Size => rows.sort_by_key(|r| std::cmp::Reverse(r.op.bytes)),
        LinksOrder::Drive => rows.sort_by_cached_key(|r| (preflight::drive_label(&r.op.dest), name(r))),
    }
}

/// «Mostrar» y «Ordenar por», en una línea si caben.
pub(super) fn list_options(ui: &mut egui::Ui, st: &mut ManagerState, rows: &[Row], order: &mut LinksOrder) {
    const WIDTH: f32 = stepper::WIDTH;
    let count = |shown| rows.iter().filter(|r| is_shown(r, shown, &st.health, st.backup(&r.op))).count();
    let filters = [
        (Shown::All, t("Todos", "All")),
        (Shown::Problems, t("Con problemas", "With problems")),
        (Shown::ToFree, t("Por liberar", "To free up")),
    ]
    .map(|(v, name)| Choice::new(v, format!("{name} · {}", count(v))));
    let orders = [
        (LinksOrder::Recent, t("Más reciente", "Most recent")),
        (LinksOrder::Name, t("Nombre", "Name")),
        (LinksOrder::Size, t("Tamaño", "Size")),
        (LinksOrder::Drive, t("Disco de destino", "Destination drive")),
    ]
    .map(|(v, name)| Choice::new(v, name));
    let (show, sort) = (t("Mostrar", "Show"), t("Ordenar por", "Sort by"));
    theme::card(ui, None, |ui| {
        let wide = ui.available_width() >= 2.0 * WIDTH + 200.0;
        // Pegado al borde derecho, como los botones de cada fila.
        let right = egui::Layout::right_to_left(egui::Align::Center);
        let mut filter = |ui: &mut egui::Ui| {
            if let Some(v) = stepper::show(ui, show, WIDTH, st.shown, &filters) {
                st.shown = v;
            }
        };
        let mut sorter = |ui: &mut egui::Ui| {
            if let Some(v) = stepper::show(ui, sort, WIDTH, *order, &orders) {
                *order = v;
            }
        };
        if wide {
            ui.horizontal(|ui| {
                ui.label(show);
                filter(ui);
                ui.with_layout(right, |ui| {
                    sorter(ui);
                    ui.label(sort);
                });
            });
        } else {
            ui.horizontal(|ui| {
                ui.label(show);
                ui.with_layout(right, filter);
            });
            ui.horizontal(|ui| {
                ui.label(sort);
                ui.with_layout(right, sorter);
            });
        }
    });
    ui.add_space(theme::GAP);
}
