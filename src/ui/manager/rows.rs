//! Las filas: un enlace, un grupo y el historial.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use eframe::egui;

use crate::core::batch::clean_name;
use crate::tr;
use crate::core::{count, human_bytes};
use crate::core::health::{self, Health};
use crate::core::i18n::{os, t};
use crate::core::journal::{Operation, Stage};
use crate::core::preflight::{self, BACKUP_SUFFIX, with_suffix};
use crate::core::volume::drive_name;
use crate::ui::{green, help, motion, red, theme, yellow};
use crate::ui::link_groups::{Entry, Kind};
use super::{drive_of, folder_name, ManagerState, recycle, small, toggle};
use super::confirm::{Action, Confirm};
use super::list::{needs_attention, Row};

/// Entradas que el usuario pidió sacar del registro.
pub(super) enum Forget {
    /// «Dejar de vigilar» un enlace registrado.
    Unregister(u64),
    /// Los que ya no existen.
    Gone(Vec<u64>),
    /// «Quitar del historial» una operación terminada.
    One(u64),
    /// «Limpiar historial».
    All(Vec<u64>),
}

/// Lo que sale debajo de una fila abierta: dónde está cada cosa y, con `actions`, qué se puede hacer.
fn details(ui: &mut egui::Ui, op: &Operation, note: &str, actions: impl FnOnce(&mut egui::Ui)) {
    ui.add_space(8.0);
    ui.scope(|ui| {
        theme::card(ui, None, |ui| {
            let aside = health::set_aside(&op.source);
            let aside = aside.iter().map(|p| (p, t("Apartada", "Set aside")));
            let link = if op.stage == Stage::Done { t("Enlace", "Link") } else { t("Origen", "Source") };
            for (path, label) in [(&op.source, link), (&op.dest, t("Archivos", "Files"))].into_iter().chain(aside) {
                path_line(ui, label, path);
            }
            ui.add_space(4.0);
            actions(ui);
            if !note.is_empty() {
                theme::help(ui, note);
            }
        });
    });
}

/// «Enlace   C:\…   [Ver]». El botón solo si la ruta existe (si no, el Explorador abriría otra carpeta).
fn path_line(ui: &mut egui::Ui, label: &str, path: &Path) {
    ui.horizontal(|ui| {
        ui.allocate_ui_with_layout(egui::vec2(80.0, theme::CONTROL_H), egui::Layout::left_to_right(egui::Align::Center), |ui| {
            ui.set_min_width(80.0);
            ui.label(egui::RichText::new(label).size(theme::SIZE_SMALL).color(theme::colors().text_weak));
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if std::fs::symlink_metadata(path).is_ok()
                && ui.add(theme::button(t("Ver", "Show"))).on_hover_text(crate::ui::explorer_hint()).clicked()
            {
                crate::ui::show_in_explorer(path);
            }
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| theme::slide(ui, path.display().to_string()));
        });
    });
}

/// Un botón y, a su lado, qué hace.
fn action_line(ui: &mut egui::Ui, enabled: bool, label: &str, what: &str) -> bool {
    ui.horizontal(|ui| {
        let clicked = ui.add_enabled(enabled, theme::button(label)).clicked();
        theme::help(ui, what);
        clicked
    })
    .inner
}

/// Cómo se dibuja una fila.
#[derive(Clone, Copy)]
pub(super) struct Look<'a> {
    /// En la lista hay casillas.
    pub(super) ticks: bool,
    pub(super) permanent: bool,
    /// Está dentro de este grupo.
    pub(super) inside: Option<&'a Kind>,
}

