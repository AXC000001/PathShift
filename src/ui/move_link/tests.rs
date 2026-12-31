use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::{Duration, Instant};

use eframe::egui;
use egui_phosphor::regular as icon;

use crate::app::SharedJournal;
use crate::core::LinkKind;
use crate::core::batch::{self, Event, Finished, Trip, Watch};
use crate::core::journal::{Journal, Operation, Stage};
use crate::core::mover::MoveError;
use crate::core::preflight::{BACKUP_SUFFIX, Plan, Step, StepKind, with_suffix};
use crate::core::safe_fs::test_util::TempDir;
use crate::core::settings::{Settings, Shortcut};
use crate::ui::{green, theme};
use crate::ui::manager::Freeing;
use crate::ui::shortcuts::Side;
use super::{LastTrip, MoveState, PAUSE, Phase, ToLinks};
use super::check::Inputs;
use super::notes::moved_notes;
use super::now::now;
use super::page::show;
use super::plan::first_sentence;
use super::run::{Cargo, NOT_STARTED, RunJob};

/// La página en una ventana, para pulsar lo que se lee en ella.
struct Bench {
    ctx: egui::Context,
    st: MoveState,
    journal: SharedJournal,
    size: egui::Vec2,
    texts: Vec<(String, egui::Pos2)>,
    see_links: bool,
    /// Lo que se pidió liberar.
    to_free: Vec<u64>,
    cfg: Settings,
}

impl Bench {
    fn new(tmp: &TempDir, size: egui::Vec2, st: MoveState) -> Self {
        let ctx = egui::Context::default();
        theme::apply(&ctx);
        let journal = Journal::open(tmp.path().join("journal.json")).unwrap();
        let st = MoveState { kind: LinkKind::Junction, ..st };
        Self { ctx, st, journal: Arc::new(std::sync::Mutex::new(journal)), size, texts: vec![], see_links: false, to_free: vec![], cfg: Settings::default() }
    }

    fn frame(&mut self, events: Vec<egui::Event>) {
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, self.size);
        let out = self.ctx.clone().run(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                match show(ui, &mut self.st, Some(&self.journal), &self.cfg, &[]) {
                    Some(ToLinks::See) => self.see_links = true,
                    Some(ToLinks::Free(ids)) => self.to_free = ids,
                    None => {}
                }
            });
        });
        let seen = out.shapes.iter().filter_map(|s| match &s.shape {
            egui::Shape::Text(t) => Some((t.galley.text().to_owned(), t.visual_bounding_rect().center())),
            _ => None,
        });
        self.texts = seen.collect();
    }

    fn reads(&self, text: &str) -> bool {
        self.texts.iter().any(|(seen, _)| seen.contains(text))
    }

    /// Hasta que nada se mueve.
    fn rest(&mut self) {
        (0..25).for_each(|_| self.frame(vec![]));
    }

    /// Espera a que se cumpla algo.
    fn wait(&mut self, what: &str, ok: impl Fn(&Self) -> bool) {
        let limit = Instant::now() + Duration::from_secs(20);
        loop {
            self.frame(vec![]);
            self.frame(vec![]);
            if ok(self) {
                return;
            }
            assert!(Instant::now() < limit, "no llega «{what}»: {:?}", self.texts);
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Espera a que termine de revisar.
    fn checked(&mut self) {
        self.wait("revisado", |b| matches!(b.st.phase(), Phase::Planned(_)));
        // El texto nuevo tarda un poco en verse.
        self.rest();
    }

    /// Espera a que se lea `text` y lo pulsa (si está dos veces, el de encima).
    fn press(&mut self, text: &str) {
        self.wait(text, |b| b.texts.iter().any(|(seen, _)| seen == text));
        // Como cualquiera: cuando el botón deja de moverse.
        let place = |b: &Self| b.texts.iter().rev().find(|(seen, _)| seen == text).map(|t| t.1);
        let mut at = place(self);
        for _ in 0..60 {
            self.frame(vec![]);
            let last = std::mem::replace(&mut at, place(self));
            if at.is_some() && at == last {
                break;
            }
        }
        self.click(at.unwrap());
    }

    fn click(&mut self, at: egui::Pos2) {
        let button = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        self.frame(vec![egui::Event::PointerMoved(at)]);
        self.frame(vec![button(true)]);
        self.frame(vec![button(false)]);
    }
}

fn folder(tmp: &TempDir, name: &str) -> PathBuf {
    let dir = tmp.path().join(name);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("dato.txt"), "hola").unwrap();
    dir
}

fn is_link(path: &Path) -> bool {
    std::fs::read_link(path).is_ok()
}

const WIDE: egui::Vec2 = egui::vec2(1000.0, 700.0);

