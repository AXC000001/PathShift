use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui;

use crate::app::{lock, SharedJournal};
use crate::core::LinkKind;
use crate::core::journal::{Journal, Operation, Stage};
use crate::core::preflight::{BACKUP_SUFFIX, with_suffix};
use crate::core::safe_fs::test_util::{remove_empty, TempDir};
use crate::core::settings::{LinksOrder, Settings};
use crate::ui::{green, motion, theme};
use super::{Freeing, ManagerState, show};
use super::confirm::{Action, Confirm};
use super::job::start_job;
use super::list::{is_shown, Row, Shown, sort_rows, split};
use super::rows::show_history;
use super::totals::{Moved, moved_totals};

fn op(id: u64, source: &str, bytes: u64) -> Operation {
    Operation {
        id,
        source: source.into(),
        dest: format!(r"D:\{id}").into(),
        kind: LinkKind::Junction,
        same_volume: false,
        stage: Stage::Done,
        created_dirs: vec![],
        error: None,
        bytes,
        space_released: false,
        dest_volume: None,
        registered: false,
        in_master: false,
        backup_mark: None,
        spare_mark: None,
        home: None,
    }
}

#[test]
fn history_keeps_only_what_needs_nothing() {
    let stage = |id, s| {
        let mut o = op(id, r"C:\a", 1);
        o.stage = s;
        o
    };
    let ops = vec![
        (stage(1, Stage::Done), false),
        (stage(2, Stage::Undone), false),     // con sobrantes
        (stage(3, Stage::Undone), true),      // sobrantes de otra operación posterior
        (stage(4, Stage::Undone), false),     // limpia
        (stage(5, Stage::RolledBack), false),
        (stage(6, Stage::Copying), false),    // a medias: nunca se esconde
        (stage(7, Stage::RollbackFailed), false),
    ];
    let (rows, history) = split(ops, |o| if o.id == 4 { vec![] } else { vec![o.dest.clone()] });
    assert_eq!(rows.iter().map(|r| r.op.id).collect::<Vec<_>>(), [1, 2, 6, 7]);
    assert_eq!(history.iter().map(|o| o.id).collect::<Vec<_>>(), [3, 4, 5]);
}

#[test]
#[cfg_attr(not(windows), ignore = "etapa 5 (docs/linux.md)")]
fn the_list_can_be_sorted_and_filtered() {
    let row = |id, source: &str, dest: &str, bytes| {
        let mut o = op(id, source, bytes);
        o.dest = dest.into();
        Row { op: o, left: vec![] }
    };
    let list = || vec![row(4, r"C:\x\beta", r"E:\1", 5), row(3, r"C:\x\Alfa", r"D:\2", 9), row(2, r"C:\x\zeta", r"D:\3", 9)];
    for (order, expect) in [
        (LinksOrder::Recent, [4, 3, 2]),
        (LinksOrder::Name, [3, 4, 2]),
        (LinksOrder::Size, [3, 2, 4]),
        (LinksOrder::Drive, [3, 2, 4]),
    ] {
        let mut rows = list();
        sort_rows(&mut rows, order);
        assert_eq!(rows.iter().map(|r| r.op.id).collect::<Vec<_>>(), expect, "{order:?}");
    }

    let mut rows = list();
    rows[1].op.stage = Stage::RollbackFailed; // con problemas
    rows[2].op.stage = Stage::Undone; // solo ocupa espacio
    rows[2].left = vec![r"D:\3".into()];
    let ids = |shown| rows.iter().filter(|r| is_shown(r, shown, &HashMap::new(), r.op.id == 4)).map(|r| r.op.id).collect::<Vec<_>>();
    assert_eq!(ids(Shown::All), [4, 3, 2]);
    assert_eq!(ids(Shown::Problems), [3]);
    assert_eq!(ids(Shown::ToFree), [4, 2]);
}