/// Varios enlaces en una fila; al abrirla salen, cada uno con lo suyo.
pub(super) fn group_row(ui: &mut egui::Ui, st: &mut ManagerState, entry: &Entry<&Row>, kind: &Kind, look: Look) -> Option<Forget> {
    let ops: Vec<&Operation> = entry.rows.iter().map(|r| &r.op).collect();
    let (first, n) = (ops[0], ops.len());
    let master = first.master().filter(|_| matches!(kind, Kind::Master(_)));
    let name = master.and_then(Path::file_name).map_or_else(|| folder_name(first), |n| n.to_string_lossy().into_owned());
    let bad = entry.rows.iter().filter(|r| needs_attention(r, &st.health)).count();
    let free: Vec<Operation> = ops.iter().filter(|o| st.can_release(o)).map(|o| (*o).clone()).collect();
    let repairs: Vec<(Operation, PathBuf)> = ops.iter().filter_map(|o| Some(((*o).clone(), st.health.get(&o.id)?.repair_targets().first()?.clone()))).collect();
    let undo: Vec<(Operation, PathBuf)> =
        ops.iter().filter(|o| !o.registered && st.health.get(&o.id).is_some_and(Health::is_ok)).map(|o| ((*o).clone(), PathBuf::new())).collect();

    let detail = match master {
        Some(m) => tr!("Carpeta maestra con {n} carpetas, en {}", "Master folder with {n} folders, at {}", m.display()),
        None => tr!("{n} carpetas con el mismo nombre", "{n} folders with the same name"),
    };
    let icon = match (bad, master) {
        (1.., _) => (yellow(), "\u{E4E0}"),
        (_, Some(_)) => (theme::colors().accent_hover, egui_phosphor::regular::FOLDERS),
        _ => (theme::colors().accent_hover, egui_phosphor::regular::STACK),
    };
    let picked = free.iter().filter(|o| st.picked.contains(&o.id)).count();
    let tick = look.ticks.then(|| {
        let on = if picked == 0 { Some(false) } else { (picked == free.len()).then_some(true) };
        (!free.is_empty()).then(|| theme::Tick { on, name: tr!("Elegir todo {name}", "Select all of {name}") })
    });
    let pressed = theme::ticked_row(
        ui,
        kind,
        Some(st.groups.contains(kind)),
        &name,
        tick,
        icon,
        |ui| {
            if !repairs.is_empty() {
                if ui.add(theme::suggested(tr!("Reparar {}", "Repair {}", repairs.len()))).clicked() {
                    st.confirm = Confirm::many(Action::RepairMany, repairs.clone());
                }
            } else if !free.is_empty() && ui.add(recycle(&tr!("Liberar {}", "Free {}", free.len()), look.permanent)).on_hover_text(t("Quita los respaldos de este grupo.", "Removes the backups of this group.")).clicked() {
                st.confirm = Confirm::release(&free);
            }
            ui.label(small(human_bytes(ops.iter().map(|o| o.bytes).sum())));
        },
        |ui| {
            theme::slide(ui, &name);
            if bad > 0 {
                let what = if bad == 1 { t("1 con problemas", "1 with problems").to_owned() } else { tr!("{bad} con problemas", "{bad} with problems") };
                theme::slide(ui, small(format!("{what}. {detail}")).color(yellow()));
            } else {
                theme::slide(ui, small(detail));
            }
        },
    );
    if pressed.row {
        toggle(&mut st.groups, kind);
    }
    if pressed.tick {
        // Con parte marcada, un clic marca el resto.
        for o in &free {
            if picked == free.len() { st.picked.remove(&o.id) } else { st.picked.insert(o.id) };
        }
    }
    let open = st.groups.contains(kind);
    theme::unfold(ui, kind, open, |ui| {
        let mut forget = None;
        egui::Frame::none().inner_margin(egui::Margin { left: 28.0, ..Default::default() }).show(ui, |ui| {
            for row in &entry.rows {
                theme::divider(ui);
                forget = link_row(ui, st, row, Look { inside: Some(kind), ..look }).or(forget.take());
            }
            if undo.len() < 2 && master.is_none() {
                return;
            }
            theme::divider(ui);
            egui::Frame::none().inner_margin(egui::Margin::symmetric(10.0, 0.0)).show(ui, |ui| {
                if let Some(master) = master {
                    rename_line(ui, st, first, master);
                }
                if undo.len() > 1 {
                    let size = human_bytes(undo.iter().map(|(o, _)| o.bytes).sum());
                    let what = tr!("Regresa {size} a su sitio y quita esos enlaces.", "Brings {size} back and removes those links.");
                    if action_line(ui, true, &tr!("Deshacer las {}", "Undo all {}", undo.len()), &what) {
                        st.confirm = Confirm::many(Action::UndoMany, undo.clone());
                    }
                }
            });
        });
        forget
    })
    .flatten()
}

