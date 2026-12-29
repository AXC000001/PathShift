use eframe::egui::{self, Color32, Vec2};

use crate::ui::motion;
use super::{clamp_scale, from_percent, percent, SCALE_DEFAULT, SCALE_MAX, SCALE_MIN, scale_that_fits};
use super::page::{fade_edges, middle, page_scroll, strip};
use super::palette::{colors, level, PALETTES};
use super::pieces::path_field;
use super::slide::{slide, slide_offset, slide_quiet};
use super::unfold::{pinned, unfold};

#[test]
fn a_strip_comes_out_of_its_edge_and_goes_back() {
    for top in [true, false] {
        let ctx = egui::Context::default();
        let mut time = 0.0;
        let mut run = |open: bool| -> Vec<f32> {
            (0..20).map(|_| {
                time += 0.03;
                let mut room = egui::Rect::NOTHING;
                let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(600.0, 400.0));
                let _ = ctx.run(egui::RawInput { screen_rect: Some(screen), time: Some(time), ..Default::default() }, |ctx| {
                    strip(ctx, "franja", top, open, |ui| _ = ui.label("Aviso"));
                    room = ctx.available_rect();
                });
                400.0 - room.height()
            }).collect()
        };
        assert_eq!(run(false)[19], 0.0);
        let opening = run(true);
        let open = opening[19];
        assert!(open > 30.0 && opening.iter().any(|h| *h > 2.0 && *h < open - 2.0), "{opening:?}");
        let closing = run(false);
        assert!(closing.iter().any(|h| *h > 2.0 && *h < open - 2.0) && closing[19] == 0.0, "{closing:?}");
        assert!(closing.windows(2).all(|w| w[1] <= w[0] + 0.1), "{closing:?}");
    }
}

/// Contraste según WCAG (4.5 = texto normal legible).
fn contrast(a: Color32, b: Color32) -> f32 {
    let lum = |c: Color32| {
        let c = egui::Rgba::from(c);
        0.2126 * c.r() + 0.7152 * c.g() + 0.0722 * c.b()
    };
    let (a, b) = (lum(a), lum(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// Las bandas que se dibujan con la página bajada `offset`, y el alto de cada una.
fn faded(content: f32, offset: f32) -> usize {
    let ctx = egui::Context::default();
    let mut bands = 0;
    for _ in 0..2 {
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(300.0, 200.0));
        let out = ctx.run(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let out = egui::ScrollArea::vertical().vertical_scroll_offset(offset).show(ui, |ui| ui.allocate_space(Vec2::new(100.0, content)));
                fade_edges(ui, &out, 100.0, Color32::BLACK);
            });
        });
        bands = out.shapes.iter().filter_map(|s| if let egui::Shape::Mesh(m) = &s.shape { Some(m.indices.len() / 12) } else { None }).sum();
    }
    bands
}

#[test]
fn edges_fade_only_where_there_is_more() {
    assert_eq!(faded(100.0, 0.0), 0, "cabe todo");
    assert_eq!(faded(900.0, 0.0), 1, "hay más abajo");
    assert_eq!(faded(900.0, 300.0), 2, "por los dos lados");
    assert_eq!(faded(900.0, 5000.0), 1, "al final");
}

#[test]
fn a_pinned_header_stays_on_top_and_still_closes() {
    let ctx = egui::Context::default();
    let (mut open, mut time) = (true, 0.0);
    let mut frame = |events: Vec<egui::Event>, offset: Option<f32>| {
        time += 0.1;
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(300.0, 200.0));
        let mut seen = egui::Rect::NOTHING;
        let _ = ctx.run(egui::RawInput { screen_rect: Some(screen), time: Some(time), events, ..Default::default() }, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let area = egui::ScrollArea::vertical();
                let area = if let Some(y) = offset { area.vertical_scroll_offset(y) } else { area };
                area.show(ui, |ui| {
                    ui.add_space(100.0);
                    let head = |ui: &mut egui::Ui| {
                        let resp = ui.button("Cabecera");
                        seen = resp.rect;
                        resp.clicked()
                    };
                    if pinned(ui, "x", open, 0.0, head, |ui| _ = ui.allocate_space(Vec2::new(50.0, 1000.0))) {
                        open = !open;
                    }
                    ui.add_space(500.0);
                });
            });
        });
        (seen, open)
    };
    (0..5).for_each(|_| _ = frame(vec![], None));
    assert!(frame(vec![], None).0.top() > 100.0, "sin bajar, en su sitio");
    frame(vec![], Some(600.0));
    let stuck = frame(vec![], Some(600.0)).0;
    frame(vec![], Some(1200.0));
    assert!(frame(vec![], Some(1200.0)).0.bottom() < 0.0, "pasado su contenido, se va con él");
    frame(vec![], Some(600.0));
    assert!((0.0..20.0).contains(&stuck.top()), "al bajar, arriba: {stuck}");
    let button = |pressed| egui::Event::PointerButton { pos: stuck.center(), button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
    frame(vec![egui::Event::PointerMoved(stuck.center())], None);
    frame(vec![button(true)], None);
    assert!(!frame(vec![button(false)], None).1, "se cierra desde ahí");
}

