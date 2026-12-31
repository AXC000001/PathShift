use std::time::Instant;

use eframe::egui::{self, Color32, Context, Id, LayerId, pos2, Pos2, Rect, Shape, Vec2};
use eframe::egui::epaint::ClippedShape;

use crate::core::effects::{Fx, Preset};
use crate::core::sys::desktop::wheel_lines;
use super::{of, set, state, State, time};
use super::clock::{now, STEP, tick_at};
use super::floating::{ghosts, list, list_times, origin, toward, window_pose};
use super::follow::{curve, flow, follow, glide, soft};
use super::lines::leaving;
use super::page::{by_arrow, by_list, shove, turn};
use super::press::blot;
use super::swap::swap;
use super::wheel::{LINE, wheel};
use super::whole::{finish, over, resize_now, watch_zoom};

/// Pone unos efectos como si Windows tuviera, o no, las animaciones.
pub fn pretend(ctx: &Context, preset: Preset, windows: bool) {
    set(ctx, State { effects: preset.effects(), windows });
}

fn at(ctx: &Context, time: f64, add: impl FnMut(&Context)) {
    let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(600.0, 400.0));
    let _ = ctx.run(egui::RawInput { screen_rect: Some(screen), time: Some(time), ..Default::default() }, add);
}

/// Lo que se ve un texto, de 0.0 a 1.0.
fn alpha(t: &egui::epaint::TextShape) -> f32 {
    let color = t.galley.rows.first().and_then(|r| r.visuals.mesh.vertices.first()).map_or(0, |v| v.color.a());
    f32::from(color) / 255.0 * t.opacity_factor
}

/// Dónde sale cada texto de la página 0, 1 o 2 y cuánto se ve, en el momento `time`.
fn page_at(ctx: &Context, time: f64, index: usize, arrow: Option<bool>) -> Vec<(String, f32, u8)> {
    let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(600.0, 400.0));
    let out = ctx.run(egui::RawInput { screen_rect: Some(screen), time: Some(time), ..Default::default() }, |ctx| {
        if let Some(forward) = arrow {
            by_arrow(ctx, Id::new("flecha"), forward);
        }
        egui::CentralPanel::default().show(ctx, |ui| {
            turn(ui, "p", index, Vec2::RIGHT, |ui| {
                let at = ui.clip_rect().center();
                ui.painter().text(at, egui::Align2::CENTER_CENTER, format!("{index}"), egui::FontId::default(), Color32::WHITE);
            });
        });
    });
    out.shapes.iter().filter_map(|s| match &s.shape {
        Shape::Text(t) => {
            let seen = (alpha(t) * 255.0) as u8;
            Some((t.galley.text().to_owned(), t.visual_bounding_rect().center().x - 300.0, seen))
        }
        _ => None,
    }).collect()
}

#[test]
fn the_whole_page_moves_to_the_same_side_however_wide() {
    for size in [Vec2::new(300.0, 200.0), Vec2::new(1000.0, 680.0), Vec2::new(3840.0, 2160.0)] {
        let view = Rect::from_min_size(Pos2::new(48.0, 40.0), size);
        for next in [Vec2::RIGHT, Vec2::DOWN] {
            for off in [1.0, -1.0] {
                for p in [view.min, view.center(), view.max] {
                    let gone = ((shove(view, next, off) * p - p) * next).length();
                    let way = (shove(view, next, off) * p - p).dot(next) * off;
                    assert!(way > 15.0 && (way - gone).abs() < 0.01, "{size:?} {next:?} {off} {p:?}: {way}");
                }
            }
        }
    }
}