/// Un solo botón por fila: lo siguiente que conviene hacer.
fn next_step(ui: &mut egui::Ui, st: &mut ManagerState, row: &Row, repairs: &[PathBuf], ok: bool, permanent: bool) {
    let op = &row.op;
    if let Some(target) = repairs.first() {
        if ui
            .add(theme::suggested(t("Reparar", "Repair")))
            .on_hover_text(tr!(
                "Apunta el enlace a {}. No mueve ni borra datos.", "Points the link to {}. No data is moved or deleted.",
                target.display()
            ))
            .clicked()
        {
            st.confirm = Some(Confirm::repair(op, target));
        }
    } else if st.relink.contains(&op.id) {
        if ui
            .add(theme::suggested(t("Reparar", "Repair")))
            .on_hover_text(t("Aparta la carpeta nueva, sin borrarla, y vuelve a poner el enlace.", "Sets the new folder aside, without deleting it, and puts the link back."))
            .clicked()
        {
            st.confirm = Some(Confirm::new(Action::Relink, op));
        }
    } else if op.stage == Stage::Undone {
        let how = if permanent {
            t("Borra para siempre las copias sobrantes.", "Deletes the leftover copies forever.")
        } else {
            os!(t("Manda las copias sobrantes a la Papelera.", "Sends the leftover copies to the Recycle Bin."), t("Manda las copias sobrantes a la Papelera.", "Sends the leftover copies to the trash."))
        };
        if ui.add(recycle(t("Quitar sobrantes", "Remove leftovers"), permanent)).on_hover_text(how).clicked() {
            st.confirm = Some(Confirm::new(Action::DiscardLeftovers, op));
        }
    } else if st.backup(op) {
        release_button(ui, st, op, &with_suffix(&op.source, BACKUP_SUFFIX), ok, permanent);
    }
}

