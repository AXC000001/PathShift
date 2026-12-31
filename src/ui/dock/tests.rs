use std::path::PathBuf;

use egui::{Event, PointerButton};
use eframe::egui::{self, Id, Order, pos2, Rect, vec2};

use crate::core::interface::{Interface, MenuPlace, PanelView, Zones};
use crate::core::settings::Shortcut;
use crate::core::volume::Disk;
use crate::ui::theme;
use crate::ui::drives::Disks;
use crate::ui::shortcuts::{self, Lists, Side};
use super::{CARD_SHUT, Dock, GAP, Item, MENU_SHUT, PAD};
use super::attention::{Attention, Zone};
use super::card::card_layer;
use super::menu::menu_layer;
use super::room::{docked, fit, Fit, LINE_H, Part, share, tabs_start, TITLE_H, total};

/// Menú de pie y tarjeta a la izquierda, elija lo que elija la app de fábrica.
fn aside() -> Interface {
    Interface { menu: MenuPlace::Left, panel_right: false, ..Interface::default() }
}

#[test]
fn only_one_thing_opens_and_never_in_passing() {
    let mut a = Attention::default();
    a.step(0.0, Some(Zone::Menu), false);
    a.step(0.1, Some(Zone::Card), false);
    assert_eq!(a.open, None, "el menú se cruzó de paso");
    a.step(0.3, Some(Zone::Card), false);
    assert_eq!(a.open, Some(Zone::Card));
    a.step(0.4, None, false);
    a.step(0.5, Some(Zone::Card), false);
    a.step(0.9, None, false);
    assert_eq!(a.open, Some(Zone::Card), "salirse un momento no la cierra");
    a.step(1.0, Some(Zone::Menu), false);
    a.step(1.3, Some(Zone::Menu), false);
    assert_eq!(a.open, Some(Zone::Menu), "se cierra una y se abre la otra");
    a.step(2.0, None, true);
    a.step(3.0, None, true);
    assert_eq!(a.open, Some(Zone::Menu), "con algo a medias no cambia");
    a.step(3.1, None, false);
    a.step(3.6, None, false);
    assert_eq!(a.open, None);
}

#[test]
fn the_page_keeps_its_room() {
    let i = |names, panel, menu| Interface { names, panel, menu, ..aside() };
    let f = fit(&i(false, PanelView::Hover, MenuPlace::Left), 844.0, false);
    assert_eq!((f.menu, f.card), (56.0, 48.0));
    let all = i(true, PanelView::Always, MenuPlace::Right);
    let wide = fit(&all, 1200.0, false);
    assert!(wide.names && wide.card_open && wide.menu + wide.card == 448.0);
    let mid = fit(&all, 1000.0, false);
    assert!(mid.names && !mid.card_open, "la tarjeta cede antes que el menú");
    assert_eq!(fit(&all, 844.0, false), Fit { menu: 56.0, card: 48.0, names: false, card_open: false });
    assert_eq!(fit(&all, 1200.0, true).card, 0.0, "guardada con las teclas");
    assert_eq!(fit(&i(false, PanelView::Hidden, MenuPlace::Top), 1200.0, false), Fit { menu: 0.0, card: 0.0, names: false, card_open: false });
}

#[test]
fn the_card_docks_to_the_nearest_side() {
    let body = Rect::from_min_size(pos2(0.0, 48.0), vec2(1000.0, 616.0));
    let at = |x, y| docked(Rect::from_min_size(pos2(x, y), vec2(240.0, 300.0)), body);
    assert_eq!(at(100.0, 56.0), (false, 0.0));
    assert_eq!(at(500.0, 206.0), (true, 0.5));
    assert_eq!(at(700.0, 900.0), (true, 1.0));
    assert_eq!(docked(body, body), (false, 0.0), "más alta que la ventana");
}