#[test]
fn a_page_is_seen_while_it_still_moves_and_follows_the_list() {
    let ctx = Context::default();
    pretend(&ctx, Preset::Balanced, true);
    page_at(&ctx, 1.0, 0, None);
    page_at(&ctx, 1.01, 1, None);
    let seen = page_at(&ctx, 1.12, 1, None);
    assert!(seen.len() == 1 && seen[0].2 == 255 && seen[0].1 > 20.0, "entera y aún lejos: {seen:?}");
    // Elegida en una lista: hacia abajo o hacia arriba, aunque las páginas vayan a los lados.
    for (index, down) in [(3, true), (1, false)] {
        let center = |time, pick: bool| {
            let out = at_page(&ctx, time, index, || if pick { by_list(&ctx, down) });
            out.first().copied()
        };
        center(if down { 2.0 } else { 3.0 }, true);
        let off = center(if down { 2.12 } else { 3.12 }, false).unwrap();
        assert!(off.x.abs() < 1.0 && if down { off.y > 15.0 } else { off.y < -15.0 }, "{off:?}");
    }
}

/// Lo que se aparta del centro cada página que se ve.
fn at_page(ctx: &Context, time: f64, index: usize, before: impl Fn()) -> Vec<Vec2> {
    let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(600.0, 400.0));
    let mut rest = Pos2::ZERO;
    let out = ctx.run(egui::RawInput { screen_rect: Some(screen), time: Some(time), ..Default::default() }, |ctx| {
        before();
        egui::CentralPanel::default().show(ctx, |ui| {
            turn(ui, "p", index, Vec2::RIGHT, |ui| {
                rest = ui.clip_rect().center();
                ui.painter().rect_filled(Rect::from_center_size(rest, Vec2::splat(10.0)), 0.0, Color32::RED);
            });
        });
    });
    let red = |s: &ClippedShape| if let Shape::Rect(r) = &s.shape { (r.rect.width() < 12.0).then(|| r.rect.center() - rest) } else { None };
    out.shapes.iter().rev().filter_map(red).collect()
}

#[test]
fn a_page_comes_from_its_side_and_the_old_one_leaves_by_the_other() {
    for (from, to, arrow, side) in [(0, 1, None, 1.0), (1, 0, None, -1.0), (2, 0, Some(true), 1.0), (0, 2, Some(false), -1.0)] {
        let ctx = Context::default();
        pretend(&ctx, Preset::Balanced, true);
        page_at(&ctx, 1.0, from, None);
        page_at(&ctx, 1.01, to, arrow);
        let seen = page_at(&ctx, 1.05, to, None);
        let [old, new] = &seen[..] else { panic!("las dos a la vez: {seen:?}") };
        assert_eq!((old.0.clone(), new.0.clone()), (from.to_string(), to.to_string()));
        assert!(old.1 * side < -1.0 && new.1 * side > 1.0, "{from} a {to}: {seen:?}");
        assert!(old.2 > 30 && new.2 > 30, "sin hueco oscuro: {seen:?}");
        let seen = page_at(&ctx, 2.0, to, None);
        assert!(seen.len() == 1 && seen[0].1.abs() < 0.6 && seen[0].2 == 255, "{seen:?}");
    }
    // Sin efectos, de una vez.
    let ctx = Context::default();
    pretend(&ctx, Preset::Off, true);
    page_at(&ctx, 1.0, 0, None);
    let seen = page_at(&ctx, 1.01, 1, None);
    assert!(seen.len() == 1 && seen[0].2 == 255, "{seen:?}");
}

#[test]
fn nothing_moves_if_windows_says_so_and_settings_survive() {
    let ctx = Context::default();
    pretend(&ctx, Preset::Lively, false);
    for fx in Fx::ALL {
        assert!(of(&ctx, fx).is_none() && time(&ctx, fx, 1.0) == 0.0);
    }
    assert_eq!(state(&ctx).effects, Preset::Lively.effects());
    pretend(&ctx, Preset::Lively, true);
    assert!(Fx::ALL.iter().all(|fx| of(&ctx, *fx).is_some()));
}