/// Devuelve qué quitar del registro, si se pidió en el menú.
pub(super) fn link_row(ui: &mut egui::Ui, st: &mut ManagerState, row: &Row, look: Look) -> Option<Forget> {
    let permanent = look.permanent;
    let op = &row.op;
    let mut forget = None;
    let health = (op.stage == Stage::Done)
        .then(|| st.health.get(&op.id).cloned().unwrap_or_else(|| health::check(op, &[])));
    let ok = health.as_ref().is_some_and(Health::is_ok);
    let has_bak = st.backup(op);

    let (color, detail) = match &health {
        Some(h) => health_text(op, h),
        None if op.stage == Stage::Undone => {
            let list: Vec<String> = row.left.iter().map(|p| p.display().to_string()).collect();
            (yellow(), tr!("Deshecha. Quedan copias sobrantes ocupando espacio en {}", "Undone. Leftover copies are still using space at {}", list.join(", ")))
        }
        None => (yellow(), t("Quedó a medias. Usa «Revertir» en el aviso de arriba.", "It was left unfinished. Use «Revert» in the notice above.").to_owned()),
    };
    let icon = if ok {
        (color, "\u{E184}")
    } else if color == red() {
        (color, "\u{E4F8}")
    } else {
        (color, "\u{E4E0}")
    };
    let repairs = health.as_ref().map(Health::repair_targets).unwrap_or_default();

    let name = folder_name(op);
    let open = st.open == Some(op.id);
    let free = has_bak && ok;
    let tick = look.ticks.then(|| free.then(|| theme::Tick { on: Some(st.picked.contains(&op.id)), name: tr!("Elegir {}", "Select {}", op.source.display()) }));
    let pressed = theme::ticked_row(
        ui,
        op.id,
        Some(open),
        &name,
        tick,
        icon,
        |ui| {
            next_step(ui, st, row, repairs, ok, permanent);
            let size = if op.registered { t("registrado", "registered").to_owned() } else { human_bytes(op.bytes) };
            ui.label(egui::RichText::new(size).size(theme::SIZE_SMALL).color(theme::colors().text_weak));
        },
        |ui| {
            match op.source.parent().filter(|_| look.inside.is_some()) {
                // Se llaman igual: lo que las distingue es de dónde son.
                Some(home) => theme::slide(ui, tr!("{name}, de {}", "{name}, from {}", home.display())),
                None => theme::slide(ui, &name),
            };
            let color = if ok { theme::colors().text_weak } else { color };
            let text = egui::RichText::new(&detail).size(theme::SIZE_SMALL).color(color);
            if ok {
                theme::slide(ui, text);
            } else {
                ui.add(egui::Label::new(text).wrap());
            }
        },
    );
    if pressed.tick {
        toggle(&mut st.picked, &op.id);
    }
    if pressed.row {
        st.open = (!open).then_some(op.id);
    }
    let open = st.open == Some(op.id);
    theme::unfold(ui, op.id, open, |ui| {
        if !ok {
            help::why(ui, &detail);
        }
        details(ui, op, &about(op, has_bak), |ui| {
            // La primera ya es el botón de la fila.
            for target in repairs.iter().skip(1) {
                if action_line(ui, true, t("Reparar", "Repair"), &tr!("Apunta el enlace a {}", "Points the link to {}", target.display())) {
                    st.confirm = Some(Confirm::repair(op, target));
                }
            }
            if op.registered {
                let what = t("Lo quita de esta lista. No toca el enlace ni tus datos.", "Removes it from this list. The link and your data are not touched.");
                if action_line(ui, true, t("Dejar de vigilar", "Stop watching"), what) {
                    forget = Some(Forget::Unregister(op.id));
                }
            } else if op.stage == Stage::Done && action_line(ui, ok, t("Deshacer", "Undo"), &undo_text(op, ok)) {
                st.confirm = Some(Confirm::new(Action::Undo, op));
            }
            // En un grupo, la maestra se renombra desde el grupo.
            let own = !matches!(look.inside, Some(Kind::Master(_))) && op.stage == Stage::Done;
            if let Some(master) = op.master().filter(|_| own) {
                rename_line(ui, st, op, master);
            }
        });
    });
    forget
}

/// «Carpeta maestra  [Google]  [Renombrar]».
fn rename_line(ui: &mut egui::Ui, st: &mut ManagerState, op: &Operation, master: &Path) {
    let now = master.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    if st.rename.as_ref().is_none_or(|(which, _)| which != master) {
        st.rename = Some((master.to_path_buf(), now.clone()));
    }
    let Some((_, text)) = &mut st.rename else { return };
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(t("Carpeta maestra", "Master folder")).size(theme::SIZE_SMALL).color(theme::colors().text_weak));
        let edit = egui::TextEdit::singleline(text).vertical_align(egui::Align::Center).margin(egui::vec2(10.0, 4.0));
        if theme::field(ui, egui::vec2(220.0_f32.min(ui.available_width() / 2.0), theme::CONTROL_H), edit).changed() {
            *text = clean_name(text);
        }
        let name = text.trim().trim_end_matches('.').to_owned();
        let tip = t("Cambia el nombre allí y rehace los enlaces de todo lo que guarda.", "Changes the name there and remakes the links of everything it holds.");
        if ui.add_enabled(!name.is_empty() && name != now, theme::button(t("Renombrar", "Rename"))).on_hover_text(tip).clicked() {
            st.confirm = Some(Confirm { target: Some(master.with_file_name(name)), ..Confirm::new(Action::Rename, op) });
        }
    });
}

