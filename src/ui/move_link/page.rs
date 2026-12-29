//! La página: lo que se elige, lo que se enseña y lo que se pidió al pulsar.

use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::time::Duration;

use eframe::egui;
use egui_phosphor::regular as icon;

use crate::tr;
use crate::app::SharedJournal;
use crate::core::{count, detector, human_bytes};
use crate::core::batch::{self, Item, Known};
use crate::core::i18n::t;
use crate::core::preflight::{self, Level};
use crate::core::settings::Settings;
use crate::core::volume::Disk;
use crate::ui::{green, guide, help, motion, red, theme, yellow};
use crate::ui::create_link::symlink_hint;
use crate::ui::folder_list::{self, Places};
use crate::ui::move_visual::{self, Change, free_on, Head, name_of};
use crate::ui::shortcuts::{drop_on, Side};
use crate::ui::unblock::{Unblock, Want};
use super::{MoveState, Phase, ToLinks};
use super::check::{Checked, Inputs};
use super::notes::{ended_notes, free_button, moved_title};
use super::now::{Action, now};
use super::plan::{first_sentence, part, show_plan, step_list};
use super::run::{show_progress, step_name};

/// Lo que se puede pulsar dentro de lo que cuenta el recuadro.
pub(super) enum Wish {
    /// Guardar con este otro nombre.
    Dest(PathBuf),
    Unblock(Want),
    /// Liberar los respaldos de estas operaciones.
    Free(Vec<u64>),
}

/// Devuelve si se pidió algo de «Mis enlaces».
pub fn show(ui: &mut egui::Ui, st: &mut MoveState, journal: Option<&SharedJournal>, cfg: &Settings, disks: &[Disk]) -> Option<ToLinks> {
    st.notes.retain(|n| n.about.as_ref().is_none_or(|p| p.is_dir()));
    if let Some(j) = journal.filter(|_| !st.is_running()).and_then(|j| j.try_lock().ok()) {
        st.known = Known::of(&j);
    }
    let mut change = None;
    let (inputs, action) = guide::show(
        ui,
        st,
        |ui, st| choices(ui, st, cfg, disks),
        |st, inputs| now(st, inputs, journal.is_some(), cfg),
        |ui, st, inputs| change = body(ui, st, inputs, cfg, disks),
    );
    match st.unblock.answer() {
        Some(true) => crate::ui::tray::quit(ui.ctx()),
        // La lista ya no la va a recoger nadie.
        Some(false) => _ = st.hand_over(&inputs, false),
        None => {}
    }
    match change {
        // «Usar «X (2)»» cambia la nueva ubicación; se vuelve a revisar solo.
        Some(Wish::Dest(free)) => {
            st.dest = free.display().to_string();
            return None;
        }
        Some(Wish::Unblock(want)) => {
            let mut unblock = std::mem::take(&mut st.unblock);
            unblock.act(ui.ctx(), want, || st.hand_over(&inputs, true));
            st.unblock = unblock;
            return None;
        }
        Some(Wish::Free(ids)) => return Some(ToLinks::Free(ids)),
        None if st.unblock.waiting() => return None,
        None => {}
    }
    match (action, journal) {
        (Some(Action::CheckAgain), _) => st.check_again(),
        (Some(Action::Move), Some(journal)) if cfg.expert => st.start(ui.ctx(), journal, &inputs),
        (Some(Action::Move), _) => st.asking = true,
        (Some(Action::Yes), Some(journal)) => st.start(ui.ctx(), journal, &inputs),
        (Some(Action::No), _) => st.asking = false,
        (Some(Action::Stop), _) => {
            if let Some(job) = &st.run {
                job.watch.stop.store(true, Ordering::Relaxed);
            }
        }
        (Some(a @ (Action::AskCancel | Action::KeepCopying | Action::Cancel)), _) => {
            if let Some(job) = &mut st.run {
                job.asking = matches!(a, Action::AskCancel);
                if matches!(a, Action::Cancel) {
                    // Si justo ahora ya no se puede, termina bien y lo dice.
                    job.watch.cancel.ask();
                }
            }
        }
        (Some(Action::Another), _) => st.start_over(),
        (Some(Action::Retry), _) => st.next_round(),
        (Some(Action::SeeLinks), _) => return Some(ToLinks::See),
        (Some(Action::Yes), None) | (None, _) => {}
    }
    None
}