#[test]
fn text_waits_then_slides_to_its_end() {
    assert_eq!(slide_offset(0.2, 200.0), 0.0);
    assert!((slide_offset(1.35, 200.0) - 90.0).abs() < 0.01);
    assert_eq!(slide_offset(60.0, 200.0), 200.0);
}

/// Dibuja `add` en una ventana estrecha con el ratón encima y dice por dónde
/// empieza el texto en cada momento.
fn text_left(add: impl FnMut(&mut egui::Ui), mouse: bool, times: &[f64]) -> Vec<f32> {
    // El recuadro con el texto completo sale más abajo: no cuenta.
    let line = |all: Vec<egui::Pos2>| all.iter().filter(|p| p.y < 24.0).fold(f32::INFINITY, |x, p| x.min(p.x));
    texts(add, mouse, times).into_iter().map(line).collect()
}

/// Dónde está cada texto dibujado, en cada momento.
fn texts(mut add: impl FnMut(&mut egui::Ui), mouse: bool, times: &[f64]) -> Vec<Vec<egui::Pos2>> {
    let ctx = egui::Context::default();
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(200.0, 100.0));
    let mut out = Vec::new();
    for time in times {
        let at = egui::pos2(60.0, 20.0);
        let events = if mouse { vec![egui::Event::PointerMoved(at)] } else { Vec::new() };
        let input = egui::RawInput { screen_rect: Some(screen), time: Some(*time), events, ..Default::default() };
        let drawn = ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| add(ui));
        });
        let places = drawn.shapes.iter().filter_map(|s| match &s.shape {
            egui::Shape::Text(t) => Some(t.pos),
            _ => None,
        });
        out.push(places.collect());
    }
    out
}

#[test]
fn a_cut_text_is_shown_whole_under_a_still_mouse() {
    let long = r"D:\Una carpeta\Con un nombre larguísimo\Que no cabe en la ventana";
    let mut path = long.to_owned();
    let times = [0.0, 0.1, 0.2, 1.5, 3.0, 3.1];
    // Textos de más respecto a cuando el ratón no está encima.
    let extra = |with: Vec<Vec<egui::Pos2>>, without: Vec<Vec<egui::Pos2>>| with[5].len() - without[5].len();
    assert_eq!(extra(texts(|ui| _ = slide(ui, long), true, &times), texts(|ui| _ = slide(ui, long), false, &times)), 1);
    assert_eq!(texts(|ui| _ = slide(ui, "Corto"), true, &times)[5].len(), 1, "si cabe, no sale");
    assert_eq!(texts(|ui| slide_quiet(ui, long), true, &times)[5].len(), 1);
    let below = |all: Vec<Vec<egui::Pos2>>| all[5].iter().filter(|p| p.y >= 24.0).count();
    assert_eq!(below(texts(|ui| path_field(ui, &mut path, "", 150.0), true, &times)), 1);
    assert_eq!(below(texts(|ui| path_field(ui, &mut path, "", 150.0), false, &times)), 0);
}

#[test]
fn long_text_slides_only_under_the_mouse() {
    let long = r"D:\Una carpeta\Con un nombre larguísimo\Que no cabe en la ventana";
    let mut path = long.to_owned();
    let times = [0.0, 0.1, 0.2, 1.5, 60.0, 61.0];
    let check = |x: Vec<f32>, what: &str| {
        assert_eq!(x[1], x[2], "{what}: espera un momento");
        assert!(x[3] < x[1] - 50.0 && x[4] < x[3], "{what}: avanza {x:?}");
        assert_eq!(x[4], x[5], "{what}: se queda al final");
    };
    check(text_left(|ui| _ = slide(ui, long), true, &times), "texto");
    check(text_left(|ui| path_field(ui, &mut path, "", 150.0), true, &times), "campo");
    let still = text_left(|ui| _ = slide(ui, long), false, &times);
    assert!(still.iter().all(|x| *x == still[0]));
    let short = text_left(|ui| _ = slide(ui, "Corto"), true, &times);
    assert!(short.iter().all(|x| *x == short[0]));
}