#[test]
fn the_pointed_tab_stays_under_the_mouse() {
    let shut = [140.0, 40.0, 40.0, 40.0, 40.0];
    let open = [140.0, 130.0, 130.0, 150.0, 150.0];
    let limits = (100.0, 1400.0);
    let left = |w: &[f32], start: f32, n: usize| start + w[..n].iter().sum::<f32>() + GAP * n as f32;
    let start = tabs_start(&shut, None, 700.0, limits);
    assert_eq!(start + (300.0 + 4.0 * GAP) / 2.0, 700.0, "centradas");
    for n in 0..5 {
        let x = left(&shut, start, n);
        assert_eq!(left(&open, tabs_start(&open, Some((n, x)), 700.0, limits), n), x);
    }
    assert_eq!(tabs_start(&open, Some((4, 150.0)), 700.0, limits), 100.0, "sin salirse");
}

#[test]
fn zones_share_the_room() {
    let part = |index, content, row| Part { index, content, row, shown: 0.0 };
    let fixed = 3.0 * TITLE_H + 2.0 * LINE_H;
    let shown = |set: Zones, room: f32| {
        let mut parts = [part(0, 320.0, 32.0), part(1, 64.0, 32.0), part(2, 128.0, 64.0)];
        share(&mut parts, &set, room);
        assert!(total(&parts) <= room.max(fixed) + 0.1);
        parts.map(|p| p.shown)
    };
    assert_eq!(shown([None; 3], 900.0), [320.0, 64.0, 128.0], "cabe todo");
    assert_eq!(shown([Some(96.0), None, None], 900.0), [96.0, 64.0, 128.0]);
    assert_eq!(shown([Some(999.0), None, None], 900.0)[0], 320.0, "sin hueco vacío");
    let tight = shown([None; 3], fixed + 300.0);
    assert!(tight[1] == 64.0 && tight[2] >= 64.0 && tight[0] > 64.0, "{tight:?}");
    assert_eq!(shown([Some(300.0), None, None], fixed + 300.0), [204.0, 32.0, 64.0], "manda el elegido, pero todas se ven");
    assert!(shown([None; 3], 20.0).iter().all(|h| *h == 0.0));
}

/// Ventana de 1000 x 700 con un campo a la derecha.
struct Bench {
    ctx: egui::Context,
    dock: Dock,
    i: Interface,
    lists: Lists,
    time: f64,
    got: Option<PathBuf>,
    used: Option<(Side, PathBuf)>,
    page: Option<usize>,
}

const FIELD: Rect = Rect { min: pos2(120.0, 200.0), max: pos2(700.0, 260.0) };

impl Bench {
    fn new(i: Interface) -> Self {
        let ctx = egui::Context::default();
        theme::apply(&ctx);
        let lists = Lists { from: vec![Shortcut::new(r"C:\aa".into())], to: vec![Shortcut::new(r"C:\bb".into())], temp: vec![] };
        let disks = Disks::fixed(vec![Disk { letter: "C:".into(), free: 1 << 30, total: 1 << 31 }]);
        let mut b = Self { ctx, dock: Dock { disks, ..Dock::new(&i) }, i, lists, time: 0.0, got: None, used: None, page: None };
        b.wait(5);
        b
    }

    /// Devuelve los textos dibujados.
    fn frame(&mut self, events: Vec<Event>) -> Vec<String> {
        self.time += 0.05;
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(1000.0, 700.0))),
            time: Some(self.time),
            events,
            ..Default::default()
        };
        let ctx = self.ctx.clone();
        let drawn = ctx.run(input, |ctx| {
            let items = ["Uno", "Dos", "Tres"].map(|name| Item { icon: "x", name, badge: 1, keys: String::new() });
            let first = self.dock.bars(ctx, None, None, &items, 0, &self.i);
            egui::CentralPanel::default().show(ctx, |ui| {
                self.got = self.got.take().or(shortcuts::drop_on(ui, FIELD, Side::From));
            });
            let out = self.dock.float(ctx, &items, 0, &mut self.i, &mut self.lists, &[]);
            self.page = self.page.or(first).or(out.page);
            self.used = self.used.take().or(out.shortcut);
        });
        let text = |s: &egui::epaint::ClippedShape| if let egui::Shape::Text(t) = &s.shape { Some(t.galley.text().to_owned()) } else { None };
        drawn.shapes.iter().filter_map(text).collect()
    }

    fn wait(&mut self, frames: usize) {
        for _ in 0..frames {
            self.frame(vec![]);
        }
    }

    fn point(&mut self, at: egui::Pos2) {
        self.frame(vec![Event::PointerMoved(at)]);
        self.wait(20);
    }

    fn press(&mut self, at: egui::Pos2, pressed: bool) {
        self.frame(vec![Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Default::default() }]);
    }

    fn click(&mut self, at: egui::Pos2) {
        self.point(at);
        self.press(at, true);
        self.press(at, false);
        self.wait(2);
    }

    fn rect(&self, layer: egui::LayerId) -> Rect {
        self.ctx.memory(|m| m.area_rect(layer.id)).unwrap_or(Rect::NOTHING)
    }
}

