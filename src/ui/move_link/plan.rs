//! Lo que enseña la revisión: los pasos, los discos y los detalles.

use std::path::Path;

use eframe::egui;
use egui_phosphor::regular as icon;

use crate::tr;
use crate::core::{count, human_bytes};
use crate::core::i18n::{os, t};
use crate::core::preflight::{self, Level, Plan, Step};
use crate::core::volume::{drive_name, Disk};
use crate::ui::{green, help, motion, red, theme, yellow};
use crate::ui::guide::{self};
use crate::ui::move_visual::{self, Change};
use crate::ui::unblock::Unblock;
use super::page::Wish;

/// Cuándo se recupera el espacio del disco de origen: no es al terminar de mover.
fn freed_when(opts: preflight::Options) -> &'static str {
    match (opts.no_backups, opts.permanent) {
        (true, true) => t("Al terminar", "When it finishes"),
        (true, false) => os!(t("Al vaciar la Papelera", "Once you empty the Recycle Bin"), t("Al vaciar la Papelera", "Once you empty the trash")),
        (false, _) => t("Al liberar el respaldo", "Once you free the backup"),
    }
}

/// Resultado de la revisión: cómo quedará o los problemas. El resto, en «Ver detalles».
/// Devuelve lo que se pulsó.
pub(super) fn show_plan(ui: &mut egui::Ui, plan: &Plan, opts: preflight::Options, disks: &[Disk], unblock: &Unblock, expert: bool) -> Option<Wish> {
    let mut wish = None;
    let of = |level: Level| plan.checks.iter().filter(move |c| c.level == level);
    let ready = plan.can_execute();
    let fine = (green(), icon::CHECK_CIRCLE);
    if ready {
        if plan.spec.as_ref().is_some_and(|s| s.same_volume) {
            guide::line(ui, fine, t("Mismo disco: al instante", "Same drive: instant"), t("No libera espacio.", "It frees no space."));
        } else if let Some(space) = &plan.space {
            guide::line(ui, fine, &tr!("Cabe en {}", "It fits on {}", drive_name(&space.dest_drive)), "");
        }
        guide::line(ui, fine, t("Nada abierto dentro", "Nothing open inside"), "");
        guide::line(ui, fine, t("Se puede deshacer", "It can be undone"), "");
    } else {
        for c in of(Level::Block) {
            let (title, detail) = first_sentence(&c.msg);
            guide::line(ui, (red(), icon::WARNING_CIRCLE), title, detail);
            help::why(ui, &c.msg);
        }
        if let Some(free) = plan.free_dest.as_ref().filter(|free| free_name(ui, free)) {
            wish = Some(Wish::Dest(free.clone()));
        }
        wish = unblock.show(ui, [plan], expert).map(Wish::Unblock).or(wish);
        fine_checks(ui, plan);
    }
    for c in of(Level::Warn) {
        let (title, detail) = first_sentence(&c.msg);
        guide::line(ui, (yellow(), icon::WARNING), title, detail);
        help::why(ui, &c.msg);
    }
    if ready {
        wish = unblock.show(ui, [plan], expert).map(Wish::Unblock).or(wish);
    }
    details_fold(ui, plan, opts, disks);
    wish
}

/// Separa la primera frase (título) del resto (explicación). Un «(p. ej. …)» no la corta por la mitad:
/// pasa entero a la explicación.
pub(super) fn first_sentence(msg: &str) -> (&str, &str) {
    let example = [" (p. ej. ", " (e.g. "].iter().filter_map(|e| msg.find(e)).min();
    match msg.split_once(". ") {
        Some((first, _)) if example.is_some_and(|at| at < first.len()) => {
            let (title, rest) = msg.split_at(example.unwrap_or_default());
            (title, rest.trim())
        }
        Some((first, rest)) => (first, rest.trim()),
        None => (msg.trim_end_matches('.'), ""),
    }
}

/// «Las otras 4 comprobaciones están bien», si algo bloquea.
fn fine_checks(ui: &mut egui::Ui, plan: &Plan) {
    let fine = plan.checks.iter().filter(|c| c.level == Level::Ok).count();
    if fine == 0 {
        return;
    }
    let text = if fine == 1 {
        t("La otra comprobación está bien", "The other check is fine").to_owned()
    } else {
        tr!("Las otras {fine} comprobaciones están bien", "The other {fine} checks are fine")
    };
    guide::line(ui, (green(), icon::CHECK), &text, "");
}