/// Dónde sale la fila 3 en cada fotograma, de 0,05 s, tras quitar la 1 y la 2.
fn after_removing(ctx: &Context) -> Vec<f32> {
    let mut out = Vec::new();
    for n in 0..12 {
        let keys: Vec<u8> = if n < 2 { vec![0, 1, 2, 3] } else { vec![0, 3] };
        at(ctx, 1.0 + n as f64 * 0.05, |ctx| {
            egui::CentralPanel::default().frame(egui::Frame::none()).show(ctx, |ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                let mut rows = leaving(ctx, "prueba", 0, &keys.iter().map(Id::new).collect::<Vec<_>>(), Color32::BLACK);
                for k in &keys {
                    rows.row(ui, Id::new(k), |ui| {
                        let r = ui.allocate_space(Vec2::new(100.0, 36.0)).1;
                        ui.painter().rect_filled(r, 0.0, Color32::WHITE);
                        if *k == 3 {
                            out.push(r.top());
                        }
                    });
                }
                rows.end(ui);
            });
        });
    }
    out
}

/// En cada fotograma, de 0,03 s, dónde sale y cuánto se ve cada fila; `keys` da las que hay y su orden.
fn rows_over_time(ctx: &Context, keys: impl Fn(usize) -> (u8, Vec<u8>)) -> Vec<Vec<(String, f32, f32)>> {
    let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(600.0, 400.0));
    (0..16).map(|n| {
        let (epoch, keys) = keys(n);
        let out = ctx.run(egui::RawInput { screen_rect: Some(screen), time: Some(1.0 + n as f64 * 0.03), ..Default::default() }, |ctx| {
            egui::CentralPanel::default().frame(egui::Frame::none()).show(ctx, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                let mut rows = leaving(ctx, "filas", epoch, &keys.iter().map(Id::new).collect::<Vec<_>>(), Color32::BLACK);
                for k in &keys {
                    rows.row(ui, Id::new(k), |ui| {
                        let r = ui.allocate_space(Vec2::new(100.0, 40.0)).1;
                        ui.painter().text(r.left_top(), egui::Align2::LEFT_TOP, k.to_string(), egui::FontId::default(), Color32::WHITE);
                    });
                }
                rows.end(ui);
            });
        });
        out.shapes.iter().filter_map(|s| match &s.shape {
            Shape::Text(t) if s.clip_rect.height() > 0.0 => Some((t.galley.text().to_owned(), t.pos.y, alpha(t))),
            _ => None,
        }).collect()
    }).collect()
}

#[test]
fn rows_slide_to_their_new_place_and_new_ones_open() {
    let ctx = Context::default();
    pretend(&ctx, Preset::Balanced, true);
    let at = |f: &[(String, f32, f32)], k: &str| f.iter().find(|r| r.0 == k).map(|r| r.1);
    // Al revés: la 0 baja y la 2 sube, sin saltos.
    let seen = rows_over_time(&ctx, |n| if n < 2 { (0, vec![0, 1, 2]) } else { (1, vec![2, 1, 0]) });
    let zero: Vec<f32> = seen.iter().map(|f| at(f, "0").unwrap()).collect();
    assert!(zero[2] < 1.0 && zero.windows(2).all(|w| w[1] >= w[0] - 0.01) && (zero[15] - 80.0).abs() < 0.1, "{zero:?}");
    assert!(zero.iter().filter(|y| **y > 2.0 && **y < 78.0).count() >= 4, "{zero:?}");
    // Otro filtro: la que ya no sale se desvanece donde estaba y la que llega aparece.
    let ctx = Context::default();
    pretend(&ctx, Preset::Balanced, true);
    let seen = rows_over_time(&ctx, |n| if n < 2 { (0, vec![0, 1]) } else { (1, vec![1, 2]) });
    let one = |f: &[(String, f32, f32)], k: &str| f.iter().find(|r| r.0 == k).map(|r| (r.1, r.2));
    assert!(one(&seen[3], "0").is_some_and(|(y, o)| y < 1.0 && o < 1.0 && o > 0.2), "{:?}", seen[3]);
    assert!(one(&seen[4], "2").is_some_and(|(_, o)| o < 0.9), "{:?}", seen[4]);
    assert_eq!(seen[15].len(), 2, "{:?}", seen[15]);
    // Se añade una en medio: las de abajo bajan poco a poco.
    let ctx = Context::default();
    pretend(&ctx, Preset::Balanced, true);
    let seen = rows_over_time(&ctx, |n| (0, if n < 2 { vec![0, 1] } else { vec![0, 5, 1] }));
    let last: Vec<f32> = seen.iter().map(|f| at(f, "1").unwrap()).collect();
    assert!((last[2] - 40.0).abs() < 1.0 && last.windows(2).all(|w| w[1] >= w[0] - 0.01) && (last[15] - 80.0).abs() < 0.1, "{last:?}");
    assert!(last.iter().filter(|y| **y > 42.0 && **y < 78.0).count() >= 3, "{last:?}");
}