/// De principio a fin, a clics y con una carpeta de verdad: en ventana ancha y en estrecha.
#[test]
#[cfg_attr(not(windows), ignore = "etapa 5 (docs/linux.md)")]
fn a_folder_is_moved_by_pressing_what_the_page_says() {
    for size in [WIDE, egui::vec2(700.0, 460.0)] {
        let tmp = TempDir::new();
        let (source, dest) = (folder(&tmp, "Origen"), tmp.path().join("Destino"));
        let mut b = Bench::new(&tmp, size, MoveState { source: source.display().to_string(), dest: dest.display().to_string(), ..Default::default() });
        b.checked();
        b.press("Mover carpeta");
        assert!(!is_link(&source), "antes pregunta");
        b.press("Volver");
        b.press("Mover carpeta");
        b.press("Sí, mover");
        b.press("Ver en Mis enlaces");
        assert!(b.see_links && is_link(&source));
        assert_eq!(std::fs::read_to_string(dest.join("dato.txt")).unwrap(), "hola");
        // Se elige otra carpeta, pulsando antes «Mover otra carpeta» o no.
        if size.x > 800.0 {
            b.press("Mover otra carpeta");
            assert!(b.st.source.is_empty() && b.st.notes.is_empty());
        }
        let other = folder(&tmp, "Segunda");
        b.st.source = other.display().to_string();
        b.checked();
        assert_eq!(b.st.dest, tmp.path().join("Segunda").display().to_string(), "al lado, no dentro de la anterior");
        // Lo mismo si se escribe una carpeta que ya existe como sitio donde guardar.
        let place = tmp.path().join("Sitio");
        std::fs::create_dir(&place).unwrap();
        b.st.dest = place.display().to_string();
        b.checked();
        assert_eq!(b.st.result.as_ref().unwrap().trips[0].dest, place.join("Segunda"));
        b.press("Mover carpeta");
        b.press("Sí, mover");
        b.wait("movida", |b| matches!(b.st.phase(), Phase::Moved));
        b.st.source = tmp.path().join("Tercera").display().to_string();
        b.frame(vec![]);
        assert_eq!(b.st.dest, place.join("Tercera").display().to_string());
    }
}

/// Donde se guardó algo queda como atajo temporal, hasta que pasa a ser uno del usuario.
#[test]
#[cfg_attr(not(windows), ignore = "etapa 5 (docs/linux.md)")]
fn used_places_become_temporary_shortcuts() {
    let tmp = TempDir::new();
    let (source, place) = (folder(&tmp, "Origen"), tmp.path().join("Sitio"));
    let mut b = Bench::new(&tmp, WIDE, MoveState { source: source.display().to_string(), dest: place.join("Origen").display().to_string(), ..Default::default() });
    b.checked();
    assert!(b.st.temp_shortcuts(&[]).is_empty(), "todavía no se usó");
    b.press("Mover carpeta");
    b.press("Sí, mover");
    b.wait("movida", |b| matches!(b.st.phase(), Phase::Moved));
    assert_eq!(b.st.temp_shortcuts(&[]), [Shortcut::new(place.clone())]);
    // Los últimos, sin repetir.
    for n in ["a", "b", "A", "c"] {
        b.st.remember_place(&tmp.path().join(n));
    }
    let names = |l: Vec<Shortcut>| l.into_iter().map(|s| s.name).collect::<Vec<_>>();
    assert_eq!(names(b.st.temp_shortcuts(&[])), ["Sitio", "a", "b", "c"]);
    b.st.remember_place(&tmp.path().join("d"));
    assert_eq!(names(b.st.temp_shortcuts(&[Shortcut::new(tmp.path().join("B"))])), ["a", "c", "d"]);
}

/// Los archivos sueltos se avisan y las carpetas entran igual.
#[test]
fn loose_files_are_named() {
    let tmp = TempDir::new();
    let dirs = [folder(&tmp, "Una"), folder(&tmp, "Otra")];
    let file = dirs[0].join("dato.txt");
    let mut st = MoveState::default();
    st.add_sources(&[dirs[0].clone(), file.clone(), dirs[1].clone(), dirs[0].clone(), file]);
    assert_eq!(st.list.len(), 2);
    assert!(st.notes[0].title.starts_with("dato.txt y 1 más"), "{}", st.notes[0].title);
}

