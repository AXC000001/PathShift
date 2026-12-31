//! Lo de arriba de la lista: cuánto se movió, cuánto se puede liberar y lo que ya no existe.

use eframe::egui;

use crate::tr;
use crate::core::{count, human_bytes, preflight};
use crate::core::i18n::t;
use crate::core::journal::{Operation, Stage};
use crate::core::volume::drive_name;
use crate::ui::{motion, theme};
use crate::ui::link_groups::Kind;
use super::{folder_name, ManagerState, small, toggle};
use super::confirm::Confirm;
use super::rows::Forget;

/// Lo que se sacó de un disco con las operaciones que siguen enlazadas.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Moved {
    pub(super) drive: String,
    pub(super) bytes: u64,
    pub(super) folders: u64,
    /// Parte que aún ocupa sitio en ese disco como respaldo (`.bak`).
    pub(super) pending: u64,
}

/// Suma por disco de origen las carpetas movidas a OTRO disco que siguen
/// enlazadas (ni registradas, ni deshechas, ni en el mismo disco).
pub(super) fn moved_totals<'a>(
    ops: impl IntoIterator<Item = &'a Operation>,
    has_backup: impl Fn(&Operation) -> bool,
) -> Vec<Moved> {
    let mut out: Vec<Moved> = Vec::new();
    for op in ops {
        if op.stage != Stage::Done || op.registered || op.same_volume {
            continue;
        }
        let drive = preflight::drive_label(&op.source);
        let i = match out.iter().position(|m| m.drive == drive) {
            Some(i) => i,
            None => {
                out.push(Moved { drive, bytes: 0, folders: 0, pending: 0 });
                out.len() - 1
            }
        };
        out[i].bytes += op.bytes;
        out[i].folders += 1;
        if has_backup(op) {
            out[i].pending += op.bytes;
        }
    }
    out
}

/// Lo sacado de cada disco y, a la derecha, el botón que libera todo o lo marcado.
pub(super) fn show_totals<'a>(ui: &mut egui::Ui, st: &mut ManagerState, ops: impl IntoIterator<Item = &'a Operation>, free: &[&Operation], permanent: bool) {
    let totals = moved_totals(ops, |op| st.backup(op));
    let button = free.len() > 1;
    motion::swap(ui, "totals", (totals.len(), button), |ui| {
        if !totals.is_empty() {
            totals_row(ui, st, &totals, free, permanent);
        }
    });
}

fn totals_row(ui: &mut egui::Ui, st: &mut ManagerState, totals: &[Moved], free: &[&Operation], permanent: bool) {
    let button = free.len() > 1;
    let picked: Vec<Operation> = free.iter().filter(|o| st.picked.is_empty() || st.picked.contains(&o.id)).map(|o| (*o).clone()).collect();
    let mut ask = false;
    theme::row_with(
        ui,
        "totals",
        |_| {},
        |ui| {
            if button {
                let size = human_bytes(picked.iter().map(|o| o.bytes).sum());
                let label = if st.picked.is_empty() { tr!("Liberar todo: {size}", "Free all: {size}") } else { tr!("Liberar seleccionados: {size}", "Free selected: {size}") };
                let look = if permanent { theme::danger(label) } else { theme::suggested(label) };
                let tip = t(
                    "Quita los respaldos de los enlaces que funcionan. Los que tienen problemas no se tocan.",
                    "Removes the backups of the links that work. The ones with problems are left alone.",
                );
                ask = ui.add(look).on_hover_text(tip).clicked();
            }
        },
        |ui| {
            for m in totals {
                let mut rest = tr!(
                    "sacados de {} en {}", "moved off {} in {}",
                    drive_name(&m.drive),
                    count(m.folders, t("carpeta", "folder"), t("carpetas", "folders"))
                );
                if m.pending > 0 && !button {
                    rest.push_str(&tr!(
                        ". Al liberar los respaldos recuperas {}", ". Free the backups to get back {}",
                        human_bytes(m.pending)
                    ));
                }
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().interact_size.y = 0.0;
                    ui.spacing_mut().item_spacing.x = 4.0;
                    ui.label(egui::RichText::new(human_bytes(m.bytes)).color(theme::colors().teal));
                    ui.label(egui::RichText::new(rest).size(theme::SIZE_SMALL).color(theme::colors().text_weak));
                });
            }
        },
    );
    ui.add_space(8.0);
    if ask {
        st.confirm = Confirm::release(&picked);
    }
}

/// «4 enlaces ya no existen  [Quitar de la lista]». Al pulsarlo dice cuáles son.
pub(super) fn gone_notice(ui: &mut egui::Ui, st: &mut ManagerState, gone: &[Operation]) -> Option<Forget> {
    let mut forget = None;
    let title = if gone.len() == 1 { t("1 enlace ya no existe", "1 link no longer exists").to_owned() } else { tr!("{} enlaces ya no existen", "{} links no longer exist", gone.len()) };
    let kind = Kind::Name(String::new());
    let open = st.groups.contains(&kind);
    let c = theme::colors();
    egui::Frame::none().fill(c.control).stroke(egui::Stroke::new(1.0_f32, c.border)).rounding(theme::RADIUS).inner_margin(egui::Margin::symmetric(4.0, 12.0)).show(ui, |ui| {
        let pressed = theme::fold_row(
            ui,
            "gone",
            Some(open),
            &title,
            (theme::colors().text_weak, egui_phosphor::regular::GHOST),
            |ui| {
                let tip = t("Solo los quita de esta lista. No borra ningún archivo.", "It only removes them from this list. No file is deleted.");
                if ui.add(theme::button(t("Quitar de la lista", "Remove from the list"))).on_hover_text(tip).clicked() {
                    forget = Some(Forget::Gone(gone.iter().map(|o| o.id).collect()));
                }
            },
            |ui| {
                theme::slide(ui, &title);
                theme::help(ui, t("Ni el enlace ni sus archivos están ya donde los dejó PathShift.", "Neither the link nor its files are where PathShift left them."));
            },
        );
        if pressed {
            toggle(&mut st.groups, &kind);
        }
        theme::unfold(ui, "gone", st.groups.contains(&kind), |ui| {
            ui.add_space(8.0);
            egui::Frame::none().inner_margin(egui::Margin::symmetric(10.0, 0.0)).show(ui, |ui| {
                for op in gone {
                    theme::slide(ui, folder_name(op));
                    theme::slide(ui, small(tr!("El enlace estaba en {} y los archivos en {}", "The link was at {} and the files at {}", op.source.display(), op.dest.display())));
                }
            });
        });
    });
    ui.add_space(12.0);
    forget
}
