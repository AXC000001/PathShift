//! Efectos: estilos, recuadro de prueba y ajustes de cada uno.

use eframe::egui;
use egui_phosphor::regular as icon;

use crate::tr;
use crate::core::effects::{self, Fx, Preset};
use crate::core::i18n::{os, t};
use crate::ui::{motion, theme, yellow};
use crate::ui::create_link::label_cell;
use super::SettingsState;

/// El recuadro de prueba de los efectos.
#[derive(Default)]
pub(super) struct Sample {
    page: usize,
    big: bool,
    window: bool,
}

/// Estilos ya hechos. Si el sistema no quiere animaciones, manda el sistema.
pub(super) fn style_section(ui: &mut egui::Ui, st: &mut SettingsState) {
    let moves = motion::windows_moves(ui.ctx());
    // El sistema puede cambiarlo con esta página delante.
    ui.ctx().request_repaint_after(std::time::Duration::from_secs(1));
    theme::card(ui, Some(t("Estilo", "Style")), |ui| {
        let now = st.settings.effects.preset();
        let desktop = os!("Windows", t("Tu escritorio", "Your desktop"));
        if moves {
            // En la misma línea: que ajustar a mano no empuje la página bajo el ratón.
            let on = tr!("{desktop} tiene las animaciones encendidas.", "{desktop} has animations turned on.");
            let own = t("Personalizado: lo ajustaste a tu gusto.", "Custom: you adjusted it to your liking.");
            theme::help(ui, &if now.is_none() { format!("{on} {own}") } else { on });
        } else {
            theme::status(ui, yellow(), &tr!(
                "{desktop} tiene las animaciones apagadas, así que aquí también. Tus ajustes se guardan para cuando las enciendas.",
                "{desktop} has animations turned off, so they are off here too. Your settings are kept for when you turn them on.",
            ));
        }
        ui.add_space(4.0);
        ui.add_enabled_ui(moves, |ui| {
            let mut new = now;
            theme::choices(ui, &mut new, &[
                (Some(Preset::Off), icon::PROHIBIT, t("Apagado", "Off"), t("Todo cambia al instante", "Everything changes at once")),
                (Some(Preset::Calm), icon::LEAF, t("Tranquilo", "Calm"), t("Corto y sin adornos", "Short and plain")),
                (Some(Preset::Balanced), icon::SCALES, t("Equilibrado", "Balanced"), t("Como viene de fábrica", "The factory setting")),
                (Some(Preset::Lively), icon::SPARKLE, t("Vivo", "Lively"), t("Más luz y más rebote", "More light and more bounce")),
            ], |_| moves);
            if let Some(preset) = new.filter(|_| new != now) {
                st.settings.effects = preset.effects();
                st.persist_or_warn();
            }
        });
    });
}

/// Un trocito de la app para ver cómo queda.
pub(super) fn sample_section(ui: &mut egui::Ui, st: &mut SettingsState) {
    const HEIGHT: f32 = 168.0;
    let c = theme::colors();
    let moves = motion::windows_moves(ui.ctx());
    theme::card(ui, Some(t("Pruébalo aquí", "Try it here")), |ui| {
        let mut from_button = egui::Pos2::ZERO;
        ui.add_enabled_ui(moves, |ui| {
            ui.horizontal(|ui| {
                if ui.add(theme::button(t("Otra página", "Another page"))).clicked() {
                    st.sample.page = 1 - st.sample.page;
                }
                let size = if st.sample.big { t("Achicar", "Shrink") } else { t("Agrandar", "Enlarge") };
                if ui.add(theme::button(size)).clicked() {
                    st.sample.big = !st.sample.big;
                }
                let window = if st.sample.window { t("Cerrar ventana", "Close window") } else { t("Abrir ventana", "Open window") };
                let button = ui.add(theme::button(window));
                if button.clicked() {
                    st.sample.window = !st.sample.window;
                }
                from_button = button.rect.center();
            });
        });
        let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), HEIGHT), egui::Sense::hover());
        let id = ui.id().with("sample");
        ui.painter().rect(rect, theme::RADIUS, c.bg, egui::Stroke::new(1.0_f32, c.border));
        ui.painter().add(motion::light(ui, id, rect, theme::RADIUS));
        let mut inner = ui.new_child(egui::UiBuilder::new().id_salt("sample").max_rect(rect));
        let ui = &mut inner;
        ui.set_clip_rect(rect.shrink(1.0).intersect(ui.clip_rect()));

        let from = motion::mark(ui);
        motion::turn(ui, "sample", st.sample.page, egui::Vec2::RIGHT, |ui| sample_page(ui, rect, st.sample.page));
        let ctx = ui.ctx().clone();
        let size = motion::follow(&ctx, id.with("size"), if st.sample.big { 1.2 } else { 1.0 }, motion::time(&ctx, Fx::Zoom, 0.2), 0.0);
        motion::bend(ui, from, motion::scale(rect.center(), size, egui::Vec2::ZERO), Some(ui.clip_rect()));

        let play = motion::of(&ctx, Fx::Window);
        let bounce = if st.sample.window { motion::of(&ctx, Fx::Bounce).map_or(0.0, |p| 0.9 * p.strength) } else { 0.0 };
        let open = motion::follow(&ctx, id.with("window"), if st.sample.window { 1.0 } else { 0.0 }, motion::time(&ctx, Fx::Window, 0.24), bounce);
        if open > 0.0 {
            let from = motion::mark(ui);
            ui.scope(|ui| {
                ui.multiply_opacity(open.min(1.0));
                sample_window(ui, egui::Rect::from_center_size(rect.center(), egui::vec2(280.0, 104.0)));
            });
            motion::bend(ui, from, motion::window_pose(rect.center(), open, play.map_or(0.0, |p| p.strength), motion::toward(rect.center(), from_button)), Some(ui.clip_rect()));
        }
    });
}