#[test]
#[cfg_attr(not(windows), ignore = "etapa 5 (docs/linux.md)")]
fn totals_count_only_linked_moves_per_source_drive() {
    let mut undone = op(3, r"C:\c", 1000);
    undone.stage = Stage::Undone;
    let mut registered = op(4, r"C:\d", 1000);
    registered.registered = true;
    let mut same = op(5, r"C:\e", 1000);
    same.same_volume = true;
    let ops = [
        op(1, r"C:\a", 100),
        op(2, r"c:\b", 50),
        undone,
        registered,
        same,
        op(6, r"E:\f", 7),
    ];
    // Solo la operación 1 conserva su respaldo.
    let totals = moved_totals(&ops, |o| o.id == 1);
    assert_eq!(
        totals,
        vec![
            Moved { drive: "C:".into(), bytes: 150, folders: 2, pending: 100 },
            Moved { drive: "E:".into(), bytes: 7, folders: 1, pending: 0 },
        ]
    );
}

/// Lo que apunta un selector al elegir: con su flecha o en su lista.
type Pick = fn(&egui::Context);

/// La página, para pulsar lo que se lee en ella.
struct Bench {
    ctx: egui::Context,
    st: ManagerState,
    journal: SharedJournal,
    tmp: TempDir,
}

impl Bench {
    /// Enlaces de verdad, con su respaldo: (carpeta del enlace, nombre).
    fn new(links: &[(&str, &str)]) -> Self {
        let tmp = TempDir::new();
        let mut journal = Journal::open(tmp.path().join("journal.json")).unwrap();
        for (n, (home, name)) in links.iter().enumerate() {
            let (source, dest) = (tmp.path().join(home).join(name), tmp.path().join("Datos").join(format!("{home}-{name}")));
            std::fs::create_dir_all(&dest).unwrap();
            std::fs::create_dir_all(with_suffix(&source, BACKUP_SUFFIX)).unwrap();
            crate::core::safe_fs::test_util::link(&dest, &source).unwrap();
            journal.put(&Operation { source, dest, ..op(n as u64 + 1, "", 1 << 30) }).unwrap();
        }
        let ctx = egui::Context::default();
        theme::apply(&ctx);
        Self { ctx, st: ManagerState::default(), journal: Arc::new(std::sync::Mutex::new(journal)), tmp }
    }