/// En «Listo» se ofrece liberar mientras el respaldo siga ahí.
#[test]
#[cfg_attr(not(windows), ignore = "etapa 5 (docs/linux.md)")]
fn the_backup_can_be_freed_from_the_done_screen() {
    let tmp = TempDir::new();
    let source = folder(&tmp, "Origen");
    let mut b = Bench::new(&tmp, WIDE, MoveState { source: source.display().to_string(), dest: tmp.path().join("Destino").display().to_string(), ..Default::default() });
    b.checked();
    b.press("Mover carpeta");
    b.press("Sí, mover");
    b.wait("movida", |b| matches!(b.st.phase(), Phase::Moved));
    assert!(!b.reads("Liberar"), "en el mismo disco no hay respaldo");
    // Como si viniera de otro disco.
    let bak = with_suffix(&source, BACKUP_SUFFIX);
    std::fs::create_dir(&bak).unwrap();
    let op = Operation { same_volume: false, bytes: 1 << 30, ..b.st.moved_op.clone().unwrap() };
    b.st.notes = moved_notes(&op, None, false);
    b.st.moved_op = Some(op);
    b.press("Liberar 1.0 GB");
    assert!(!b.see_links && b.to_free.len() == 1 && b.reads("Falta recuperar"), "no se va de la página");
    assert!(b.st.set_freeing(Some(Freeing::Working)));
    b.rest();
    assert!(b.reads("Liberando espacio") && !b.reads("Liberar 1.0 GB"));
    crate::core::safe_fs::test_util::remove_empty(&bak);
    b.st.set_freeing(Some(Freeing::Done(green(), "Espacio liberado. Ya está.".into())));
    b.rest();
    assert!(b.reads("Espacio liberado"));
    assert!(!b.reads("Liberar") && !b.reads("Falta recuperar"));
}

/// Un programa abierto dentro: se cierra desde aquí y la página se da cuenta sola.
#[test]
#[cfg_attr(not(windows), ignore = "etapa 5 (docs/linux.md)")]
fn a_program_in_the_way_is_closed_from_the_page() {
    for many in [false, true] {
        let tmp = TempDir::new();
        let (source, place) = (folder(&tmp, "Origen"), tmp.path().join("Sitio"));
        let mut child = crate::core::sys::processes::test_util::run_inside(&source, "estorba.exe");
        let mut b = Bench::new(&tmp, WIDE, MoveState::default());
        b.st.use_shortcut(Side::To, &place);
        b.st.add_sources(&[source]);
        if many {
            b.st.add_sources(&[folder(&tmp, "Libre")]);
        }
        b.checked();
        assert!(b.reads("Hay algo que resolver"));
        // El nombre lo pone Windows, en su idioma.
        b.wait("botón", |b| b.texts.iter().any(|(seen, _)| seen.starts_with("Cerrar ")));
        let button = b.texts.iter().find(|(seen, _)| seen.starts_with("Cerrar ")).unwrap().0.clone();
        b.press(&button);
        b.wait("sin ventana", |b| b.reads("no tiene ninguna ventana"));
        // Con niñera también: sin ventana no hay otra forma.
        b.press("Forzar cierre");
        assert!(child.try_wait().unwrap().is_none(), "antes pregunta");
        b.press("No, dejarlo");
        b.press(&button);
        b.press("Forzar cierre");
        b.press("Cerrar de golpe");
        child.wait().unwrap();
        b.wait("revisado solo", |b| matches!(b.st.phase(), Phase::Planned(c) if c.plans.iter().all(Plan::can_execute)));
        assert!(!b.reads("estorba.exe"));
    }
}

/// Al abrirse como administrador, la ventana nueva sigue con lo elegido.
#[test]
fn the_new_window_gets_what_was_chosen() {
    let tmp = TempDir::new();
    let file = tmp.path().join("pending.json");
    let sources = [folder(&tmp, "Una"), folder(&tmp, "Otra")];
    let mut st = MoveState { pending: Some(file.clone()), kind: LinkKind::Junction, ..Default::default() };
    st.use_shortcut(Side::To, &tmp.path().join("Sitio"));
    st.add_sources(&sources);
    let inputs = st.inputs(&Settings::default());
    st.hand_over(&inputs, true).unwrap();
    let mut new = MoveState::default();
    new.remember_in(Some(file.clone()));
    assert!(!new.restored && new.inputs(&Settings::default()).trips == inputs.trips);
    // Si el usuario dijo que no, no queda nada apuntado.
    st.hand_over(&inputs, true).unwrap();
    st.hand_over(&inputs, false).unwrap();
    let mut new = MoveState::default();
    new.remember_in(Some(file));
    assert!(!new.many());
}