/// Una página de mentira: título y tres filas.
fn sample_page(ui: &egui::Ui, rect: egui::Rect, page: usize) {
    let c = theme::colors();
    let p = ui.painter();
    let left = rect.left() + theme::PAD;
    let (title, glyph) = if page == 0 { (t("Mover carpeta", "Move folder"), icon::FOLDER) } else { (t("Mis enlaces", "My links"), icon::LINK) };
    p.text(egui::pos2(left, rect.top() + 24.0), egui::Align2::LEFT_CENTER, title, theme::strong_font(theme::SIZE_BODY), c.text);
    for n in 0..3 {
        let row = egui::Rect::from_min_size(egui::pos2(left, rect.top() + 44.0 + n as f32 * 38.0), egui::vec2(rect.width() - 2.0 * theme::PAD, 32.0));
        p.rect(row, theme::RADIUS, c.surface, egui::Stroke::new(1.0_f32, c.border));
        p.text(row.left_center() + egui::vec2(18.0, 0.0), egui::Align2::CENTER_CENTER, glyph, egui::FontId::proportional(theme::ICON), c.teal);
        let part = [0.42, 0.3, 0.36][(n + page) % 3];
        p.rect_filled(egui::Rect::from_center_size(row.left_center() + egui::vec2(36.0 + row.width() * part / 2.0, 0.0), egui::vec2(row.width() * part, 6.0)), 3.0, c.border);
    }
}

fn sample_window(ui: &egui::Ui, rect: egui::Rect) {
    let c = theme::colors();
    let p = ui.painter();
    p.rect(rect, theme::CARD_RADIUS, c.control, egui::Stroke::new(1.0_f32, theme::mix(c.border, c.text_weak, 0.4)));
    p.text(rect.center_top() + egui::vec2(0.0, 26.0), egui::Align2::CENTER_CENTER, t("Una ventana", "A window"), theme::strong_font(theme::SIZE_BODY), c.text);
    p.text(rect.center_top() + egui::vec2(0.0, 52.0), egui::Align2::CENTER_CENTER, t("Se abre y se cierra así.", "It opens and closes like this."), egui::FontId::proportional(theme::SIZE_SMALL), c.text_weak);
    p.rect_filled(egui::Rect::from_center_size(rect.center_bottom() - egui::vec2(0.0, 20.0), egui::vec2(72.0, 14.0)), 7.0, c.accent);
}