    fn frame(&mut self, events: Vec<egui::Event>) -> Vec<(String, egui::Pos2)> {
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 1000.0));
        let out = self.ctx.clone().run(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| show(ui, &mut self.st, Some(&self.journal), &Settings::default(), &mut LinksOrder::Name));
        });
        let texts = out.shapes.iter().filter_map(|s| match &s.shape {
            egui::Shape::Text(t) => Some((t.galley.text().to_owned(), t.visual_bounding_rect().center())),
            _ => None,
        });
        texts.collect()
    }

    /// Lo de cada texto a los `times` segundos de elegir el orden `to`, tras apuntarlo con `pick`.
    fn sorted(&mut self, to: LinksOrder, pick: Pick, times: &[f64]) -> Vec<Vec<(String, egui::Pos2)>> {
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 1000.0));
        let start = self.ctx.input(|i| i.time) + 1.0;
        let mut frame = |time: f64, mut order: LinksOrder, pick: Option<Pick>| {
            let out = self.ctx.clone().run(egui::RawInput { screen_rect: Some(screen), time: Some(time), ..Default::default() }, |ctx| {
                motion::tests::pretend(ctx, crate::core::effects::Preset::Balanced, true);
                if let Some(pick) = pick {
                    pick(ctx);
                }
                egui::CentralPanel::default().show(ctx, |ui| show(ui, &mut self.st, Some(&self.journal), &Settings::default(), &mut order));
            });
            let texts = out.shapes.iter().rev().filter_map(|s| match &s.shape {
                egui::Shape::Text(t) => Some((t.galley.text().to_owned(), t.visual_bounding_rect().center())),
                _ => None,
            });
            texts.collect::<Vec<_>>()
        };
        (0..20).for_each(|n| _ = frame(start + f64::from(n) * 0.05, LinksOrder::Name, None));
        frame(start + 2.0, to, Some(pick));
        times.iter().map(|t| frame(start + 2.0 + t, to, None)).collect()
    }

    /// Lo que se lee cuando termina de moverse lo que se abre o se cierra.
    fn settled(&mut self) -> Vec<(String, egui::Pos2)> {
        (0..20).for_each(|_| _ = self.frame(vec![]));
        self.frame(vec![])
    }

    fn reads(&mut self, text: &str) -> bool {
        self.settled().iter().any(|(seen, _)| seen.contains(text))
    }

    fn press(&mut self, text: &str) {
        let texts = self.settled();
        let at = texts.iter().find(|(seen, _)| seen == text).unwrap_or_else(|| panic!("no sale «{text}»: {texts:?}")).1;
        self.click(at);
    }

    /// La casilla de la fila que empieza por `text`: está al principio de su línea.
    fn tick(&mut self, text: &str) {
        let texts = self.settled();
        let row = texts.iter().find(|(seen, _)| seen.starts_with(text)).unwrap_or_else(|| panic!("no sale «{text}»: {texts:?}")).1;
        let icon = texts.iter().filter(|(s, p)| s.chars().count() == 1 && (p.y - row.y).abs() < 20.0).map(|(_, p)| p.x).fold(f32::MAX, f32::min);
        self.click(egui::pos2(icon - 28.0, row.y + 8.0));
    }

    fn click(&mut self, at: egui::Pos2) {
        let button = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        self.frame(vec![egui::Event::PointerMoved(at)]);
        self.frame(vec![button(true)]);
        self.frame(vec![button(false)]);
    }

    fn change(&self, f: impl Fn(&Operation) -> Operation) {
        let ops: Vec<_> = lock(&self.journal).ops().iter().map(f).collect();
        lock(&self.journal).put_all(&ops).unwrap();
    }
}

/// Se pulsa lo que se lee: la fila se abre, solo una, y sus botones no la abren.
#[test]
fn a_row_opens_with_its_actions() {
    let mut b = Bench::new(&[("a", "Uno"), ("a", "Dos")]);
    b.press("Dos");
    assert_eq!(b.st.open, Some(2));
    b.press("Uno");
    assert_eq!(b.st.open, Some(1), "solo una a la vez");
    b.press("Uno");
    assert_eq!(b.st.open, None);
    b.press("Liberar espacio");
    assert!(b.st.open.is_none() && b.st.confirm.take().is_some_and(|c| c.action == Action::ReleaseSpace), "el botón es del botón");
    b.press("1.0 GB");
    assert!(b.st.open.is_some(), "se abre desde cualquier parte");
    b.press("Deshacer");
    assert!(b.st.confirm.take().is_some_and(|c| c.action == Action::Undo), "y antes de deshacer pregunta");
    // Solo lo guardado en una carpeta maestra ofrece renombrarla: en su grupo.
    assert!(!b.reads("Renombrar"));
    b.change(|o| Operation { in_master: true, ..o.clone() });
    b.press("Datos");
    assert!(b.reads("Renombrar"));
    b.st.rename.as_mut().unwrap().1 = "Otro".into();
    b.press("Renombrar");
    let c = b.st.confirm.take().unwrap();
    assert!(c.action == Action::Rename && c.target.unwrap() == b.tmp.path().join("Otro"));
    b.press("Deshacer las 2");
    assert!(b.st.confirm.take().is_some_and(|c| c.action == Action::UndoMany && c.many.len() == 2));
}