#[test]
fn what_stays_is_not_hidden_by_what_leaves() {
    let box_at = |x: f32| ClippedShape { clip_rect: Rect::EVERYTHING, shape: Shape::rect_filled(Rect::from_min_size(pos2(x, 0.0), Vec2::splat(50.0)), 0.0, Color32::RED) };
    let old = [box_at(0.0), box_at(10.0), box_at(200.0)];
    // Cambia la primera: la segunda, que está encima, también se dibuja; la tercera no hace falta.
    assert_eq!(over(&old, &[false, true, true]).len(), 2);
    assert!(over(&old, &[true, true, true]).is_empty());
}

#[test]
fn the_old_look_fades_over_the_new_one() {
    let ctx = Context::default();
    pretend(&ctx, Preset::Balanced, true);
    let count = |time: f64, text: &str, change: bool| {
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(600.0, 400.0));
        let out = ctx.run(egui::RawInput { screen_rect: Some(screen), time: Some(time), ..Default::default() }, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.label("igual");
                ui.label(text)
            });
            finish(ctx, change);
        });
        out.shapes.iter().filter_map(|s| if let Shape::Text(t) = &s.shape { Some((t.galley.text().to_owned(), alpha(t))) } else { None }).collect::<Vec<_>>()
    };
    let first = count(1.0, "a", true);
    assert_eq!(first.len(), 2);
    let solid = first[0].1;
    let seen = count(1.05, "b", false);
    assert!(seen.len() == 3 && seen[2].0 == "a" && seen[2].1 < 1.0, "lo de antes, encima: {seen:?}");
    assert!(seen[0].1 == solid && seen[1].1 < 0.5 * solid, "lo que no cambia, quieto; lo nuevo aparece: {seen:?}");
    assert_eq!(count(2.0, "b", false).len(), 2);
}

#[test]
fn a_stall_does_not_skip_an_animation() {
    let ctx = Context::default();
    let start = Instant::now();
    let mut real = 0;
    let mut after = |ms: u64| {
        real += ms;
        tick_at(&ctx, start + std::time::Duration::from_millis(real));
        now(&ctx)
    };
    let first = after(0);
    assert!((after(10) - first - 0.010).abs() < 1e-6, "normal, como el de verdad");
    let before = after(10);
    assert!((after(3000) - before - STEP).abs() < 1e-6, "tras un atasco, solo un paso");
}