/// Qué mover, adónde y con qué tipo de enlace.
fn choices(ui: &mut egui::Ui, st: &mut MoveState, cfg: &Settings, disks: &[Disk]) -> Inputs {
    // Windows no deja arrastrar desde el Explorador (normal) a una ventana
    // abierta como administrador. No cambia mientras la app está abierta.
    static ELEVATED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if *ELEVATED.get_or_init(detector::is_admin) {
        theme::help(
            ui,
            t(
                "Abierto como administrador: Windows no deja arrastrar carpetas aquí; usa «Agregar».",
                "Running as administrator: Windows does not allow dragging folders here; use «Add».",
            ),
        );
        ui.add_space(8.0);
    }

    st.poll_check();
    st.poll_run();
    let editable = st.run.is_none();
    ui.add_enabled_ui(editable, |ui| {
        if st.many() {
            list_boxes(ui, st, cfg, disks);
        } else {
            one_box(ui, st, disks);
        }
        ui.add_space(theme::GAP);
        move_visual::kind_card(ui, &mut st.kind, |_| true);
        symlink_hint(ui, st.kind);
    });

    if editable {
        st.keep_place();
        st.suggest_dest(cfg);
    }
    // Se eligió otra carpeta (o el enlace ya no está): lo contado era de la anterior.
    if st.run.is_none() && st.moved.is_some() && !st.just_moved() {
        st.moved = None;
        st.notes.clear();
    }
    let inputs = st.inputs(cfg);
    st.keep_checked(ui.ctx(), &inputs);
    inputs
}

fn arrow(st: &MoveState) -> move_visual::Trip {
    match &st.run {
        Some(job) => move_visual::Trip::Going(step_name(job.step()), job.part()),
        None if st.just_moved() || st.ended.as_ref().is_some_and(|e| e.done().count() == e.ends.len()) => move_visual::Trip::Done,
        None => move_visual::Trip::Idle,
    }
}

/// Los dos recuadros con una sola carpeta.
fn one_box(ui: &mut egui::Ui, st: &mut MoveState, disks: &[Disk]) {
    let trip = arrow(st);
    let scan = st.result.as_ref().and_then(|c| c.plans.first()?.scan.as_ref());
    let clicked = move_visual::show(ui, &mut st.source, &mut st.dest, &mut st.preview, scan, disks, trip);
    if clicked.browse_source {
        st.pick_source();
    }
    if clicked.add {
        st.pick_more(&st.source.clone());
    }
    if clicked.browse_dest {
        st.pick_dest();
    }
    drop_shortcuts(st, clicked.dropped_from, clicked.dropped_to);
}

fn drop_shortcuts(st: &mut MoveState, from: Option<PathBuf>, to: Option<PathBuf>) {
    for (side, dir) in [(Side::From, from), (Side::To, to)] {
        if let Some(dir) = dir {
            st.use_shortcut(side, &dir);
        }
    }
}