/// Varias, con una que no puede ir: las demás se mueven y luego se sigue con la que falta.
#[test]
#[cfg_attr(not(windows), ignore = "etapa 5 (docs/linux.md)")]
fn several_folders_are_moved_in_one_go() {
    for size in [WIDE, egui::vec2(700.0, 460.0)] {
        let tmp = TempDir::new();
        let sources = [r"a\Google", r"b\Google", "Discord", "Abierta"].map(|n| folder(&tmp, n));
        let mut b = Bench::new(&tmp, size, MoveState::default());
        let place = tmp.path().join("Sitio");
        b.st.add_sources(&sources[..1]);
        assert!(!b.st.many() && b.st.source == sources[0].display().to_string());
        b.st.use_shortcut(Side::To, &place);
        b.st.add_sources(&sources);
        assert_eq!(b.st.list.len(), 4, "la que ya estaba no se repite");
        assert_eq!(b.st.place, place.display().to_string());
        let held = std::fs::File::open(sources[3].join("dato.txt")).unwrap();
        b.press("Mover las 3 listas");
        assert!(b.reads("dato.txt") || size.x < 800.0, "dice qué la tiene abierta: {:?}", b.texts);
        b.press("Sí, mover");
        b.wait("fin", |b| b.st.ended.is_some());
        assert!(sources[..3].iter().all(|s| is_link(s)) && !is_link(&sources[3]));
        for name in ["Google a", "Google b", "Discord"] {
            assert!(place.join(name).join("dato.txt").exists(), "{name}");
        }
        drop(held);
        // Solo queda una: vuelve la página de siempre, con su sitio.
        b.press("Seguir con las que faltan");
        assert!(!b.st.many());
        assert_eq!(b.st.dest, place.join("Abierta").display().to_string());
        b.checked();
        b.press("Mover carpeta");
        b.press("Sí, mover");
        b.wait("movida", |b| matches!(b.st.phase(), Phase::Moved));
        assert!(is_link(&sources[3]));
        // Lo siguiente empieza de cero, en el mismo sitio.
        b.st.add_sources(&[folder(&tmp, "Otra")]);
        b.frame(vec![]);
        assert_eq!((b.st.many(), b.st.dest.clone()), (false, place.join("Otra").display().to_string()));
    }
}

#[test]
#[cfg_attr(not(windows), ignore = "etapa 5 (docs/linux.md)")]
fn each_folder_can_have_its_own_place_and_name() {
    let tmp = TempDir::new();
    let (one, two) = (folder(&tmp, "Uno"), folder(&tmp, "Dos"));
    let mut b = Bench::new(&tmp, egui::vec2(1000.0, 900.0), MoveState::default());
    b.cfg.shortcuts_to = vec![crate::core::settings::Shortcut::new(tmp.path().join("Otro sitio"))];
    b.st.add_sources(&[one.clone(), two.clone()]);
    b.frame(vec![]);
    assert!(b.st.inputs(&b.cfg.clone()).trips.is_empty(), "falta decir dónde");
    b.st.save_in(tmp.path().join("Sitio"));
    b.checked();
    for grid in [false, true] {
        b.cfg.interface.shortcuts_grid = grid;
        b.st.list[1].folder = None;
        // Se pulsa la fila en cualquier parte, también en su flecha (la última es la de abajo);
        // al terminar de abrirse, el sitio.
        b.press(if grid { icon::CARET_DOWN } else { "Dos" });
        b.wait("abierta", |b| b.reads("Nombre ahí"));
        (0..20).for_each(|_| b.frame(vec![]));
        b.press("Otro sitio");
        assert_eq!(b.st.list[1].folder, Some(tmp.path().join("Otro sitio")), "cuadrícula: {grid}");
        b.wait("cerrada: un clic aplica y cierra", |b| !b.reads("Nombre ahí"));
    }
    b.st.list[1].name = Some("Chat".into());
    b.checked();
    let dests: Vec<_> = b.st.result.as_ref().unwrap().trips.iter().map(|t| t.dest.clone()).collect();
    assert_eq!(dests, [tmp.path().join(r"Sitio\Uno"), tmp.path().join(r"Otro sitio\Chat")]);
    // Al quitar la primera, la que queda conserva su sitio y su nombre.
    b.st.list.remove(0);
    b.st.settle();
    b.frame(vec![]);
    assert_eq!((b.st.source.clone(), b.st.dest.clone()), (two.display().to_string(), tmp.path().join(r"Otro sitio\Chat").display().to_string()));
}