#[test]
fn every_palette_is_readable() {
    for (i, p) in PALETTES.iter().enumerate() {
        for (name, text) in [("text", p.text), ("weak", p.text_weak), ("teal", p.teal), ("ok", p.ok), ("warn", p.warn), ("error", p.error)] {
            for (on, back) in [("bg", p.bg), ("surface", p.surface)] {
                let c = contrast(text, back);
                assert!(c >= 4.5, "paleta {i}: {name} sobre {on} = {c:.2}");
            }
        }
        assert!(contrast(p.text, p.control) >= 4.5 && contrast(p.text, p.selected) >= 4.5, "paleta {i}: botones");
        for lit in [0.0, 1.0] {
            assert!(contrast(Color32::WHITE, p.pointed(p.accent, lit)) >= 4.5, "paleta {i}: botón principal, señalado {lit}");
        }
        // Un borde que hay que ver pide 3.
        assert!(contrast(p.field_edge, p.field) >= 3.0 && contrast(p.field_edge, p.surface) >= 3.0, "paleta {i}: campos");
    }
}

#[test]
fn scale_steps_and_limits() {
    assert_eq!([SCALE_MIN, SCALE_DEFAULT, SCALE_MAX].map(percent), [50.0, 100.0, 200.0]);
    assert_eq!([SCALE_MIN, SCALE_MAX].map(percent), [50.0, 200.0]);
    assert_eq!(clamp_scale(0.9), SCALE_DEFAULT);
    // Los tamaños guardados por versiones anteriores siguen casi iguales.
    assert_eq!([0.7, 0.8, 1.0].map(|z| percent(clamp_scale(z))), [80.0, 90.0, 110.0]);
    assert_eq!(percent(from_percent(133.0)), 135.0);
    assert_eq!(clamp_scale(0.1), SCALE_MIN);
    assert_eq!(clamp_scale(5.0), SCALE_MAX);
    // 4K al 150 %, 1080p al 100 % y al 150 %, y un portátil pequeño.
    let fits = |x, y| percent(scale_that_fits(Vec2::new(x, y)));
    assert_eq!(fits(2560.0, 1440.0), 200.0);
    assert_eq!(fits(1920.0, 1080.0), 200.0);
    assert_eq!(fits(1280.0, 720.0), 145.0);
    assert_eq!(fits(1024.0, 600.0), 120.0);
    assert_eq!(fits(800.0, 480.0), 100.0);
}

#[test]
fn drive_colors_follow_how_full_it_is() {
    assert_eq!([0.2, 0.69, 0.7, 0.89, 0.9, 1.0].map(level), {
        let c = colors();
        [c.teal, c.teal, c.warn, c.warn, c.error, c.error]
    });
}

/// Dónde empieza una página de `alto` en una ventana de 600, fotograma a fotograma.
#[test]
fn a_short_page_is_centered_and_grows_down() {
    let ctx = egui::Context::default();
    let top_with = |height: f32, key: u8| {
        let mut top = 0.0;
        for _ in 0..40 {
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(400.0, 600.0));
            let _ = ctx.run(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ctx| {
                egui::CentralPanel::default().frame(egui::Frame::none()).show(ctx, |ui| {
                    top = middle(ui, key, |ui| ui.allocate_space(Vec2::new(100.0, height)).1.top());
                });
            });
        }
        top.round()
    };
    assert_eq!(top_with(200.0, 0), 160.0);
    assert_eq!(top_with(300.0, 0), 160.0, "crece hacia abajo");
    assert_eq!(top_with(500.0, 0), 100.0, "sube lo justo para caber");
    assert_eq!(top_with(200.0, 1), 160.0, "otra página se vuelve a centrar");
    assert_eq!(top_with(900.0, 2), 0.0);
}

#[test]
fn a_page_that_grows_goes_up_little_by_little() {
    let ctx = egui::Context::default();
    motion::tests::pretend(&ctx, crate::core::effects::Preset::Balanced, true);
    let mut tops = Vec::new();
    for n in 0..30 {
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(400.0, 600.0));
        let _ = ctx.run(egui::RawInput { screen_rect: Some(screen), time: Some(1.0 + f64::from(n) * 0.03), ..Default::default() }, |ctx| {
            egui::CentralPanel::default().frame(egui::Frame::none()).show(ctx, |ui| {
                let top = middle(ui, "crece", |ui| ui.allocate_space(Vec2::new(100.0, if n < 10 { 200.0 } else { 560.0 })).1.top());
                if n > 5 {
                    tops.push(top);
                }
            });
        });
    }
    assert!(tops.windows(2).all(|w| w[1] <= w[0] + 0.01 && w[0] - w[1] < 60.0), "{tops:?}");
    assert!((tops[0] - 160.0).abs() < 0.5 && (tops[tops.len() - 1] - 40.0).abs() < 0.5, "{tops:?}");
}