/// Los dos recuadros con una lista.
fn list_boxes(ui: &mut egui::Ui, st: &mut MoveState, cfg: &Settings, disks: &[Disk]) {
    let trip = arrow(st);
    let place = PathBuf::from(preflight::clean_path(&st.place));
    let targets = st.aims.update(&st.list, preflight::clean_path(&st.place)).to_vec();
    let rows = st.rows();
    // Al terminar la lista queda para leerla; al agregar o reintentar se sigue con lo que falte.
    let editable = st.run.is_none() && st.ended.is_none();
    let known: Vec<u64> = rows.iter().filter_map(|r| r.size).collect();
    // A la que no se puede mover quizá ni se le mira el tamaño: no hay nada más que esperar.
    let measured = known.len() == rows.len() || (st.result.is_some() && !known.is_empty());
    let total = if measured {
        tr!("{} en total", "{} in total", human_bytes(known.iter().sum()))
    } else {
        t("Midiendo…", "Measuring…").to_owned()
    };
    let places = Places { shortcuts: &cfg.shortcuts_to, temp: &st.temp, disks, grid: cfg.interface.shortcuts_grid, common: &place, space: true, known: Some(&st.known) };
    let free_from = {
        let from = st.list.first().map(|i| preflight::drive_label(&i.source));
        let same = st.list.iter().all(|i| Some(preflight::drive_label(&i.source)) == from);
        // Si es también el de destino, ya lo dice «Hacia».
        let same = same && from.as_deref() != Some(&preflight::drive_label(&place));
        st.list.first().filter(|_| same).map_or_else(String::new, |i| free_on(disks, &i.source))
    };
    let own = |list: &[Item]| list.iter().map(|i| i.folder.clone()).collect::<Vec<_>>();
    let before = own(&st.list);
    let (mut add, mut browse) = (false, false);
    let (list, list_ui, typed) = (&mut st.list, &mut st.list_ui, &mut st.place);
    let (top, bottom) = move_visual::pair(
        ui,
        trip,
        |ui| {
            let name = Some(count(list.len() as u64, t("carpeta", "folder"), t("carpetas", "folders")));
            add = Head { role: t("Desde", "From"), side: &free_from, glyph: icon::FOLDERS, name, empty: "", detail: &total, add: true }.show(ui);
            motion::swap(ui, "from", 2, |ui| folder_list::show(ui, list_ui, list, &targets, &rows, &places, editable));
        },
        |ui| {
            let name = name_of(&place).or_else(|| (!place.as_os_str().is_empty()).then(|| place.display().to_string()));
            let detail = t("Pulsa una carpeta de la lista para mandarla a otro sitio", "Press a folder on the list to send it somewhere else");
            Head { role: t("Hacia", "To"), side: &free_on(disks, &place), glyph: icon::FOLDER_PLUS, name, empty: t("Elige dónde guardarlas", "Choose where to keep them"), detail, add: false }.show(ui);
            browse = move_visual::path_field(ui, typed, r"D:\AppData");
        },
    );
    // El sitio que se acaba de elegir para una de ellas.
    for place in own(&st.list).into_iter().flatten().filter(|p| !before.iter().flatten().any(|b| b == p)) {
        st.remember_place(&place);
    }
    if add {
        let near = st.list.last().map_or_else(String::new, |i| i.source.display().to_string());
        st.pick_more(&near);
    }
    if browse {
        st.pick_dest();
    }
    let (from, to) = (drop_on(ui, top, Side::From), drop_on(ui, bottom, Side::To));
    drop_shortcuts(st, from, to);
    if st.many() && st.list.len() < 2 {
        st.settle();
    }
}