#[test]
fn menu_and_card_take_turns() {
    let mut b = Bench::new(aside());
    assert_eq!((b.rect(menu_layer()).width(), b.rect(card_layer()).left(), b.rect(card_layer()).width()), (56.0, 64.0, 40.0));
    b.point(pos2(20.0, 30.0));
    assert_eq!((b.rect(menu_layer()).width(), b.rect(card_layer()).left()), (200.0, 208.0), "la tarjeta se hace a un lado");
    b.point(pos2(220.0, 30.0));
    assert_eq!(b.rect(menu_layer()).width(), 56.0);
    assert!(b.rect(card_layer()).contains(pos2(220.0, 30.0)), "se abre bajo el ratón");
    assert_eq!(b.rect(card_layer()).height(), 308.0, "solo lo que ocupa");
    b.point(pos2(900.0, 600.0));
    assert_eq!(b.rect(card_layer()).width(), 40.0);
    b.click(pos2(20.0, 80.0));
    assert_eq!(b.page, Some(1));
}

#[test]
fn a_shortcut_leaves_the_card_and_lands_on_a_field() {
    let mut b = Bench::new(aside());
    let from = pos2(84.0, PAD + PAD + 2.0 * theme::ROW_H + 16.0);
    b.point(from);
    b.press(from, true);
    b.frame(vec![Event::PointerMoved(from + vec2(30.0, 0.0))]);
    b.frame(vec![Event::PointerMoved(FIELD.center())]);
    b.wait(20);
    assert_eq!(b.rect(card_layer()).width(), CARD_SHUT, "se quita de en medio");
    b.press(FIELD.center(), false);
    b.wait(1);
    assert_eq!((b.got.clone(), b.used.clone()), (Some(r"C:\aa".into()), None));
    assert!(!shortcuts::dragging(&b.ctx));
}

#[test]
fn the_pointed_shortcut_stays_under_the_mouse() {
    for panel_right in [false, true] {
        let mut b = Bench::new(Interface { panel_right, ..aside() });
        b.lists.from.push(Shortcut::new(r"C:\cc".into()));
        b.wait(5);
        let shut = b.rect(card_layer());
        let second = pos2(shut.center().x, shut.top() + PAD + 2.0 * theme::ROW_H + 48.0);
        b.point(second);
        let open = b.rect(card_layer());
        assert_eq!((open.width(), open.y_range()), (240.0, shut.y_range()), "solo se ensancha");
        b.click(second);
        assert_eq!((b.used, b.lists.from.len()), (Some((Side::From, r"C:\cc".into())), 2));
    }
}

#[test]
fn the_card_moves_and_widens_with_the_mouse() {
    let mut b = Bench::new(Interface { panel: PanelView::Always, ..aside() });
    assert_eq!(b.rect(card_layer()).width(), 240.0);
    let drag = |b: &mut Bench, from: egui::Pos2, to: egui::Pos2| {
        b.point(from);
        b.press(from, true);
        b.frame(vec![Event::PointerMoved(from + (to - from) / 2.0)]);
        b.frame(vec![Event::PointerMoved(to)]);
        b.press(to, false);
        b.wait(5);
    };
    let edge = pos2(b.rect(card_layer()).right() - 3.0, 100.0);
    drag(&mut b, edge, edge + vec2(40.0, 0.0));
    assert_eq!(b.i.panel_width, 280.0);
    drag(&mut b, pos2(120.0, 30.0), pos2(900.0, 690.0));
    b.wait(5);
    assert!(b.i.panel_right && b.i.panel_y > 0.9);
    assert_eq!(b.rect(card_layer()).right(), 992.0);
}