#[test]
fn one_thing_turns_into_another_little_by_little() {
    let ctx = Context::default();
    let mut time = 1.0;
    let mut run = |ctx: &Context, what: usize, frames: usize| -> Vec<f32> {
        (0..frames).map(|_| {
            time += 0.03;
            let mut tall = 0.0;
            at(ctx, time, |ctx| {
                egui::CentralPanel::default().frame(egui::Frame::none()).show(ctx, |ui| {
                    ui.spacing_mut().item_spacing.y = 4.0;
                    swap(ui, "prueba", what, |ui| if what > 0 { ui.allocate_space(Vec2::new(50.0, 40.0 * what as f32)); });
                    tall = ui.cursor().top();
                });
            });
            tall
        }).collect()
    };
    pretend(&ctx, Preset::Balanced, true);
    // Alto con su hueco: nada, 44 y 124.
    assert_eq!(run(&ctx, 1, 2), [44.0, 44.0], "la primera vez, sin moverse");
    let grows = run(&ctx, 3, 15);
    assert!(grows[0] < 50.0 && grows.windows(2).all(|w| w[1] >= w[0]) && grows[14] == 124.0, "{grows:?}");
    assert!(grows.iter().filter(|h| **h > 46.0 && **h < 122.0).count() >= 4, "{grows:?}");
    let goes = run(&ctx, 0, 15);
    assert!(goes[0] > 118.0 && goes.windows(2).all(|w| w[1] <= w[0]) && goes[14] == 0.0, "{goes:?}");
    // Sin animaciones, de una vez.
    pretend(&ctx, Preset::Balanced, false);
    assert_eq!(run(&ctx, 2, 1), [84.0]);
}

#[test]
fn a_removed_row_shrinks_and_the_others_go_up() {
    let ctx = Context::default();
    pretend(&ctx, Preset::Balanced, true);
    let tops = after_removing(&ctx);
    assert_eq!((tops[1], tops[2]), (120.0, 120.0), "no salta: {tops:?}");
    assert!(tops[2..].windows(2).all(|w| w[1] <= w[0]) && tops[3] < 119.0 && tops[3] > 41.0, "{tops:?}");
    assert_eq!(*tops.last().unwrap(), 40.0, "sin dejar hueco");
    // Sin animaciones, de una vez.
    let ctx = Context::default();
    pretend(&ctx, Preset::Balanced, false);
    assert_eq!(after_removing(&ctx)[2], 40.0);
}

/// Lo que avanza la página en cada fotograma tras un giro de rueda.
fn wheel_steps(ctx: &Context, frames: usize, more: impl Fn(usize) -> Vec<egui::Event>) -> Vec<f32> {
    (0..frames).map(|n| {
        let mut raw = egui::RawInput { time: Some(10.0 + n as f64 / 60.0), events: more(n), ..Default::default() };
        wheel(ctx, &mut raw);
        raw.events.iter().map(|e| match e {
            egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta, .. } => {
                assert!(delta.length() < 8.0, "egui lo suavizaría otra vez");
                delta.y
            }
            _ => 0.0,
        }).sum()
    }).collect()
}

fn notch(y: f32) -> egui::Event {
    egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Line, delta: Vec2::new(0.0, y), modifiers: Default::default() }
}

#[test]
fn the_wheel_starts_and_ends_softly_and_goes_all_the_way() {
    let ctx = Context::default();
    let full = wheel_lines().map_or(480.0, |n| n * LINE);
    pretend(&ctx, Preset::Balanced, true);
    let steps = wheel_steps(&ctx, 60, |n| if n == 0 { vec![notch(-1.0)] } else { vec![] });
    assert!((steps.iter().sum::<f32>() + full).abs() < 1.01, "{steps:?}");
    assert!(steps.iter().all(|s| *s <= 0.0), "no vuelve atrás: {steps:?}");
    let most = steps.iter().fold(0.0_f32, |m, s| m.max(-s));
    assert!(-steps[0] < most && most < 0.3 * full, "sin golpe al arrancar: {steps:?}");
    assert!(steps[30..].iter().all(|s| *s == 0.0), "llega en medio segundo: {steps:?}");
    // Con Windows sin animaciones: lo mismo, de una vez.
    let ctx = Context::default();
    pretend(&ctx, Preset::Balanced, false);
    let steps = wheel_steps(&ctx, 3, |n| if n == 0 { vec![notch(-1.0)] } else { vec![] });
    assert!((steps[0] + full).abs() < 1.01 && steps[1] == 0.0, "{steps:?}");
}