/// «Liberar todo» pasa a «Liberar seleccionados» y lleva solo lo marcado.
#[test]
fn the_history_folds_little_by_little_both_ways() {
    let ctx = egui::Context::default();
    let history = [op(1, r"C:\uno", 10), op(2, r"C:\dos", 10)];
    let mut time = 0.0;
    let mut frame = |events: Vec<egui::Event>| {
        time += 0.03;
        let mut tall = 0.0;
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0))),
            time: Some(time),
            events,
            ..Default::default()
        };
        let _ = ctx.run(input, |ctx| {
            egui::CentralPanel::default().frame(egui::Frame::none()).show(ctx, |ui| {
                show_history(ui, &mut None, &history, None);
                tall = ui.cursor().top();
            });
        });
        tall
    };
    let at = egui::pos2(40.0, 8.0);
    let press = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
    frame(vec![egui::Event::PointerMoved(at)]);
    let shut = frame(vec![]);
    let mut click = || {
        frame(vec![press(true)]);
        let mut all = vec![frame(vec![press(false)])];
        all.extend((0..25).map(|_| frame(vec![])));
        all
    };
    let (opening, closing) = (click(), click());
    let open = *opening.last().unwrap();
    assert!(open > shut + 40.0, "{opening:?}");
    assert!(opening.iter().any(|h| *h > shut + 5.0 && *h < open - 5.0), "{opening:?}");
    assert!(closing.iter().filter(|h| **h > shut + 5.0 && **h < open - 5.0).count() >= 2, "{closing:?}");
    assert!(closing.windows(2).all(|w| w[1] <= w[0] + 0.5) && closing.last() == Some(&shut), "{shut} {closing:?}");
}

/// Con la flecha llega de lado y desde la lista, de arriba o de abajo; lo de arriba no se mueve y las filas van juntas.
#[test]
fn another_order_arrives_from_where_it_was_chosen() {
    let picks: [(Pick, egui::Vec2); 4] = [
        (|c| motion::by_arrow(c, egui::Id::new("x"), true), egui::Vec2::RIGHT),
        (|c| motion::by_arrow(c, egui::Id::new("x"), false), egui::Vec2::LEFT),
        (|c| motion::by_list(c, true), egui::Vec2::DOWN),
        (|c| motion::by_list(c, false), egui::Vec2::UP),
    ];
    for (pick, from) in picks {
        let mut b = Bench::new(&[("a", "Alfa"), ("a", "Beta"), ("a", "Gama")]);
        let seen = b.sorted(LinksOrder::Recent, pick, &[0.05, 0.12, 0.2, 2.0]);
        let place = |n: usize, text: &str| seen[n].iter().find(|(s, _)| s == text).unwrap_or_else(|| panic!("no sale «{text}»: {:?}", seen[n])).1;
        assert!(place(3, "Gama").y < place(3, "Alfa").y, "la más reciente, arriba");
        let mut before = f32::MAX;
        for n in 0..3 {
            let far = ["Alfa", "Beta", "Gama"].map(|t| place(n, t) - place(3, t));
            // La página llega con un 3 % de zoom: eso se separan, y no una fila entera como si viajaran.
            assert!(far.iter().all(|f| (*f - far[0]).length() < 6.0), "{from:?}: juntas: {far:?}");
            let way = far[0].dot(from);
            assert!(way > 0.5 && way < before && (far[0] - way * from).length() < way / 2.0, "{from:?}: {far:?}");
            before = way;
            assert!((place(n, "Mostrar") - place(3, "Mostrar")).length() < 0.5, "el selector no se mueve");
        }
    }
}