#[test]
fn many_shortcuts_scroll_and_the_line_changes_their_room() {
    let mut b = Bench::new(Interface { panel: PanelView::Always, panel_y: 1.0, ..aside() });
    b.lists.from = (0..30).map(|n| Shortcut::new(format!(r"C:\carpeta{n}").into())).collect();
    b.wait(5);
    let card = b.rect(card_layer());
    assert_eq!((card.top(), card.bottom()), (PAD, 692.0), "hasta donde cabe");
    // La línea de debajo de «Desde», contando desde abajo.
    let below = PAD + GAP + (TITLE_H + 64.0) + LINE_H + (TITLE_H + 32.0) + LINE_H / 2.0;
    let line = pos2(150.0, card.bottom() - below);
    b.point(line);
    b.press(line, true);
    b.frame(vec![Event::PointerMoved(line - vec2(0.0, 100.0))]);
    b.frame(vec![Event::PointerMoved(line - vec2(0.0, 200.0))]);
    assert_eq!(b.rect(card_layer()).top(), PAD, "el borde de arriba no se mueve");
    b.press(line - vec2(0.0, 200.0), false);
    b.wait(5);
    let less = b.rect(card_layer());
    assert_eq!((less.top(), less.height()), (PAD, card.height() - 200.0));
    assert!(b.i.panel_zones[0].is_some() && b.i.panel_y == 0.0);
    // La rueda baja por la lista: arriba del todo queda otro atajo.
    let first = pos2(120.0, PAD + PAD + 2.0 * theme::ROW_H + 16.0);
    b.point(first);
    b.frame(vec![Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: vec2(0.0, -320.0), modifiers: Default::default() }]);
    b.wait(30);
    b.click(first);
    assert_eq!(b.used, Some((Side::From, r"C:\carpeta10".into())));
}

#[test]
#[cfg_attr(not(windows), ignore = "etapa 5 (docs/linux.md)")]
fn the_grid_keeps_everything_the_list_does() {
    let mut b = Bench::new(Interface { shortcuts_grid: true, drives_grid: true, ..aside() });
    b.lists.from = (0..5).map(|n| Shortcut::new(format!(r"C:\carpeta{n}").into())).collect();
    b.wait(5);
    let shut = b.rect(card_layer());
    // Título, «Desde» y su primera fila de casillas.
    let top = PAD + PAD + 2.0 * theme::ROW_H;
    let second = pos2(64.0 + PAD + 1.5 * (224.0 / 3.0), top + 44.0);
    b.point(pos2(84.0, 30.0));
    let open = b.rect(card_layer());
    assert_eq!((open.width(), open.y_range()), (240.0, shut.y_range()), "solo se ensancha");
    assert_eq!(open.height(), 2.0 * PAD + GAP + theme::ROW_H + 3.0 * TITLE_H + 2.0 * LINE_H + 4.0 * 64.0, "dos filas, una y una");
    b.click(second);
    assert_eq!(b.used.take(), Some((Side::From, r"C:\carpeta1".into())));
    // La «X» de la esquina lo quita.
    b.click(pos2(64.0 + PAD + 2.0 * (224.0 / 3.0) - 13.0, top + 14.0));
    assert_eq!((b.lists.from.len(), b.lists.from[1].name.as_str(), b.used.clone()), (4, "carpeta2", None));
    // La línea de debajo de «Desde» le deja una sola fila.
    let line = pos2(150.0, top + 128.0 + LINE_H / 2.0);
    b.point(line);
    b.press(line, true);
    b.frame(vec![Event::PointerMoved(line - vec2(0.0, 30.0))]);
    b.frame(vec![Event::PointerMoved(line - vec2(0.0, 64.0))]);
    b.press(line - vec2(0.0, 64.0), false);
    b.wait(5);
    assert_eq!(b.i.panel_zones[0], Some(64.0));
    assert_eq!(b.rect(card_layer()).height(), open.height() - 64.0);
}

#[test]
fn the_keys_bring_it_and_escape_puts_it_away() {
    let mut b = Bench::new(Interface { panel: PanelView::Hidden, ..aside() });
    assert_eq!(b.rect(card_layer()), Rect::NOTHING);
    b.dock.toggle(&b.i.clone());
    b.wait(10);
    assert_eq!(b.rect(card_layer()).width(), 240.0);
    b.frame(vec![Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() }]);
    assert!(!b.dock.pinned);
}