fn fx_text(fx: Fx) -> (&'static str, &'static str, &'static str) {
    match fx {
        Fx::Base => (icon::ARROWS_OUT_LINE_VERTICAL, t("Deslizar y desplegar", "Slide and unfold"), t("Lo elegido, las filas que se abren y los pasos", "The selection, rows that open, and the steps")),
        Fx::Scroll => (icon::MOUSE_SCROLL, t("Desplazamiento suave", "Smooth scrolling"), t("La rueda del mouse desliza la página sin saltos", "The mouse wheel glides the page without jumps")),
        Fx::Light => (icon::SUN, t("Luz bajo el mouse", "Light under the mouse"), t("Un brillo tenue en los recuadros grandes", "A faint glow in the big boxes")),
        Fx::Wave => (icon::WAVES, t("Onda al pulsar", "Ripple when pressing"), t("Sale de donde pulsas", "It starts where you press")),
        Fx::Bounce => (icon::BASKETBALL, t("Rebote", "Bounce"), t("Lo que pulsas se hunde un poco y vuelve", "What you press sinks a little and comes back")),
        Fx::Window => (icon::APP_WINDOW, t("Ventanas y listas", "Windows and lists"), t("Las preguntas salen de lo que pulsas y las listas, de lo elegido", "Questions come out of what you press, and lists out of the selection")),
        Fx::Page => (icon::CARDS, t("Zoom entre páginas", "Page zoom"), t("La página se acerca desde el lado de su pestaña", "The page zooms in from the side of its tab")),
        Fx::Zoom => (icon::MAGNIFYING_GLASS_PLUS, t("Zoom de la interfaz", "Interface zoom"), t("Al agrandar o achicar todo", "When you make everything bigger or smaller")),
    }
}

/// Todos, cada uno con su interruptor. Al pulsar la fila salen sus deslizadores.
pub(super) fn fx_section(ui: &mut egui::Ui, st: &mut SettingsState) {
    let moves = motion::windows_moves(ui.ctx());
    theme::card(ui, Some(t("Uno por uno", "One by one")), |ui| {
        ui.add_enabled_ui(moves, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for (n, fx) in Fx::ALL.into_iter().enumerate() {
                if n > 0 {
                    theme::divider(ui);
                }
                fx_row(ui, st, fx);
            }
        });
    });
}

fn fx_row(ui: &mut egui::Ui, st: &mut SettingsState, fx: Fx) {
    let c = theme::colors();
    let (glyph, name, detail) = fx_text(fx);
    let open = st.fx_open == Some(fx);
    let mut new = st.settings.effects.get(fx);
    let color = if new.on { c.teal } else { c.text_weak };
    let mut save = false;
    let pressed = theme::fold_row(ui, name, Some(open), name, (color, glyph), |ui| {
        if theme::switch(ui, new.on, c.teal, name).clicked() {
            new.on = !new.on;
            save = true;
        }
    }, |ui| {
        theme::slide(ui, name);
        theme::slide(ui, egui::RichText::new(detail).size(theme::SIZE_SMALL).color(c.text_weak));
    });
    if pressed {
        st.fx_open = (!open).then_some(fx);
    }
    theme::unfold(ui, name, open, |ui| {
        ui.add_space(12.0);
        ui.add_enabled_ui(new.on, |ui| {
            // Aquí «intensidad» no diría qué cambia.
            let strength = if fx == Fx::Scroll { t("Avance", "Distance") } else { t("Intensidad", "Strength") };
            save |= fx_slider(ui, strength, &mut new.strength, effects::STRENGTH);
            save |= fx_slider(ui, t("Velocidad", "Speed"), &mut new.speed, effects::SPEED);
        });
    });
    // Se ve al momento; se guarda al soltar.
    *st.settings.effects.get_mut(fx) = new;
    if save {
        st.persist_or_warn();
    }
}

/// Nombre, deslizador y número. Devuelve si toca guardar.
fn fx_slider(ui: &mut egui::Ui, name: &str, value: &mut u16, (min, max): (u16, u16)) -> bool {
    ui.horizontal(|ui| {
        ui.add_space(10.0);
        label_cell(ui, name);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add_space(10.0);
            ui.allocate_ui_with_layout(egui::vec2(52.0, theme::CONTROL_H), egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(egui::RichText::new(format!("{value} %")).color(theme::colors().text_weak));
            });
            ui.spacing_mut().interact_size.y = 20.0;
            ui.spacing_mut().slider_width = ui.available_width().max(80.0);
            let resp = ui.add(egui::Slider::new(value, min..=max).step_by(5.0).show_value(false).trailing_fill(true));
            resp.drag_stopped() || (resp.changed() && !resp.dragged())
        })
        .inner
    })
    .inner
}