/// Qué pasa al deshacer, dicho antes de pulsar.
fn undo_text(op: &Operation, ok: bool) -> String {
    if !ok {
        return t("Primero hay que reparar el enlace.", "The link has to be repaired first.").to_owned();
    }
    let drive = drive_name(&preflight::drive_label(&op.source));
    tr!("Regresa {} a {drive} y quita el enlace.", "Brings {} back to {drive} and removes the link.", human_bytes(op.bytes))
}

/// Línea informativa de la fila abierta: tipo de enlace y, si hace falta decirlo, qué pasó con el original.
/// El tamaño ya está en la fila.
fn about(op: &Operation, has_bak: bool) -> String {
    let note = if op.registered {
        t("no lo creó PathShift", "not created by PathShift")
    } else if has_bak || op.stage != Stage::Done {
        return op.kind.name().to_owned();
    } else if op.same_volume {
        t("mismo disco", "same drive")
    } else {
        t("respaldo ya liberado", "backup already freed")
    };
    format!("{} · {note}", op.kind.name())
}

fn release_button(ui: &mut egui::Ui, st: &mut ManagerState, op: &Operation, bak: &Path, ok: bool, permanent: bool) {
    let how = if permanent {
        t("Lo borra para siempre.", "It is deleted forever.")
    } else {
        os!(t("Lo manda a la Papelera.", "It goes to the Recycle Bin."), t("Lo manda a la Papelera.", "It goes to the trash."))
    };
    let hover = tr!(
        "El original sigue en {} ocupando unos {}. {how}", "The original is still at {} using about {}. {how}",
        bak.display(),
        human_bytes(op.bytes)
    );
    if ui
        .add_enabled(ok, recycle(t("Liberar espacio", "Free space"), permanent))
        .on_hover_text(hover)
        .on_disabled_hover_text(t("Primero hay que reparar el enlace.", "The link has to be repaired first."))
        .clicked()
    {
        st.confirm = Some(Confirm::new(Action::ReleaseSpace, op));
    }
}

/// Operaciones terminadas, plegadas. Devuelve qué quitar, si se pidió.
pub(super) fn show_history(ui: &mut egui::Ui, opened: &mut Option<u64>, history: &[Operation], finished: Option<&HashSet<u64>>) -> Option<Forget> {
    let mut forget = None;
    let title = tr!(
        "Historial, {}", "History, {}",
        count(history.len() as u64, t("movimiento terminado", "finished move"), t("movimientos terminados", "finished moves"))
    );
    ui.visuals_mut().collapsing_header_frame = false;
    // De la cabecera de egui solo se usa la fila; lo de debajo se abre y se cierra como en el resto.
    let head = ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let title = egui::RichText::new(title).size(theme::SIZE_SMALL).color(theme::colors().text_weak);
        egui::CollapsingHeader::new(title).id_salt("history").default_open(false).show_unindented(ui, |_| {}).header_response.id
    });
    let open = egui::collapsing_header::CollapsingState::load(ui.ctx(), head.inner).is_some_and(|s| s.is_open());
    theme::unfold(ui, "history", open, |ui| {
            // Solo las que ya no dejan nada en disco se pueden quitar.
            let finished: Vec<u64> = history.iter().filter(|op| finished.is_some_and(|f| f.contains(&op.id))).map(|op| op.id).collect();
            let keys: Vec<_> = history.iter().map(|o| egui::Id::new(o.id)).collect();
            let mut lines = motion::leaving(ui.ctx(), "history", 0, &keys, theme::colors().bg);
            for op in history {
                lines.row(ui, egui::Id::new(op.id), |ui| {
                    let icon = if op.stage == Stage::Undone { "\u{E08A}" } else { "\u{E4F8}" };
                    let name = folder_name(op);
                    let open = *opened == Some(op.id);
                    let pressed = theme::fold_row(
                        ui,
                        op.id,
                        Some(open),
                        &name,
                        (theme::colors().text_weak, icon),
                        |_| {},
                        |ui| {
                            let what = if op.stage == Stage::Undone {
                                t("Deshecha: los datos volvieron a su sitio", "Undone: the data went back to its place")
                            } else {
                                t("Se revirtió: no se movió nada", "Rolled back: nothing was moved")
                            };
                            theme::slide(ui, &name);
                            theme::help(ui, what);
                        },
                    );
                    if pressed {
                        *opened = (!open).then_some(op.id);
                    }
                    theme::unfold(ui, op.id, *opened == Some(op.id), |ui| {
                        details(ui, op, "", |ui| {
                            let what = t("Solo lo quita de esta lista. No toca tus archivos.", "It only removes it from this list. Your files are not touched.");
                            if finished.contains(&op.id) && action_line(ui, true, t("Quitar del historial", "Remove from history"), what) {
                                forget = Some(Forget::One(op.id));
                            }
                        });
                    });
                    theme::divider(ui);
                });
            }
            lines.end(ui);
            if !finished.is_empty()
                && ui
                    .button(t("Limpiar historial", "Clear history"))
                    .on_hover_text(t("Solo vacía esta lista. No toca tus archivos.", "It only empties this list. Your files are not touched."))
                    .clicked()
            {
                forget = Some(Forget::All(finished));
            }
        });
    forget
}