#[test]
fn closing_covers_the_card_or_sinks_it_whole() {
    let titles = |b: &mut Bench| b.frame(vec![]).iter().any(|t| t == "Atajos y discos");
    for (panel, sinks) in [(PanelView::Hover, false), (PanelView::Hidden, true)] {
        let mut b = Bench::new(Interface { panel, ..aside() });
        b.dock.toggle(&b.i.clone());
        b.wait(20);
        assert!(titles(&mut b) && b.rect(card_layer()).width() == 240.0);
        b.dock.toggle(&b.i.clone());
        b.wait(2);
        let card = b.rect(card_layer());
        assert_eq!((card.width() == 240.0, card.left() < MENU_SHUT + PAD), (sinks, sinks), "{card:?}");
        assert!(titles(&mut b) && card.width() > CARD_SHUT);
        b.wait(30);
        assert!(!titles(&mut b));
    }
}

#[test]
fn once_put_away_it_waits_for_the_mouse_to_leave() {
    let mut b = Bench::new(aside());
    let at = pos2(80.0, 70.0);
    b.point(at);
    assert_eq!(b.rect(card_layer()).width(), 240.0);
    b.dock.toggle(&b.i.clone());
    b.wait(20);
    assert_eq!(b.rect(card_layer()).width(), CARD_SHUT, "con el ratón encima no vuelve");
    b.point(pos2(600.0, 500.0));
    b.point(at);
    assert_eq!(b.rect(card_layer()).width(), 240.0);
}

#[test]
fn the_menu_leaves_by_its_edge_and_comes_in_by_the_new_one() {
    let mut b = Bench::new(aside());
    b.i.menu = MenuPlace::Right;
    b.wait(3);
    let (new, old) = (b.rect(menu_layer()), b.rect(egui::LayerId::new(Order::Middle, Id::new("menu_gone"))));
    assert!(new.right() > 1000.0 && new.left() < 1000.0, "entra por la derecha: {new:?}");
    assert!(old.left() < 0.0 && old.right() > 0.0, "sale por la izquierda: {old:?}");
    let card = b.rect(card_layer()).left();
    assert!(card > PAD && card < 64.0, "la tarjeta va ocupando el sitio que queda: {card}");
    assert_eq!(b.frame(vec![]).iter().filter(|t| *t == "x").count(), 6, "uno se va y el otro llega");
    b.wait(20);
    assert_eq!((b.rect(menu_layer()).right(), b.rect(card_layer()).left()), (1000.0, PAD));
    assert_eq!(b.frame(vec![]).iter().filter(|t| *t == "x").count(), 3, "queda uno");
}

#[test]
fn the_card_sinks_into_its_edge_and_comes_out_of_the_other() {
    let mut b = Bench::new(Interface { menu: MenuPlace::Top, ..aside() });
    assert_eq!(b.rect(card_layer()).left(), PAD);
    b.i.panel_right = true;
    b.wait(3);
    let mid = b.rect(card_layer());
    assert!(mid.left() < 0.0, "se hunde por la izquierda: {mid:?}");
    for _ in 0..20 {
        b.wait(1);
        let card = b.rect(card_layer());
        assert!(card.left() < PAD || card.right() >= 992.0, "nunca cruza la página: {card:?}");
    }
    assert_eq!(b.rect(card_layer()).right(), 992.0);
    b.i.panel = PanelView::Hidden;
    b.wait(3);
    let card = b.rect(card_layer());
    assert!(card.width() == CARD_SHUT && card.right() > 992.0, "se hunde, no desaparece: {card:?}");
    b.wait(20);
    assert!(!b.frame(vec![]).iter().any(|t| t == "C:"));
}

#[test]
fn lying_tabs_can_be_pressed() {
    for (menu, y) in [(MenuPlace::Top, 24.0), (MenuPlace::Bottom, 676.0)] {
        let mut b = Bench::new(Interface { menu, ..aside() });
        assert!((b.dock.tabs.center().x - 500.0).abs() < 1.0, "centradas");
        let at = pos2(b.dock.tabs.right() - 10.0, y);
        b.click(at);
        assert_eq!(b.page, Some(2));
    }
}
