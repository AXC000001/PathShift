//! Interfaz: colores, tamaño y dónde va cada cosa.

use eframe::egui;

use crate::tr;
use crate::core::i18n::{os, t};
use crate::core::interface::{Interface, MenuPlace, PanelView};
use crate::core::keys::Act;
use crate::core::settings::ColorMode;
use crate::ui::{motion, theme};
use crate::ui::create_link::label_cell;
use crate::ui::stepper::Choice;
use super::{choice_row, SettingsState, split_line};

/// Colores y tamaño.
pub(super) fn look_section(ui: &mut egui::Ui, st: &mut SettingsState) {
    theme::card(ui, None, |ui| {
        colors_rows(ui, st);
        split_line(ui);
        scale_rows(ui, st);
    });
}

/// Dónde va el menú y cómo se ven los atajos y los discos.
pub(super) fn place_section(ui: &mut egui::Ui, st: &mut SettingsState) {
    let mut new = st.settings.interface.clone();
    theme::card(ui, Some(t("Menú y paneles", "Menu and panels")), |ui| {
        set_row(ui, t("Lugar del menú", "Menu position"), &mut new.menu, &[
            (MenuPlace::Left, t("Izquierda", "Left")),
            (MenuPlace::Top, t("Arriba", "Top")),
            (MenuPlace::Right, t("Derecha", "Right")),
            (MenuPlace::Bottom, t("Abajo", "Bottom")),
        ]);
        set_row(ui, t("Nombres del menú", "Menu names"), &mut new.names, &[
            (false, t("Al pasar el mouse", "On mouse over")),
            (true, t("Siempre a la vista", "Always visible")),
        ]);
        split_line(ui);
        set_row(ui, t("Ver atajos y discos", "Shortcuts and drives"), &mut new.panel, &[
            (PanelView::Hover, t("Al pasar el mouse", "On mouse over")),
            (PanelView::Always, t("Siempre a la vista", "Always visible")),
            (PanelView::Hidden, t("Oculto", "Hidden")),
        ]);
        set_row(ui, t("Lado de la tarjeta", "Card side"), &mut new.panel_right, &[(false, t("Izquierda", "Left")), (true, t("Derecha", "Right"))]);
        let looks = [(false, t("Lista", "List")), (true, t("Cuadrícula", "Grid"))];
        set_row(ui, t("Atajos", "Shortcuts"), &mut new.shortcuts_grid, &looks);
        set_row(ui, t("Discos", "Drives"), &mut new.drives_grid, &looks);
        let note = t(
            "En una ventana estrecha, lo que está siempre a la vista se encoge para no quitarle sitio a la página.",
            "In a narrow window, whatever is always visible shrinks so the page keeps its room.",
        );
        hint(ui, "shrinks", new.names || new.panel == PanelView::Always, note);
        let keys = st.key_text(Act::Panel);
        theme::help(ui, &tr!(
            "{keys} enseña o guarda los atajos y discos. La tarjeta se mueve arrastrando su título; el borde cambia \
             su ancho, y las líneas entre sus partes, el alto de cada una.",
            "{keys} shows or hides the shortcuts and drives. Drag the card by its title to move it; its edge changes \
             its width, and the lines between its parts, the height of each one.",
        ));
        let factory = Interface::default();
        if ui.add_enabled(new != factory, theme::button(t("Restaurar interfaz", "Restore interface"))).clicked() {
            new = factory;
        }
    });
    if new != st.settings.interface {
        st.settings.interface = new;
        st.persist_or_warn();
    }
}

fn set_row<T: PartialEq + Copy>(ui: &mut egui::Ui, label: &str, value: &mut T, options: &[(T, &str)]) {
    let options: Vec<_> = options.iter().map(|(v, name)| Choice::new(*v, *name)).collect();
    if let Some(v) = choice_row(ui, label, *value, &options) {
        *value = v;
    }
}

/// Colores de la app. Se aplican al momento y se guardan.
fn colors_rows(ui: &mut egui::Ui, st: &mut SettingsState) {
    let options = [
        (ColorMode::Windows, os!(t("Según Windows", "Same as Windows"), t("Según el sistema", "Same as the system"))),
        (ColorMode::Abyss, t("Abismo", "Abyss")),
        (ColorMode::Deep, t("Profundo", "Deep blue")),
        (ColorMode::Retro, t("Retro (el original)", "Retro (the original)")),
        (ColorMode::Dark, t("Oscuro", "Dark")),
        (ColorMode::Light, t("Claro", "Light")),
    ]
    .map(|(mode, name)| Choice { value: mode, name: name.to_owned(), sample: Some(theme::sample(mode)) });
    if let Some(new) = choice_row(ui, t("Colores", "Colors"), st.settings.colors, &options) {
        st.settings.colors = new;
        st.persist_or_warn();
    }
    let desktop = os!("Windows", t("tu escritorio", "your desktop"));
    let note = tr!("Cambia solo cuando cambias {desktop} entre claro y oscuro.", "Changes by itself when you switch {desktop} between light and dark.");
    hint(ui, "windows_colors", st.settings.colors == ColorMode::Windows, &note);
}