/// Dos que se llaman igual, juntas en una maestra; la que falla va luego a la misma, y otra
/// más adelante también se ofrece.
#[test]
#[cfg_attr(not(windows), ignore = "etapa 5 (docs/linux.md)")]
fn folders_with_the_same_name_can_share_a_master_folder() {
    let tmp = TempDir::new();
    let sources = [r"a\Google", r"b\Google", "Discord"].map(|n| folder(&tmp, n));
    let place = tmp.path().join("Sitio");
    let mut b = Bench::new(&tmp, egui::vec2(1000.0, 1000.0), MoveState::default());
    b.st.add_sources(&sources);
    b.st.save_in(place.clone());
    b.press("Juntar");
    b.checked();
    let dests = |b: &Bench| b.st.result.as_ref().unwrap().trips.iter().map(|t| (t.dest.strip_prefix(&place).unwrap().display().to_string(), t.master)).collect::<Vec<_>>();
    let row = |d: &str, m| (d.to_owned(), m);
    assert_eq!(dests(&b), [row(r"Google\Google a", true), row(r"Google\Google b", true), row("Discord", false)]);
    assert!(b.reads("2 carpetas dentro") && !b.reads("Suelta, con"), "una línea, sin abrir");
    // «+ Agregar» de la maestra ofrece antes las sueltas de la lista.
    b.press(&format!("{}  Agregar", icon::PLUS));
    b.wait("abierto", |b| b.reads("Elegir otra carpeta…"));
    (0..20).for_each(|_| b.frame(vec![]));
    // La primera es la que se ofrece; la otra, su fila.
    let at = b.texts.iter().find(|(s, _)| s == "Discord").unwrap().1;
    b.click(at);
    b.checked();
    assert_eq!(dests(&b)[2], row(r"Google\Discord", true));
    let held = std::fs::File::open(sources[1].join("dato.txt")).unwrap();
    b.st.check_again();
    b.press("Mover las 2 listas");
    b.press("Sí, mover");
    b.wait("fin", |b| b.st.ended.is_some());
    drop(held);
    b.press("Seguir con las que faltan");
    assert_eq!(b.st.dest, place.join(r"Google\Google b").display().to_string(), "a la misma, aunque ya exista");
    b.checked();
    b.press("Mover carpeta");
    b.press("Sí, mover");
    b.wait("movida", |b| matches!(b.st.phase(), Phase::Moved));
    assert!(b.journal.lock().unwrap().ops().iter().all(|o| o.master() == Some(&place.join("Google"))));
    // Otra carpeta va al lado, no dentro; si se llama igual, se ofrece.
    b.st.add_sources(&[folder(&tmp, r"c\Google")]);
    b.frame(vec![]);
    assert_ne!(b.st.dest, place.join(r"Google\Google c").display().to_string(), "nunca sola");
    b.press("Meter ahí");
    assert_eq!(b.st.dest, place.join(r"Google\Google c").display().to_string());
    b.checked();
    assert!(b.st.result.as_ref().unwrap().trips[0].master && !b.reads("Meter ahí"));
    // Al añadir otra, esa sigue en la maestra y la nueva no.
    b.st.add_sources(&[folder(&tmp, "Fotos")]);
    b.checked();
    assert_eq!(dests(&b), [row(r"Google\Google c", true), row("Fotos", false)]);
}

#[test]
#[cfg_attr(not(windows), ignore = "etapa 5 (docs/linux.md)")]
fn a_folder_dropped_on_a_master_goes_inside() {
    let tmp = TempDir::new();
    let sources = [r"a\Google", r"b\Google"].map(|n| folder(&tmp, n));
    let mut b = Bench::new(&tmp, egui::vec2(1000.0, 900.0), MoveState::default());
    b.st.save_in(tmp.path().join("Sitio"));
    b.st.add_sources(&sources);
    b.press("Juntar");
    b.wait("maestra", |b| b.reads("2 carpetas dentro"));
    b.rest();
    let at = b.texts.iter().find(|(s, _)| s == "2 carpetas dentro").unwrap().1;
    assert_eq!(b.st.master_at(at).unwrap().1, "Google");
    b.st.drop_sources(&[folder(&tmp, "Drive")], Some(at));
    b.st.drop_sources(&[folder(&tmp, "Suelta")], None);
    b.frame(vec![]);
    let inside: Vec<bool> = b.st.list.iter().map(|i| i.master.is_some()).collect();
    assert_eq!(inside, [true, true, true, false]);
    // Se cambia el nombre y se deshace la maestra.
    b.wait("abierta", |b| b.reads("Dejarlas sueltas"));
    (0..20).for_each(|_| b.frame(vec![]));
    b.press("Dejarlas sueltas");
    b.frame(vec![]);
    assert!(b.st.list.iter().all(|i| i.master.is_none()) && !b.reads("se llaman «Google»"), "no insiste: {:?}", b.texts);
}