/// Con muchos enlaces, los que quedan lejos no se dibujan, y la página mide y se lee igual.
#[test]
fn rows_far_from_view_only_leave_their_gap() {
    let names: Vec<String> = (0..60).map(|i| format!("Carpeta {i:02}")).collect();
    let links: Vec<(&str, &str)> = names.iter().map(|n| ("a", n.as_str())).chain([("a", "Zeta"), ("b", "Zeta")]).collect();
    let mut b = Bench::new(&links);
    let ctx = b.ctx.clone();
    let mut frame = |n: u32, wheel: f32| {
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 600.0));
        let mut events = vec![egui::Event::PointerMoved(egui::pos2(400.0, 400.0))];
        if wheel != 0.0 {
            events.push(egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: egui::vec2(0.0, wheel), modifiers: Default::default() });
        }
        let mut long = 0.0;
        let out = ctx.run(egui::RawInput { screen_rect: Some(screen), time: Some(f64::from(n) * 0.05), events, ..Default::default() }, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                show(ui, &mut b.st, Some(&b.journal), &Settings::default(), &mut LinksOrder::Name);
                long = theme::hidden(ui);
            });
        });
        let all: Vec<String> = out.shapes.iter().filter_map(|s| if let egui::Shape::Text(t) = &s.shape { Some(t.galley.text().to_owned()) } else { None }).collect();
        (all, long)
    };
    let reads = |all: &[String], name: &str| all.iter().any(|t| t == name);
    let (_, long) = frame(2, 0.0);
    let (some, same) = (3..40).map(|n| frame(n, 0.0)).last().unwrap();
    assert!(reads(&some, "Carpeta 00") && !reads(&some, "Carpeta 50"), "{some:?}");
    assert!((long - same).abs() < 1.0 && long > 2000.0, "mide igual: {long} {same}");
    let end = (40..80).map(|n| frame(n, -400.0)).last().unwrap();
    assert!(reads(&end.0, "Zeta") && reads(&end.0, "Carpeta 59") && !reads(&end.0, "Carpeta 05"), "{:?}", end.0);
    assert!((long - end.1).abs() < 1.0, "y al final también: {long} {}", end.1);
}

/// Lo que cambia en el disco con la página abierta se ve solo, sin parar el dibujo.
#[test]
fn what_changes_on_disk_shows_up_by_itself() {
    let mut b = Bench::new(&[("a", "Uno"), ("a", "Dos")]);
    b.frame(vec![]);
    let bak = with_suffix(&b.tmp.path().join("a").join("Uno"), BACKUP_SUFFIX);
    remove_empty(&bak);
    let seen = b.st.seen.as_mut().unwrap();
    assert!(seen.backup.contains(&1));
    seen.at = Instant::now().checked_sub(Duration::from_secs(61)).unwrap();
    let away = egui::RawInput { focused: false, ..Default::default() };
    let _ = b.ctx.clone().run(away, |ctx| b.st.look(ctx, b.journal.lock().unwrap().ops()));
    assert!(b.st.looking.is_none(), "con otra ventana delante no se mira");
    b.frame(vec![]);
    assert!(b.st.looking.is_some(), "se mira aparte");
    let limit = Instant::now() + Duration::from_secs(20);
    while b.st.looking.is_some() && Instant::now() < limit {
        std::thread::sleep(Duration::from_millis(5));
        b.frame(vec![]);
    }
    let seen = b.st.seen.as_ref().unwrap();
    assert!(!seen.backup.contains(&1) && seen.backup.contains(&2));
}

#[test]
#[cfg_attr(not(windows), ignore = "etapa 5 (docs/linux.md)")]
fn what_is_ticked_is_what_gets_freed() {
    let mut b = Bench::new(&[("a", "Google"), ("b", "Google"), ("a", "Juego"), ("a", "Roto")]);
    // El respaldo del que no funciona no se ofrece.
    remove_empty(&b.tmp.path().join(r"Datos\a-Roto"));
    let asked = |b: &mut Bench| b.st.confirm.take().map(|c| c.many.iter().map(|(o, _)| o.id).collect::<Vec<_>>());
    b.press("Liberar todo: 3.0 GB");
    assert!(asked(&mut b).is_some_and(|ids| ids.len() == 3 && !ids.contains(&4)));
    b.tick("Google");
    assert_eq!(b.st.picked, HashSet::from([1, 2]), "el grupo entero");
    assert!(b.st.groups.is_empty(), "la casilla no abre la fila");
    b.press("Liberar seleccionados: 2.0 GB");
    assert!(asked(&mut b).is_some_and(|ids| ids.len() == 2 && !ids.contains(&3)));
    b.press("Google");
    b.tick("Google, de");
    assert_eq!(b.st.picked.len(), 1);
    b.tick("Juego");
    assert_eq!(b.st.picked.len(), 2);
    b.press("Liberar 2");
    assert!(asked(&mut b).is_some_and(|ids| ids.len() == 2 && !ids.contains(&3)), "el del grupo no mira las casillas");
}

