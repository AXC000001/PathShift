use eframe::egui;

use crate::core::effects::Preset;
use crate::core::keys::Act;
use crate::core::safe_fs::test_util::TempDir;
use crate::core::settings::Settings;
use crate::ui::{motion, theme};
use super::{Group, SettingsState, show};
use super::expert::Toggle;
use super::look::{size_options, SIZES};

#[test]
fn the_scroll_bar_arrives_with_its_section() {
    let ctx = egui::Context::default();
    theme::apply(&ctx);
    let mut st = SettingsState::with(None, Settings::default());
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 500.0));
    // Dónde está la barrita (y su fondo) y el recuadro grande de arriba.
    let mut look = |time: f64, group: Group| {
        st.group = group;
        let out = ctx.run(egui::RawInput { screen_rect: Some(screen), time: Some(time), ..Default::default() }, |ctx| {
            motion::tests::pretend(ctx, Preset::Balanced, true);
            egui::CentralPanel::default().frame(egui::Frame::none().inner_margin(30.0)).show(ctx, |ui| show(ui, &mut st));
        });
        let rects = || out.shapes.iter().rev().filter_map(|s| if let egui::Shape::Rect(r) = &s.shape { Some(r.rect) } else { None });
        let bar = rects().find(|r| r.width() < 14.0 && r.height() > 100.0).expect("hay barrita");
        let card = rects().find(|r| r.width() > 700.0 && r.width() < 990.0 && r.height() > 60.0).expect("hay recuadro");
        (bar.center().x, card.right())
    };
    look(1.0, Group::Look);
    look(1.01, Group::Look);
    look(1.02, Group::Effects);
    let moving = look(1.08, Group::Effects);
    look(3.0, Group::Effects);
    let still = look(3.01, Group::Effects);
    let (bar, card) = (moving.0 - still.0, moving.1 - still.1);
    assert!(card > 5.0 && (bar - card).abs() < 2.0, "el recuadro se aparta {card} y la barrita {bar}");
}

/// La sección «Efectos» en una ventana, con Windows de un modo u otro.
fn effects_page(st: &mut SettingsState, windows: bool, clicks: &[egui::Pos2]) -> Vec<(String, egui::Pos2)> {
    let ctx = egui::Context::default();
    theme::apply(&ctx);
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1100.0, 1400.0));
    let mut texts = Vec::new();
    let mut frame = |events: Vec<egui::Event>| {
        let out = ctx.run(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ctx| {
            motion::tests::pretend(ctx, Preset::Off, windows);
            egui::CentralPanel::default().show(ctx, |ui| show(ui, st));
        });
        texts = out.shapes.iter().filter_map(|s| match &s.shape {
            egui::Shape::Text(t) => Some((t.galley.text().to_owned(), t.pos + t.galley.size() / 2.0)),
            _ => None,
        }).collect();
    };
    frame(vec![]);
    frame(vec![]);
    for at in clicks {
        let button = |pressed| egui::Event::PointerButton { pos: *at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        frame(vec![egui::Event::PointerMoved(*at)]);
        frame(vec![button(true)]);
        frame(vec![button(false)]);
        frame(vec![]);
    }
    texts
}

#[test]
fn effects_can_be_chosen_only_if_windows_moves() {
    let tmp = TempDir::new();
    let path = tmp.path().join("settings.json");
    let mut st = SettingsState::with(Some(path.clone()), Settings::default());
    st.group = Group::Effects;
    let find = |texts: &[(String, egui::Pos2)], what: &str| texts.iter().find(|t| t.0 == what).unwrap_or_else(|| panic!("falta {what}")).1;
    let texts = effects_page(&mut st, false, &[]);
    assert!(texts.iter().any(|t| t.0.contains("tiene las animaciones apagadas")));
    let calm = find(&texts, "Tranquilo");
    effects_page(&mut st, false, &[calm]);
    assert_eq!(st.settings.effects.preset(), Some(Preset::Balanced), "con Windows apagado no se toca");
    let calm = find(&effects_page(&mut st, true, &[]), "Tranquilo");
    let texts = effects_page(&mut st, true, &[calm]);
    assert_eq!(Settings::load(&path).effects.preset(), Some(Preset::Calm));
    // Al pulsar la fila salen sus deslizadores; el efecto no cambia.
    let texts = effects_page(&mut st, true, &[find(&texts, "Rebote")]);
    find(&texts, "Intensidad");
    find(&texts, "Velocidad");
    assert_eq!(st.settings.effects.preset(), Some(Preset::Calm));
}