/// Lo que cuenta el recuadro. Devuelve lo que se pulsó dentro.
fn body(ui: &mut egui::Ui, st: &MoveState, inputs: &Inputs, cfg: &Settings, disks: &[Disk]) -> Option<Wish> {
    theme::unfold_still(ui, "restored", st.restored && !st.asking, |ui| {
        guide::line(
            ui,
            (yellow(), icon::CLOCK_COUNTER_CLOCKWISE),
            t("Faltaba esto por mover", "This was left to move"),
            t("PathShift se cerró antes de terminar. No se mueve nada hasta que pulses el botón.", "PathShift closed before finishing. Nothing moves until you press the button."),
        );
    });
    for note in &st.notes {
        note.show(ui);
    }
    if let Some(dest) = offer_master(ui, st, inputs) {
        return Some(Wish::Dest(dest));
    }
    match st.phase() {
        Phase::Moving(job) => show_progress(ui, job),
        Phase::Checking(job) => {
            ui.horizontal(|ui| {
                ui.add(egui::Spinner::new().size(theme::ICON));
                theme::status(ui, theme::colors().text, t("Permisos, espacio y programas abiertos", "Permissions, space and open programs"));
            });
            let seen = count(job.map_or(0, |j| j.progress.load(Ordering::Relaxed)), t("archivo", "file"), t("archivos", "files"));
            theme::help(ui, &tr!("{seen}. No se toca nada.", "{seen}. Nothing is touched."));
            ui.ctx().request_repaint_after(Duration::from_millis(100));
        }
        Phase::Asking(checked) => show_question(ui, checked),
        // Se cambió de idioma: los textos de entonces ya no están.
        Phase::Moved => {
            if st.notes.is_empty() {
                guide::line(ui, (green(), icon::CHECK_CIRCLE), &moved_title(Path::new(&st.source)), "");
            }
            return free_button(ui, &st.moved_op.iter().collect::<Vec<_>>(), st.freeing.as_ref());
        }
        Phase::Failed => {
            if let Some((steps, at)) = &st.stopped {
                part(ui, t("Dónde se paró", "Where it stopped"));
                step_list(ui, "stopped", steps, Some((*at, true)));
            }
        }
        Phase::Ended(ended) => {
            let left = st.list.iter().filter(|i| !ended.moved(&i.source)).count();
            for note in ended_notes(ended, left) {
                note.show(ui);
            }
            help::why_all(ui, ended.failures().iter().map(String::as_str));
            return free_button(ui, &ended.done().map(|(op, _)| op).collect::<Vec<_>>(), st.freeing.as_ref());
        }
        Phase::Planned(checked) if st.many() => return show_plans(ui, checked, disks, &st.unblock, cfg.expert).map(Wish::Unblock),
        Phase::Planned(checked) => return show_plan(ui, &checked.plans[0], inputs.opts, disks, &st.unblock, cfg.expert),
        Phase::Choosing => {
            if cfg.one_click() {
                guide::line(
                    ui,
                    (yellow(), icon::LIGHTNING),
                    t("Modo de un clic", "One-click mode"),
                    t("«Mover carpeta» no espera a la revisión: comprueba todo al empezar.", "«Move folder» does not wait for the check: it checks everything when it starts."),
                );
            }
            let names = [t("Elige la carpeta", "Choose the folder"), t("Elige dónde guardarla", "Choose where to keep it"), t("Pulsa «Mover carpeta»", "Press «Move folder»")];
            let chosen = st.many() || !st.source.trim().is_empty();
            guide::steps(ui, names, [chosen, chosen && !inputs.trips.is_empty()]);
            theme::help(
                ui,
                t(
                    "PathShift revisa todo solo y no mueve nada sin tu clic. Al mover queda un enlace y tus programas no notan el cambio.",
                    "PathShift checks everything by itself and moves nothing without your click. Moving leaves a link, so your programs do not notice.",
                ),
            );
        }
    }
    None
}

/// Con una sola carpeta: si ya hay una maestra con su nombre, ofrece guardarla ahí.
fn offer_master(ui: &mut egui::Ui, st: &MoveState, inputs: &Inputs) -> Option<PathBuf> {
    let source = Path::new(preflight::clean_path(&st.source));
    if st.many() || !matches!(st.phase(), Phase::Choosing | Phase::Checking(_) | Phase::Planned(_)) || inputs.trips.first().is_some_and(|t| t.master) {
        return None;
    }
    let root = Path::new(preflight::clean_path(&st.dest)).parent().unwrap_or(Path::new(""));
    let home = st.known.master_for(&name_of(source)?, root)?;
    guide::line(
        ui,
        (theme::colors().accent_hover, icon::FOLDERS),
        &tr!("Ya hay una carpeta maestra «{}»", "There is already a master folder «{}»", name_of(home).unwrap_or_default()),
        t("Puede ir ahí, junto a las que se llaman igual.", "It can go there, next to the ones with the same name."),
    );
    if !ui.add(theme::suggested(t("Meter ahí", "Put in there"))).clicked() {
        return None;
    }
    let item = Item { master: Some(batch::existing_master(&[], home)), ..Item::new(source) };
    batch::targets(&[item], Path::new("")).pop()
}