#[test]
fn what_was_left_comes_back_as_it_was() {
    let tmp = TempDir::new();
    let (one, two) = (folder(&tmp, "Uno"), folder(&tmp, "Dos"));
    let file = tmp.path().join(batch::PENDING);
    let trip = |source: &Path, dest: &str| Trip { source: source.to_path_buf(), dest: tmp.path().join(dest), master: false };
    let write = |trips: &[Trip]| {
        let text = serde_json::json!({ "kind": LinkKind::Junction, "trips": trips });
        std::fs::write(&file, text.to_string()).unwrap();
    };
    let three = folder(&tmp, "Tres");
    let trips = [trip(&one, r"Sitio\Uno"), trip(&two, r"Otro\Chat"), Trip { master: true, ..trip(&three, r"Sitio\Juntas\Tres") }];
    write(&trips);
    let mut b = Bench::new(&tmp, WIDE, MoveState::default());
    b.st.remember_in(Some(file.clone()));
    b.checked();
    assert_eq!(b.st.result.as_ref().unwrap().trips, trips);
    assert!(b.reads("Faltaba esto por mover") && !is_link(&one), "no se mueve sin permiso");
    write(&trips[1..2]);
    let mut b = Bench::new(&tmp, WIDE, MoveState::default());
    b.st.remember_in(Some(file));
    b.checked();
    assert_eq!(b.st.result.as_ref().unwrap().trips, trips[1..2]);
}

/// Tras un fallo se queda explicado; no se vuelve a revisar hasta que se cambie o se pida.
#[test]
#[cfg_attr(not(windows), ignore = "etapa 5 (docs/linux.md)")]
fn a_failure_stays_on_screen() {
    let tmp = TempDir::new();
    let source = folder(&tmp, "Origen");
    let dest = tmp.path().join("Destino");
    let mut b = Bench::new(&tmp, WIDE, MoveState { source: source.display().to_string(), dest: dest.display().to_string(), ..Default::default() });
    b.checked();
    b.press("Mover carpeta");
    let held = std::fs::File::open(source.join("dato.txt")).unwrap();
    b.press("Sí, mover");
    b.wait("fallo", |b| matches!(b.st.phase(), Phase::Failed));
    std::thread::sleep(PAUSE);
    b.frame(vec![]);
    b.frame(vec![]);
    assert!(matches!(b.st.phase(), Phase::Failed) && b.st.notes.len() == 1 && !is_link(&source));
    drop(held);
    b.press("Volver a revisar");
    b.checked();
    assert!(b.st.notes.is_empty());
}

#[test]
fn progress_counts_the_folder_and_the_whole_list() {
    let cargo = [100, 0, 300].map(|bytes| Cargo { trip: Trip { source: r"C:\X".into(), dest: r"D:\X".into(), master: false }, bytes, same_volume: bytes == 0, steps: vec![] });
    let watch = Arc::new(Watch::default());
    watch.copied.store(250, Ordering::Relaxed);
    let inputs = Inputs { trips: vec![], kind: LinkKind::Junction, opts: Default::default(), data: vec![] };
    let job = RunJob { inputs, rx: mpsc::channel().1, watch, step: Arc::new(AtomicU8::new(1)), kind: Arc::new(AtomicU8::new(NOT_STARTED)), cargo: cargo.into(), at: 2, ends: vec![None, None, None], rate: RefCell::default(), off: Cell::default(), asking: false };
    assert_eq!((job.part(), job.part_now()), (Some(0.625), Some(0.5)));
    // Al comprobar la copia sigue el total, pero no lo de esa carpeta.
    job.step.store(2, Ordering::Relaxed);
    assert_eq!((job.part(), job.part_now()), (Some(0.625), None));
}

#[test]
fn cancelling_is_offered_only_while_it_copies() {
    let cargo = [100, 200].map(|bytes| Cargo { trip: Trip { source: r"C:\X".into(), dest: r"D:\X".into(), master: false }, bytes, same_volume: false, steps: vec![] });
    let inputs = Inputs { trips: vec![], kind: LinkKind::Junction, opts: Default::default(), data: vec![] };
    let job = RunJob { inputs: inputs.clone(), rx: mpsc::channel().1, watch: Arc::default(), step: Arc::default(), kind: Arc::default(), cargo: cargo.into(), at: 0, ends: vec![None, None], rate: RefCell::default(), off: Cell::default(), asking: false };
    let mut st = MoveState { run: Some(job), ..Default::default() };
    let texts = |st: &MoveState| {
        let now = now(st, &inputs, true, &Settings::default());
        (now.title, now.buttons.iter().map(|b| b.text.to_string()).collect::<Vec<_>>())
    };
    let step = |st: &MoveState, n: u8| st.run.as_ref().unwrap().step.store(n, Ordering::Relaxed);
    assert_eq!(texts(&st).1, ["Parar después de esta"], "revisando aún no hay copia");
    for n in [1, 2] {
        step(&st, n);
        assert_eq!(texts(&st).1, ["Parar después de esta", "Cancelar"]);
    }
    st.run.as_mut().unwrap().asking = true;
    assert_eq!(texts(&st), ("¿Cancelar?", vec!["Cancelar".to_owned(), "Seguir copiando".to_owned()]));
    // La copia acabó mientras se pensaba: ya no se pregunta.
    st.run.as_ref().unwrap().watch.cancel.close().unwrap();
    assert_eq!(texts(&st), ("Moviendo", vec!["Parar después de esta".to_owned()]));
    assert!(st.run.as_ref().unwrap().nearly());
    let job = st.run.as_ref().unwrap();
    job.watch.cancel.reset();
    assert!(job.watch.cancel.ask());
    assert_eq!(texts(&st), ("Cancelando…", vec![]));
}