#[test]
fn the_wheel_obeys_a_turn_back_and_a_click() {
    let ctx = Context::default();
    pretend(&ctx, Preset::Balanced, true);
    let steps = wheel_steps(&ctx, 12, |n| match n { 0..3 => vec![notch(-1.0)], 5 => vec![notch(1.0)], _ => vec![] });
    assert!(steps[4] < 0.0 && steps[5..].iter().all(|s| *s >= 0.0), "{steps:?}");
    let click = egui::Event::PointerButton { pos: Pos2::ZERO, button: egui::PointerButton::Primary, pressed: true, modifiers: Default::default() };
    let ctx = Context::default();
    pretend(&ctx, Preset::Balanced, true);
    let steps = wheel_steps(&ctx, 12, |n| match n { 0 => vec![notch(-1.0)], 5 => vec![click.clone()], _ => vec![] });
    assert!(steps[4] < 0.0 && steps[5..].iter().all(|s| *s == 0.0), "{steps:?}");
}

#[test]
fn curves_start_and_end_in_place_and_only_bounce_goes_past() {
    for back in [0.0, 0.9, 1.8] {
        assert!(curve(0.0, back).abs() < 1e-5 && (curve(1.0, back) - 1.0).abs() < 1e-5);
        let most = (0..=100).map(|n| curve(n as f32 / 100.0, back)).fold(0.0, f32::max);
        assert_eq!(most > 1.001, back > 0.0, "{back}: {most}");
        assert!(most < 1.12);
    }
}

/// Lo que se ve cada centésima de segundo. `target`: a dónde va en cada una.
fn trail(preset: Preset, windows: bool, count: usize, mut show: impl FnMut(&Context, usize) -> f32) -> Vec<f32> {
    let ctx = Context::default();
    pretend(&ctx, preset, windows);
    let mut out = Vec::new();
    for n in 0..count {
        let mut seen = 0.0;
        at(&ctx, 1.0 + n as f64 * 0.01, |ctx| seen = show(ctx, n));
        out.push(seen);
    }
    out
}

/// Lo más que cambia la velocidad entre dos pasos, desde `from`.
fn jolt(seen: &[f32], from: usize) -> f32 {
    let steps: Vec<f32> = seen.windows(2).map(|w| w[1] - w[0]).collect();
    steps[from..].windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max)
}

#[test]
fn a_change_of_mind_turns_without_a_jolt() {
    let id = Id::new("prueba");
    // Sale hacia 1.0 y a medio camino vuelve a 0.0.
    let turn = trail(Preset::Balanced, true, 60, |ctx, n| follow(ctx, id, if (2..8).contains(&n) { 1.0 } else { 0.0 }, 0.24, 0.0));
    assert!(turn[8] > turn[7], "todavía sigue un poco: {turn:?}");
    assert!(turn.iter().all(|x| (-1e-3..=1.0).contains(x)) && turn[59] == 0.0, "{turn:?}");
    assert!(jolt(&turn, 4) < 0.03, "{turn:?}");
    let open = trail(Preset::Balanced, true, 60, |ctx, n| soft(ctx, id, (2..12).contains(&n), 0.18));
    assert!(open.iter().all(|x| (0.0..=1.0).contains(x)) && open[59] == 0.0, "{open:?}");
    // Darse la vuelta de golpe serían 0.17.
    assert!(jolt(&open, 2) < 0.05, "{open:?}");
    // Sin arrepentirse, como siempre: suave al salir y al llegar, y acaba justo.
    let whole = trail(Preset::Balanced, true, 40, |ctx, n| soft(ctx, id, n >= 2, 0.18));
    assert!((whole[11] - 0.5).abs() < 0.01 && whole[39] == 1.0, "{whole:?}");
    // Sin animaciones, de una vez.
    let still = trail(Preset::Balanced, false, 4, |ctx, n| soft(ctx, id, n >= 2, time(ctx, Fx::Base, 0.18)));
    assert_eq!(still, [0.0, 0.0, 1.0, 1.0]);
}