/// Los que ya no existen salen aparte y se quitan sin tocar nada más.
#[test]
#[cfg_attr(not(windows), ignore = "etapa 5 (docs/linux.md)")]
fn links_that_no_longer_exist_are_taken_off_the_list() {
    let mut b = Bench::new(&[("a", "Perdido"), ("a", "Conserva"), ("a", "Bien")]);
    let at = |b: &Bench, p: &str| b.tmp.path().join(p);
    for name in ["Perdido", "Conserva"] {
        crate::core::safe_fs::remove_link(&at(&b, &format!(r"a\{name}"))).unwrap();
        remove_empty(&at(&b, &format!(r"Datos\a-{name}")));
    }
    // El segundo todavía tiene su respaldo: no se ofrece quitarlo.
    remove_empty(&with_suffix(&at(&b, r"a\Perdido"), BACKUP_SUFFIX));
    assert!(b.reads("1 enlace ya no existe") && b.reads("Conserva"));
    assert!(!b.reads("Perdido"));
    b.press("1 enlace ya no existe");
    assert!(b.reads("Perdido"), "dice cuál es");
    b.press("Quitar de la lista");
    assert_eq!(lock(&b.journal).ops().iter().map(|o| o.id).collect::<Vec<_>>(), [2, 3]);
    assert!(!b.reads("ya no existe") && with_suffix(&at(&b, r"a\Conserva"), BACKUP_SUFFIX).is_dir());
}

/// Con varios, uno que falla no detiene a los demás y se dice cuál fue.
#[test]
#[cfg_attr(not(windows), ignore = "etapa 5 (docs/linux.md)")]
fn several_are_undone_even_if_one_fails() {
    let b = Bench::new(&[("a", "Uno"), ("a", "Dos"), ("a", "Tres")]);
    remove_empty(&b.tmp.path().join(r"Datos\a-Dos"));
    let many = lock(&b.journal).ops().iter().map(|o| (o.clone(), PathBuf::new())).collect();
    let job = start_job(&b.ctx, b.journal.clone(), &Confirm::many(Action::UndoMany, many).unwrap(), false);
    let done = job.rx.recv().unwrap().ok().unwrap();
    assert!(done.partial && done.text.contains("2 carpetas") && done.text.contains("Dos"), "{}", done.text);
    let stages: Vec<_> = lock(&b.journal).ops().iter().map(|o| o.stage).collect();
    assert_eq!(stages, [Stage::Undone, Stage::Done, Stage::Undone]);
}

/// «Liberar» desde «Mover carpeta»: la respuesta se da ahí, y no toca lo que se pregunta aquí.
#[test]
fn freeing_from_another_page_is_told_there() {
    let mut b = Bench::new(&[("Local", "Uno")]);
    let journal = b.journal.clone();
    assert!(b.st.ask_release(&journal, &[1]) && b.st.is_asking());
    assert!(b.st.freeing().is_none(), "todavía no se contestó");
    b.st.message = Some((green(), "listo".into()));
    b.st.confirm = None;
    assert!(matches!(b.st.freeing(), Some(Freeing::Done(_, text)) if text == "listo"));
    b.st.stop_telling();
    assert!(b.st.freeing().is_none());
    // Una pregunta de esta página sigue ahí aunque la otra hable de otra cosa.
    b.st.confirm = Confirm::release(lock(&journal).ops());
    b.st.stop_telling();
    assert!(b.st.is_asking());
    let busy = lock(&journal);
    assert!(!b.st.ask_release(&journal, &[1]), "con otra tarea en marcha no se puede");
    drop(busy);
}