/// Una vez para todas: qué se mueve y adónde.
fn show_question(ui: &mut egui::Ui, checked: &Checked) {
    for (trip, _) in checked.ready() {
        guide::line(ui, (theme::colors().teal, icon::FOLDER), &name_of(&trip.source).unwrap_or_default(), &tr!("A {}", "To {}", trip.dest.display()));
    }
    let copied = checked.ready().any(|(_, p)| p.spec.as_ref().is_some_and(|s| !s.same_volume));
    let keeps = if !copied {
        t("Es el mismo disco: se mueve al instante y no libera espacio.", "It is the same drive: it moves instantly and frees no space.")
    } else if checked.inputs.opts.no_backups {
        t("Al terminar se quita el original (modo experto).", "The original is removed at the end (expert mode).")
    } else {
        t("El original se queda de respaldo y ocupa espacio hasta que lo liberes.", "The original stays as a backup and takes space until you free it.")
    };
    theme::help(ui, keeps);
    theme::help(ui, t("Cierra antes los programas que la usen. Si algo falla, vuelve a su sitio.", "First close the programs that use it. If something fails, it goes back to its place."));
}

/// Cómo quedará una lista: lo que falla, lo que está listo y los discos.
fn show_plans(ui: &mut egui::Ui, checked: &Checked, disks: &[Disk], unblock: &Unblock, expert: bool) -> Option<Want> {
    for (trip, plan) in checked.blocked() {
        let why = plan.checks.iter().find(|c| c.level == Level::Block).map_or("", |c| &c.msg);
        guide::line(ui, (red(), icon::WARNING_CIRCLE), &name_of(&trip.source).unwrap_or_default(), why);
        ui.push_id(&trip.source, |ui| help::why(ui, why));
    }
    let mut want = unblock.show(ui, checked.blocked().map(|(_, p)| p), expert);
    let ready: Vec<_> = checked.ready().collect();
    if ready.is_empty() {
        return want;
    }
    let title = if ready.len() == 1 { t("1 lista", "1 ready").to_owned() } else { tr!("{} listas", "{} ready", ready.len()) };
    guide::line(ui, (green(), icon::CHECK_CIRCLE), &title, t("Se mueven una por una y cada una se puede deshacer.", "They move one by one and each can be undone."));
    let mut seen: Vec<&str> = Vec::new();
    for c in ready.iter().flat_map(|(_, p)| &p.checks).filter(|c| c.level == Level::Warn) {
        let several = ready.len() > 1 && c.msg == preflight::close_first(false);
        let msg = if several { preflight::close_first(true) } else { &c.msg };
        if !seen.contains(&msg) {
            seen.push(msg);
            let (title, detail) = first_sentence(msg);
            guide::line(ui, (yellow(), icon::WARNING), title, detail);
            help::why(ui, msg);
        }
    }
    want = unblock.show(ui, ready.iter().map(|(_, p)| *p), expert).or(want);
    for d in disks {
        let arrives: u64 = ready.iter().filter_map(|(_, p)| p.space.as_ref()).filter(|s| s.dest_drive == d.letter).map(|s| s.bytes).sum();
        if arrives > 0 {
            ui.scope(|ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                let change = Change::Arrives(arrives);
                theme::help(ui, &tr!("{} quedan {} libres", "{} {} left free", d.letter, human_bytes(change.after(d))));
                move_visual::space_meter(ui, d, Some(change));
            });
        }
    }
    want
}