#[test]
fn the_bar_advances_every_frame_and_never_ahead_of_the_work() {
    let id = Id::new("barra");
    // La cuenta sube una vez cada décima; al final se queda en el 60 %.
    let done = |n: usize| (n / 10).min(6) as f32 / 10.0;
    let seen = trail(Preset::Balanced, true, 200, |ctx, n| flow(ctx, id, done(n)));
    assert!(seen.iter().enumerate().all(|(n, x)| *x <= done(n)), "{seen:?}");
    assert!(seen[12..60].windows(2).all(|w| w[1] > w[0] && w[1] - w[0] < 0.03), "{seen:?}");
    assert_eq!(seen[199], 0.6);
    // Otro trabajo empieza en su sitio, y sin animaciones va a la par.
    let again = trail(Preset::Balanced, true, 3, |ctx, n| flow(ctx, id, [0.9, 0.1, 0.1][n]));
    assert_eq!(again, [0.9, 0.1, 0.1]);
    let still = trail(Preset::Balanced, false, 60, |ctx, n| flow(ctx, id, done(n)));
    assert!(still.iter().enumerate().all(|(n, x)| *x == done(n)));
}

#[test]
fn the_selection_slides_but_never_lags_behind_the_page() {
    let ctx = Context::default();
    pretend(&ctx, Preset::Calm, true);
    let id = Id::new("prueba");
    let spot = |x: f32, y: f32| Rect::from_min_size(pos2(x, y), Vec2::splat(20.0));
    let step = |time, which: u8, target| {
        let mut shown = Rect::NOTHING;
        at(&ctx, time, |ctx| shown = glide(ctx, id, which, target));
        shown
    };
    assert_eq!(step(0.0, 0, spot(0.0, 0.0)), spot(0.0, 0.0));
    assert_eq!(step(0.1, 0, spot(0.0, 50.0)), spot(0.0, 50.0), "la página se desplazó");
    assert_eq!(step(0.2, 1, spot(100.0, 50.0)), spot(0.0, 50.0), "sale de donde estaba");
    let going = step(0.25, 1, spot(100.0, 50.0)).left();
    assert!(going > 0.0 && going < 100.0, "{going}");
    assert_eq!(step(2.0, 1, spot(100.0, 50.0)), spot(100.0, 50.0));
    pretend(&ctx, Preset::Off, true);
    assert_eq!(step(2.1, 0, spot(0.0, 50.0)), spot(0.0, 50.0), "apagado, al instante");
}

#[test]
fn light_and_wave_stay_inside_round_corners() {
    let rect = Rect::from_min_size(pos2(10.0, 10.0), Vec2::new(200.0, 80.0));
    for at in [rect.center(), rect.min, rect.max, pos2(12.0, 60.0)] {
        let Shape::Mesh(m) = blot(rect, 12.0, at, 500.0, Color32::WHITE, |_| 1.0) else { panic!() };
        for v in &m.vertices {
            assert!(rect.expand(0.1).contains(v.pos), "{at:?} -> {:?}", v.pos);
            let hub = rect.shrink(12.0).clamp(v.pos);
            // El centro de la mancha puede caer en la propia esquina.
            assert!(v.pos.distance(hub) < 12.2 || v.pos.distance(rect.shrink(1.0).clamp(at)) < 6.0, "{at:?} -> {:?}", v.pos);
        }
    }
}