#[test]
fn sizes_that_fit_and_the_custom_one() {
    let sizes = |current, custom, max| size_options(current, custom, max).iter().map(|o| o.value).collect::<Vec<_>>();
    assert_eq!(sizes(100, None, 200), SIZES);
    assert_eq!(sizes(100, Some(135), 200), [50, 75, 100, 125, 150, 175, 200, 135]);
    assert_eq!(sizes(90, Some(135), 145), [50, 75, 100, 125, 90], "manda el que se usa");
    assert_eq!(sizes(100, Some(135), 120), [50, 75, 100], "solo lo que cabe");
    assert_eq!(sizes(150, None, 145), [50, 75, 100, 125, 150], "el actual sale siempre");
}

#[test]
fn the_keys_can_be_changed() {
    // Sin archivo detrás: no guarda nada.
    let mut st = SettingsState::with(None, Settings::default());
    let ctx = egui::Context::default();
    let press = |st: &mut SettingsState, key, ctrl| {
        let modifiers = egui::Modifiers { ctrl, command: ctrl, ..Default::default() };
        let events = [true, false].map(|pressed| egui::Event::Key { key, physical_key: None, pressed, repeat: false, modifiers }).to_vec();
        let mut hit = None;
        let _ = ctx.run(egui::RawInput { events, ..Default::default() }, |ctx| hit = hit.or(st.key_pressed(ctx)));
        hit
    };
    let (panel, links) = (Some(Act::Panel), Some(Act::Links));
    assert_eq!(press(&mut st, egui::Key::B, true), panel);
    assert_eq!((press(&mut st, egui::Key::B, false), press(&mut st, egui::Key::Num3, true)), (None, links));
    st.catching = panel;
    assert_eq!(press(&mut st, egui::Key::J, false), None);
    assert!(st.is_catching() && st.key_error.is_some(), "una letra suelta no vale");
    assert_eq!(press(&mut st, egui::Key::Num3, true), None);
    assert!(st.is_catching() && st.key_error.as_ref().unwrap().contains("Mis enlaces"), "dice de quién es");
    assert_eq!(press(&mut st, egui::Key::J, true), None);
    assert!(!st.is_catching() && st.key_error.is_none());
    assert_eq!((press(&mut st, egui::Key::J, true), press(&mut st, egui::Key::B, true)), (panel, None));
    st.catching = panel;
    press(&mut st, egui::Key::Escape, false);
    assert!(!st.is_catching() && press(&mut st, egui::Key::J, true) == panel, "Esc la deja como estaba");
    st.catching = panel;
    st.stop_catching();
    assert_eq!(press(&mut st, egui::Key::J, true), panel, "fuera de Configuración vuelve a ser la tecla de siempre");
}

#[test]
fn the_nanny_turns_every_dangerous_option_off() {
    let mut s = Settings::default();
    Toggle::Expert.set(&mut s, true);
    for danger in Toggle::DANGEROUS {
        assert!(!danger.get(&s), "apagada de inicio");
        danger.set(&mut s, true);
    }
    assert!(s.preflight().no_backups && s.preflight().permanent && s.one_click());
    Toggle::Expert.set(&mut s, false);
    assert!(!Toggle::DANGEROUS.iter().any(|d| d.get(&s)));
}