/// Propone otro nombre cuando el destino está ocupado. `true` si se pulsó «Usar».
fn free_name(ui: &mut egui::Ui, free: &Path) -> bool {
    let name = free.file_name().map(|n| n.to_string_lossy()).unwrap_or_default();
    let button = theme::button(tr!("Usar «{name}»", "Use «{name}»"))
        .fill(theme::colors().selected)
        .stroke(egui::Stroke::new(1.0_f32, theme::colors().accent))
        .wrap()
        .min_size(egui::vec2(ui.available_width(), theme::CONTROL_H));
    let used = ui
        .add(button)
        .on_hover_text(tr!(
            "{}\n\nCambia la nueva ubicación a este nombre (la carpeta se creará) y vuelve a revisar. \
             No toca la carpeta que ya existe.",
            "{}\n\nChanges the new location to this name (the folder will be created) and checks again. \
             The existing folder is not touched.",
            free.display()
        ))
        .clicked();
    theme::help(
        ui,
        t(
            "El nombre no afecta a los programas: siguen usando la ruta de siempre, donde queda el enlace. \
             No se juntan las dos carpetas para que no se mezclen sus archivos y puedas deshacer.",
            "The name does not affect your programs: they keep using the usual path, where the link stays. \
             The two folders are not merged, so their files do not mix and you can undo.",
        ),
    );
    used
}

/// «Ver detalles»: una fila que se abre en el mismo recuadro (elegido por el usuario con una demo).
fn details_fold(ui: &mut egui::Ui, plan: &Plan, opts: preflight::Options, disks: &[Disk]) {
    let id = egui::Id::new("plan_details");
    let open = ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
    let c = theme::colors();
    let fine = plan.checks.iter().filter(|c| c.level == Level::Ok).count() as u64;
    let mut about = count(fine, t("comprobación", "check"), t("comprobaciones", "checks"));
    if !plan.steps.is_empty() {
        about = format!("{about}, {}", count(plan.steps.len() as u64, t("paso", "step"), t("pasos", "steps")));
    }
    let name = t("Ver detalles", "Show details");
    ui.add_space(4.0);
    let head = |ui: &mut egui::Ui| {
        let frame = egui::Frame::none().fill(c.control).stroke(egui::Stroke::new(1.0_f32, c.border)).rounding(theme::RADIUS).inner_margin(egui::Margin::symmetric(0.0, 8.0));
        frame.show(ui, |ui| theme::fold_row(ui, id, Some(open), name, (c.accent_hover, icon::LIST_CHECKS), |_| {}, |ui| {
            theme::slide(ui, name);
            theme::slide(ui, egui::RichText::new(&about).size(theme::SIZE_SMALL).color(c.text_weak));
        })).inner
    };
    if theme::pinned(ui, id, open, 1.0, head, |ui| plan_details(ui, plan, opts, disks)) {
        ui.data_mut(|d| d.insert_temp(id, !open));
    }
}

/// Título de cada parte de los detalles.
pub(super) fn part(ui: &mut egui::Ui, name: &str) {
    ui.add_space(8.0);
    ui.label(egui::RichText::new(name).font(theme::strong_font(theme::SIZE_SMALL)).color(theme::colors().text));
}

/// Todo lo medido y, si se puede mover, los pasos.
fn plan_details(ui: &mut egui::Ui, plan: &Plan, opts: preflight::Options, disks: &[Disk]) {
    if let Some(s) = &plan.scan {
        part(ui, t("La carpeta", "The folder"));
        let size = human_bytes(s.bytes);
        let numbers = [
            (s.files.to_string(), if s.files == 1 { t("archivo", "file") } else { t("archivos", "files") }),
            (s.dirs.to_string(), if s.dirs == 1 { t("carpeta", "folder") } else { t("carpetas", "folders") }),
            (size, t("tamaño", "size")),
        ];
        tiles(ui, &numbers);
    }
    if let Some(s) = &plan.space {
        part(ui, t("Espacio libre", "Free space"));
        disk_change(ui, disks, &s.source_drive, (s.source_free, s.source_after()), Change::Leaves(s.bytes), freed_when(opts));
        disk_change(ui, disks, &s.dest_drive, (s.dest_free, s.dest_after()), Change::Arrives(s.bytes), t("Al terminar de mover", "Once it is moved"));
    }
    if !plan.steps.is_empty() {
        part(ui, t("Qué hará PathShift", "What PathShift will do"));
        step_list(ui, "plan", &plan.steps, None);
    }
    let fine: Vec<_> = plan.checks.iter().filter(|c| c.level == Level::Ok).collect();
    if !fine.is_empty() {
        part(ui, t("Comprobado", "Checked"));
        for c in fine {
            ui.horizontal_top(|ui| {
                ui.label(egui::RichText::new(icon::CHECK).size(theme::SIZE_SMALL).color(green()));
                theme::help(ui, &c.msg);
            });
        }
    }
}

/// Cifras en casillas iguales: el número y qué es.
fn tiles(ui: &mut egui::Ui, numbers: &[(String, &str)]) {
    const GAP: f32 = 6.0;
    let c = theme::colors();
    let n = numbers.len() as f32;
    let (row, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 56.0), egui::Sense::hover());
    let width = (row.width() - GAP * (n - 1.0)) / n;
    for (i, (number, name)) in numbers.iter().enumerate() {
        let at = egui::Rect::from_min_size(row.min + egui::vec2(i as f32 * (width + GAP), 0.0), egui::vec2(width, row.height()));
        let p = ui.painter().with_clip_rect(at.intersect(ui.clip_rect()));
        p.rect_filled(at, theme::RADIUS, c.control);
        p.text(at.center() - egui::vec2(0.0, 10.0), egui::Align2::CENTER_CENTER, number, theme::strong_font(theme::SIZE_BODY), c.text);
        p.text(at.center() + egui::vec2(0.0, 12.0), egui::Align2::CENTER_CENTER, name, egui::FontId::proportional(theme::SIZE_SMALL), c.text_weak);
    }
}