/// Por fotograma (180 por segundo): dónde queda la cabecera que se abre en el 6 y el final de lo suyo. `other`: lo
/// que mide otra cosa, encima, que se cierra a la vez. Se vuelve a cerrar en el 100.
fn opening(before: f32, other: f32, body: f32, after: f32) -> Vec<(f32, f32)> {
    let ctx = egui::Context::default();
    let mut seen = Vec::new();
    for n in 0..200 {
        let time = 1.0 + f64::from(n) / 180.0;
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(600.0, 500.0));
        let mut at = (0.0, 0.0);
        let _ = ctx.run(egui::RawInput { screen_rect: Some(screen), time: Some(time), ..Default::default() }, |ctx| {
            motion::tests::pretend(ctx, crate::core::effects::Preset::Balanced, true);
            egui::CentralPanel::default().frame(egui::Frame::none()).show(ctx, |ui| middle(ui, "list", |ui| page_scroll(ui, "rows", |ui| {
                unfold(ui, "other", other > 0.0 && n <= 5, |ui| ui.allocate_space(Vec2::new(300.0, other)));
                ui.add_space(before);
                let head = ui.allocate_space(Vec2::new(300.0, 50.0)).1;
                unfold(ui, "g", n > 5 && n < 100, |ui| ui.allocate_space(Vec2::new(300.0, body)));
                at = (head.top(), ui.cursor().top());
                ui.add_space(after);
            })));
        });
        seen.push(at);
    }
    seen
}

#[test]
fn what_opens_and_the_page_move_as_one() {
    // Al fondo con más debajo, centrada que se queda sin sitio, centrada con sitio, la última de todas y dos con
    // otra que se cierra encima.
    for (before, other, after) in [(390.0, 0.0, 600.0), (200.0, 0.0, 60.0), (20.0, 0.0, 100.0), (430.0, 0.0, 0.0), (180.0, 200.0, 600.0), (100.0, 250.0, 0.0)] {
        let all = opening(before, other, 260.0, after);
        let seen = &all[..99];
        let steps: Vec<f32> = seen.windows(2).skip(4).map(|w| w[1].0 - w[0].0).collect();
        let info = format!("{before}, {other}: {steps:.1?}");
        assert!(steps.iter().all(|s| (-9.5..0.1).contains(s)), "ni tirones ni vuelta atrás. {info}");
        // Una vez en marcha, cada paso se parece al de antes, y no se para hasta llegar.
        let (first, last) = (steps.iter().position(|s| *s < -0.05).unwrap(), steps.iter().rposition(|s| *s < -0.05).unwrap());
        assert!(first < 8, "sale con el clic. {info}");
        assert!(steps[first..=last].windows(2).all(|w| w[1] < 0.0 && (w[1] - w[0]).abs() < 1.2), "sin parones. {info}");
        let hidden = seen[4..].iter().map(|s| s.1 - 500.0).fold(0.0, f32::max);
        assert!(hidden < 20.0, "{info}: no se abre a escondidas: {hidden}");
        let end = seen[98];
        assert!(end.0 >= 0.0 && end.1 <= 501.0, "{info}: se ve entero: {end:?}");
        // Al cerrarse, la cabecera no se va hacia arriba ni da tirones.
        let steps: Vec<f32> = all[99..].windows(2).map(|w| w[1].0 - w[0].0).collect();
        assert!(steps.iter().all(|s| (-0.1..9.5).contains(s)), "al cerrarse, {before}, {other}: {steps:.1?}");
    }
}

#[test]
fn a_centered_list_grows_down_and_then_scrolls() {
    let ctx = egui::Context::default();
    let page = |height: f32| {
        let (mut top, mut shown) = (0.0, 0.0);
        for _ in 0..40 {
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(600.0, 500.0));
            let _ = ctx.run(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ctx| {
                egui::CentralPanel::default().frame(egui::Frame::none()).show(ctx, |ui| {
                    let out = middle(ui, "list", |ui| {
                        page_scroll(ui, "rows", |ui| ui.add_space(height));
                        ui.min_rect()
                    });
                    (top, shown) = (out.top(), out.height());
                });
            });
        }
        (top.round(), shown.round())
    };
    assert_eq!(page(200.0), (120.0, 200.0), "algo por encima del centro");
    assert_eq!(page(300.0), (120.0, 300.0), "crece hacia abajo");
    assert_eq!(page(450.0), (50.0, 450.0), "sube lo justo para caber");
    assert_eq!(page(2000.0), (0.0, 500.0), "y si no cabe, se desplaza");
}