/// Una explicación que solo hace falta con cierta opción puesta.
pub(super) fn hint(ui: &mut egui::Ui, id: &str, needed: bool, text: &str) {
    motion::swap(ui, id, needed, |ui| {
        if needed {
            theme::help(ui, text);
        }
    });
}

/// Tamaños que se ofrecen, en %.
pub(super) const SIZES: [i32; 7] = [50, 75, 100, 125, 150, 175, 200];

/// Tamaños a elegir: los de siempre que quepan en la pantalla y el personalizado.
pub(super) fn size_options(current: i32, custom: Option<i32>, max: i32) -> Vec<Choice<i32>> {
    let mut out: Vec<_> = SIZES
        .into_iter()
        .filter(|p| *p <= max || *p == current)
        .map(|p| {
            Choice::new(p, match p {
                75 => tr!("Chico · {p} %", "Small · {p} %"),
                100 => tr!("Normal · {p} %", "Normal · {p} %"),
                150 => tr!("Grande · {p} %", "Large · {p} %"),
                _ => format!("{p} %"),
            })
        })
        .collect();
    // El que se está usando manda sobre el guardado.
    let own = Some(current).filter(|p| !SIZES.contains(p)).or(custom.filter(|p| !SIZES.contains(p) && *p <= max));
    out.extend(own.map(|p| Choice::new(p, tr!("Personalizado · {p} %", "Custom · {p} %"))));
    out
}

/// Tamaño de la interfaz: los que se ofrecen y un ajuste fino, que se recuerda aparte.
fn scale_rows(ui: &mut egui::Ui, st: &mut SettingsState) {
    let ctx = ui.ctx().clone();
    let current = ctx.zoom_factor();
    let max = theme::max_scale(&ctx);
    let shown = |z: f32| theme::percent(z) as i32;
    let options = size_options(shown(current), st.settings.custom_scale.map(shown), shown(max));
    if let Some(new) = choice_row(ui, t("Tamaño", "Size"), shown(current), &options) {
        st.scale_draft = None;
        ctx.set_zoom_factor(theme::from_percent(new as f32));
    }
    // Abajo el ajuste fino, a todo lo ancho.
    ui.horizontal(|ui| {
        label_cell(ui, t("Ajuste fino", "Fine tuning"));
        let mut pct = theme::percent(st.scale_draft.unwrap_or(current));
        let range = theme::percent(theme::SCALE_MIN)..=theme::percent(max);
        // Al revés: el número pegado al borde derecho y el deslizador llena el resto.
        let resp = ui
            .with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let number = egui::DragValue::new(&mut pct).range(range.clone()).speed(1.0).fixed_decimals(0).suffix(" %");
                let number = ui.add_sized([80.0, theme::CONTROL_H], number);
                // El punto sale del alto de la fila: así queda de 16.
                ui.spacing_mut().interact_size.y = 20.0;
                ui.spacing_mut().slider_width = ui.available_width().max(80.0);
                let slider = egui::Slider::new(&mut pct, range).step_by(5.0).show_value(false).trailing_fill(true);
                number.union(ui.add(slider))
            })
            .inner;
        // Mientras se arrastra solo cambia el número; al soltar se aplica
        // (si cambiara al instante, el deslizador se movería bajo el ratón).
        if resp.dragged() {
            st.scale_draft = Some(theme::from_percent(pct));
        } else if resp.drag_stopped() || resp.changed() {
            st.scale_draft = None;
            ctx.set_zoom_factor(theme::from_percent(pct));
        }
    });
    let [more, less, normal] = [Act::Bigger, Act::Smaller, Act::Normal].map(|a| st.key_text(a));
    theme::help(ui, &tr!(
        "También con {more} y {less} ({normal} vuelve a Normal). Tu tamaño personalizado se recuerda.",
        "Also with {more} and {less} ({normal} goes back to Normal). Your custom size is remembered.",
    ));
}