#[test]
#[cfg_attr(not(windows), ignore = "etapa 5 (docs/linux.md)")]
fn a_cancelled_one_says_that_nothing_moved() {
    let (tx, rx) = mpsc::channel();
    let trip = Trip { source: r"C:\Datos\X".into(), dest: r"D:\X".into(), master: false };
    let inputs = Inputs { trips: vec![trip.clone()], kind: LinkKind::Junction, opts: Default::default(), data: vec![] };
    let cargo = vec![Cargo { trip, bytes: 1, same_volume: false, steps: vec![] }];
    let job = RunJob { inputs: inputs.clone(), rx, watch: Arc::default(), step: Arc::default(), kind: Arc::default(), cargo, at: 0, ends: vec![None], rate: RefCell::default(), off: Cell::default(), asking: true };
    let mut st = MoveState { run: Some(job), source: r"C:\Datos\X".into(), ..Default::default() };
    tx.send(Event::Done(0, Err(MoveError::Cancelled))).unwrap();
    drop(tx);
    st.poll_run();
    let now = now(&st, &inputs, true, &Settings::default());
    assert_eq!((now.title, now.short.0.as_str()), ("Cancelado", "No se movió nada"));
    assert!(now.short.1.starts_with("X sigue en su sitio") && st.stopped.is_none());
}

#[test]
fn the_pc_is_turned_off_only_if_everything_went_well() {
    let ok = |id| {
        let op = Operation { id, source: r"C:\X".into(), dest: r"D:\X".into(), kind: LinkKind::Junction, same_volume: false, stage: Stage::Done, created_dirs: vec![], error: None, bytes: 1, space_released: false, dest_volume: None, registered: false, in_master: false, backup_mark: None, spare_mark: None, home: None };
        Some(Ok((op, None)))
    };
    let run = |asked: bool, ends: Vec<Option<Finished>>| {
        let cargo = ends.iter().map(|_| Cargo { trip: Trip { source: r"C:\X".into(), dest: r"D:\X".into(), master: false }, bytes: 1, same_volume: false, steps: vec![] }).collect();
        let inputs = Inputs { trips: vec![], kind: LinkKind::Junction, opts: Default::default(), data: vec![] };
        let job = RunJob { inputs, rx: mpsc::channel().1, watch: Arc::default(), step: Arc::default(), kind: Arc::default(), cargo, at: 0, ends, rate: RefCell::default(), off: Cell::new(asked), asking: false };
        let mut st = MoveState { run: Some(job), ..Default::default() };
        st.poll_run();
        assert!(st.run.is_none());
        (st.take_off_due(), st.take_off_due())
    };
    assert_eq!(run(true, vec![ok(1), ok(2)]), (true, false), "una sola vez");
    assert!(!run(false, vec![ok(1)]).0, "no se pidió");
    assert!(!run(true, vec![Some(Err(MoveError::Cancelled))]).0);
    assert!(!run(true, vec![ok(1), Some(Err(MoveError::Cancelled))]).0);
    assert!(!run(true, vec![ok(1), None]).0, "se paró antes de la segunda");
}

#[test]
fn the_steps_are_ticked_as_the_engine_goes() {
    use StepKind::*;
    let steps = |kinds: &[StepKind]| kinds.iter().map(|k| Step { kind: *k, title: format!("{k:?}"), detail: String::new() }).collect::<Vec<_>>();
    let trip = Trip { source: r"C:\X".into(), dest: r"D:\X".into(), master: false };
    let job = |kinds: &[StepKind]| RunJob {
        inputs: Inputs { trips: vec![], kind: LinkKind::Junction, opts: Default::default(), data: vec![] },
        rx: mpsc::channel().1,
        watch: Arc::default(),
        step: Arc::default(),
        kind: Arc::new(AtomicU8::new(NOT_STARTED)),
        cargo: vec![Cargo { trip: trip.clone(), bytes: 1, same_volume: false, steps: steps(kinds) }],
        at: 0,
        ends: vec![None],
        rate: RefCell::default(), off: Cell::default(),
        asking: false,
    };
    let seen = |job: &RunJob, stages: &[Stage]| {
        let mut out = vec![job.steps().1];
        for s in stages {
            if let Some(kind) = StepKind::of(*s) {
                job.kind.store(kind as u8, Ordering::Relaxed);
            }
            out.push(job.steps().1);
        }
        out
    };
    // A otro disco, sin tener que crear la carpeta.
    let other = job(&[Copy, Check, Aside, Link, CheckLink, Original]);
    let all = [Stage::Copying, Stage::Verifying, Stage::RenamingCopy, Stage::SettingAside, Stage::Linking, Stage::VerifyingLink, Stage::Done];
    assert_eq!(seen(&other, &all), [0, 0, 1, 1, 2, 3, 4, 5]);
    // En el mismo disco, hasta el final: todos hechos.
    let same = job(&[Folder, Copy, Link, CheckLink]);
    assert_eq!(seen(&same, &[Stage::CreatingParent, Stage::Moving, Stage::Linking, Stage::VerifyingLink, Stage::Done]), [0, 0, 1, 2, 3, 4]);
    // Al volver atrás, sigue señalado el que falló.
    let bad = job(&[Copy, Check, Aside, Link, CheckLink, Original]);
    assert_eq!(seen(&bad, &[Stage::Copying, Stage::SettingAside, Stage::RolledBack]), [0, 0, 2, 2]);
}