/// « «HDD»» si conocemos la etiqueta del disco de destino.
fn label_hint(op: &Operation) -> String {
    op.dest_volume
        .as_ref()
        .filter(|v| !v.label.is_empty())
        .map(|v| format!(" «{}»", v.label))
        .unwrap_or_default()
}

/// Estado del enlace en una frase y su color (verde, ámbar o rojo).
fn health_text(op: &Operation, health: &Health) -> (egui::Color32, String) {
    let dst = op.dest.display();
    match health {
        Health::Ok => (green(), tr!("Ahora en {dst}", "Now at {dst}")),
        Health::TargetMissing { found, drive_present } => match found.first() {
            Some(now) if drive_of(now) != drive_of(&op.dest) => (
                yellow(),
                tr!(
                    "El disco{} cambió de {}: {} a {}", "The disk{} changed {}: {} to {}",
                    label_hint(op),
                    os!(t("letra", "letter"), t("sitio", "place")),
                    drive_of(&op.dest),
                    drive_of(now)
                ),
            ),
            Some(now) => (yellow(), tr!("Tus datos están ahora en {}", "Your data is now at {}", now.display())),
            None if !drive_present => (
                yellow(),
                tr!(
                    "El disco {}{} no está conectado. Conéctalo y pulsa «Revisar». Mientras tanto no abras \
                     la aplicación que usa esta carpeta: podría crear una nueva vacía.",
                    "Drive {}{} is not connected. Connect it and press «Check». Meanwhile do not open \
                     the application that uses this folder: it could create a new empty one.",
                    drive_of(&op.dest),
                    label_hint(op)
                ),
            ),
            None => (red(), tr!("No se encuentra {dst}: ¿se renombró, se movió o se borró?", "{dst} cannot be found: was it renamed, moved or deleted?")),
        },
        Health::SourceMissing { found } => match found.first() {
            Some(now) => (yellow(), tr!("El enlace desapareció, pero tus datos siguen en {}", "The link disappeared, but your data is still at {}", now.display())),
            None => (red(), tr!("El enlace desapareció y tampoco encuentro tus datos en {dst}", "The link disappeared and I cannot find your data at {dst} either")),
        },
        Health::SourceReplaced => (
            yellow(),
            tr!(
                "Un programa cambió el enlace por una carpeta nueva (suele pasar al actualizarse). \
                 Los datos que moviste siguen en {dst}",
                "A program replaced the link with a new folder (it often happens after an update). \
                 The data you moved is still at {dst}",
            ),
        ),
        Health::PointsElsewhere(now) => (
            yellow(),
            tr!(
                "El enlace ahora apunta a {}, no a {dst}. Alguien lo cambió; PathShift no lo toca.",
                "The link now points to {}, not to {dst}. Someone changed it; PathShift does not touch it.",
                now.display()
            ),
        ),
        Health::Other(e) => (red(), tr!("Problema con el enlace: {e}", "Problem with the link: {e}")),
    }
}