/// «C:  43.2 GB a 44.4 GB», su barra y cuándo pasa.
fn disk_change(ui: &mut egui::Ui, disks: &[Disk], drive: &str, (now, after): (u64, u64), change: Change, when: &str) {
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 4.0;
        ui.horizontal(|ui| {
            ui.label(drive_name(drive));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(tr!("{} a {}", "{} to {}", human_bytes(now), human_bytes(after)));
            });
        });
        if let Some(d) = disks.iter().find(|d| d.label == drive) {
            move_visual::space_meter(ui, d, Some(change));
        }
        theme::help(ui, when);
    });
}

/// Cómo va un paso.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Pace {
    /// Solo se cuenta lo que se hará.
    Told,
    Later,
    Now,
    Done,
    Failed,
}

/// Los pasos, que entran uno tras otro. `going`: cuál va, y si es el que falló.
pub(super) fn step_list(ui: &mut egui::Ui, id: impl std::hash::Hash, steps: &[Step], going: Option<(usize, bool)>) {
    let id = egui::Id::new(("steps", id));
    let cascade = motion::cascade(ui.ctx(), id);
    for (i, step) in steps.iter().enumerate() {
        let pace = match going {
            None => Pace::Told,
            Some((at, _)) if i < at => Pace::Done,
            Some((at, _)) if i > at => Pace::Later,
            Some((_, true)) => Pace::Failed,
            Some(_) => Pace::Now,
        };
        cascade.item(ui, i, |ui| step_line(ui, id.with(i), i, step, pace, i + 1 == steps.len()));
    }
}

/// Un paso con su número, unido al siguiente por una línea. Hecho, el número pasa a palomita y la
/// línea se llena.
fn step_line(ui: &mut egui::Ui, id: egui::Id, i: usize, step: &Step, pace: Pace, last: bool) {
    const DOT: f32 = 22.0;
    let c = theme::colors();
    let done = pace == Pace::Done;
    let filled = theme::ease(ui, id.with("done"), done, 0.25);
    let lit = theme::ease(ui, id.with("now"), pace == Pace::Now, 0.2);
    // Sin rebote en lo que falla.
    let grown = motion::spring(ui.ctx(), id.with("pop"), if done { 1.0 } else { 0.0 }, 0.3);
    let line = ui.horizontal_top(|ui| {
        let (dot, _) = ui.allocate_exact_size(egui::Vec2::splat(DOT), egui::Sense::hover());
        let p = ui.painter();
        let small = egui::FontId::proportional(theme::SIZE_SMALL);
        let (fill, text) = match pace {
            Pace::Failed => (c.error, c.surface),
            Pace::Later => (c.control, c.text_weak),
            _ => (theme::mix(c.selected, c.accent, lit), theme::mix(c.text, egui::Color32::WHITE, lit)),
        };
        p.circle_filled(dot.center(), DOT / 2.0, fill);
        if pace == Pace::Failed {
            p.text(dot.center(), egui::Align2::CENTER_CENTER, icon::X, small, text);
        } else if done {
            let size = grown.max(0.3);
            p.circle_filled(dot.center(), DOT / 2.0 * size, c.ok);
            p.text(dot.center(), egui::Align2::CENTER_CENTER, icon::CHECK, egui::FontId::proportional(theme::SIZE_SMALL), c.surface);
        } else {
            p.text(dot.center(), egui::Align2::CENTER_CENTER, i + 1, small, text);
        }
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let title = match pace {
                Pace::Later => c.text_weak,
                Pace::Failed => c.error,
                _ => c.text,
            };
            theme::status(ui, title, &step.title);
            theme::slide(ui, egui::RichText::new(&step.detail).size(theme::SIZE_SMALL).color(c.text_weak));
        });
        dot
    });
    if !last {
        let (x, top) = (line.inner.center().x, line.inner.bottom() + 2.0);
        let bottom = line.response.rect.bottom() + ui.spacing().item_spacing.y - 2.0;
        ui.painter().vline(x, top..=bottom, egui::Stroke::new(1.0_f32, c.border));
        if filled > 0.0 {
            ui.painter().vline(x, top..=egui::lerp(top..=bottom, filled), egui::Stroke::new(2.0_f32, c.ok));
        }
    }
    // El que va, siempre a la vista: solo al llegarle el turno.
    let seen = ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
    let now = matches!(pace, Pace::Now | Pace::Failed);
    if now && !seen {
        line.response.scroll_to_me(None);
    }
    ui.data_mut(|d| d.insert_temp(id, now));
}