#[test]
#[cfg_attr(not(windows), ignore = "etapa 5 (docs/linux.md)")]
fn a_chosen_folder_is_kept_for_the_next_source() {
    let source = r"C:\Users\X\AppData\Roaming\Discord";
    let mut st = MoveState { source: source.to_owned(), ..Default::default() };
    st.use_shortcut(Side::To, Path::new(r"E:\AppData"));
    assert_eq!(st.dest, r"E:\AppData\Discord");
    // Al elegir otra carpeta sigue en ese sitio; si se escribe a mano, manda lo escrito.
    st.source = r"C:\Users\X\AppData\Local\Otra".into();
    st.suggest_dest(&Settings::default());
    assert_eq!(st.dest, r"E:\AppData\Otra");
    st.dest = r"F:\Mio".into();
    st.suggest_dest(&Settings::default());
    assert_eq!((st.dest.as_str(), st.chosen_root.is_none()), (r"F:\Mio", true));
}

/// Pasó de verdad: la segunda carpeta se metía dentro de la primera.
#[test]
#[cfg_attr(not(windows), ignore = "etapa 5 (docs/linux.md)")]
fn the_next_folder_goes_beside_the_last_one_not_inside() {
    let mut st = MoveState { source: r"C:\X\Uno".into(), dest: r"D:\Datos\Primera".into(), ..Default::default() };
    let done = |st: &mut MoveState| {
        let root = Path::new(&st.dest).parent().unwrap().to_path_buf();
        st.last_trip = Some(LastTrip { source: st.source.clone(), dest: st.dest.clone(), root });
    };
    done(&mut st);
    let cfg = Settings::default();
    let next = |st: &mut MoveState| {
        st.keep_place();
        st.suggest_dest(&cfg);
        st.dest.clone()
    };
    assert_eq!(next(&mut st), r"D:\Datos\Primera", "mientras no se cambie de carpeta, no se toca");
    st.source = r"C:\X\Dos".into();
    assert_eq!(next(&mut st), r"D:\Datos\Dos");
    st.source = r"C:\X\Tres".into();
    assert_eq!(next(&mut st), r"D:\Datos\Tres");
    // Con «Mover otra carpeta» también se recuerda el sitio.
    st.dest = r"E:\Otro\Tres".into();
    next(&mut st);
    done(&mut st);
    st.start_over();
    assert_eq!(next(&mut st), r"E:\Otro");
    st.source = r"C:\X\Cuatro".into();
    assert_eq!(next(&mut st), r"E:\Otro\Cuatro");
    // Lo que se escribe a mano para la siguiente manda.
    done(&mut st);
    (st.source, st.dest) = (r"C:\X\Cinco".into(), r"F:\Mio".into());
    assert_eq!(next(&mut st), r"F:\Mio");
}

#[test]
fn first_sentence_splits_title_and_detail() {
    assert_eq!(first_sentence("Discord está abierto. Ciérralo. Y repite."), ("Discord está abierto", "Ciérralo. Y repite."));
    assert_eq!(first_sentence(r"El origen C:\a.b no existe."), (r"El origen C:\a.b no existe", ""));
    assert_eq!(first_sentence(r"Contiene 1 enlace (p. ej. C:\a (x86)\b). Se copia."), ("Contiene 1 enlace", r"(p. ej. C:\a (x86)\b). Se copia."));
    assert_eq!(first_sentence(r"It contains 1 link (e.g. C:\a). It is copied."), ("It contains 1 link", r"(e.g. C:\a). It is copied."));
    assert_eq!(first_sentence(r"Ciérralo. Mira dentro (p. ej. C:\a)."), ("Ciérralo", r"Mira dentro (p. ej. C:\a)."));
}