#[test]
fn a_list_grows_up_and_down_from_the_chosen_row_and_goes_back_to_where_it_came_from() {
    let ctx = Context::default();
    pretend(&ctx, Preset::Lively, true);
    let row = |n: f32| Rect::from_min_size(pos2(100.0, 100.0 + 40.0 * n), Vec2::new(200.0, 40.0));
    let rect = Rect::from_min_size(pos2(100.0, 100.0), Vec2::new(200.0, 240.0));
    let layer = LayerId::new(egui::Order::Foreground, Id::new("lista"));
    // Lo que se ve del recuadro de la lista, `closing` o mientras se va.
    let words = |time: f64, draws: bool, closing: Option<f32>| {
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(600.0, 400.0));
        let out = ctx.run(egui::RawInput { screen_rect: Some(screen), time: Some(time), ..Default::default() }, |ctx| {
            if draws {
                ctx.layer_painter(layer).rect_filled(rect, 0.0, Color32::RED);
                ctx.layer_painter(layer).circle_filled(row(5.0).center(), 3.0, Color32::BLUE);
                list(ctx, Id::new("lista"), layer, rect, row(2.0), closing);
            }
            ghosts(ctx);
        });
        let rect = out.shapes.iter().find_map(|s| if let Shape::Rect(r) = &s.shape { Some(r.rect) } else { None });
        (rect, out.shapes.iter().find_map(|s| if let Shape::Circle(c) = &s.shape { Some(c.center.y) } else { None }))
    };
    let seen = |time, draws, closing| words(time, draws, closing).0;
    assert_eq!(seen(0.0, true, None), Some(row(2.0)));
    let half = seen(0.05, true, None).unwrap();
    assert!(half.top() < row(2.0).top() && half.top() > rect.top(), "{half:?}");
    assert!(half.bottom() > row(2.0).bottom() && half.bottom() < rect.bottom(), "{half:?}");
    assert_eq!(seen(1.0, true, None), Some(rect));
    // Se eligió la 5: se recoge donde estaba la 2, y la 5 llega ahí a la vez.
    seen(1.1, true, Some(row(2.0).top() - row(5.0).top()));
    let back = seen(1.15, false, None).unwrap();
    assert!(rect.expand(0.1).contains_rect(back) && back.expand(0.1).contains_rect(row(2.0)) && back.height() < rect.height(), "{back:?}");
    let (last, chosen) = words(1.1 + 0.98 * f64::from(list_times(&ctx).1), false, None);
    assert!((last.unwrap().center().y - row(2.0).center().y).abs() < 1.0, "{last:?}");
    assert!((chosen.unwrap() - row(2.0).center().y).abs() < 1.0, "{chosen:?}");
    assert_eq!(seen(3.0, false, None), None);
}

#[test]
fn a_window_comes_out_of_what_was_pressed() {
    let center = pos2(300.0, 200.0);
    let left_below = toward(center, pos2(40.0, 380.0));
    assert!(left_below.x < 0.0 && left_below.y > 0.0 && left_below.length() <= 70.01, "{left_below:?}");
    assert!(window_pose(center, 0.0, 1.0, left_below) * center != center);
    assert_eq!(window_pose(center, 1.0, 1.0, left_below) * center, center);
    // Sin haber pulsado nada, un poco de abajo.
    assert_eq!(origin(&Context::default(), center), Vec2::new(0.0, 14.0));
}

#[test]
fn changing_size_ends_exactly_in_place() {
    let ctx = Context::default();
    let run = |time| {
        let mut by = 0.0;
        at(&ctx, time, |ctx| {
            watch_zoom(ctx);
            by = resize_now(ctx, ctx.data(|d| d.get_temp(Id::new("resize"))).unwrap());
            finish(ctx, false);
        });
        by
    };
    pretend(&ctx, Preset::Balanced, true);
    assert_eq!(run(0.0), 1.0);
    ctx.set_zoom_factor(1.25);
    assert!((run(1.0) - 0.8).abs() < 0.01, "empieza viéndose como antes");
    assert_eq!(run(2.0), 1.0);
}
