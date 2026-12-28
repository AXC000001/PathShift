//! Estilo visual de PathShift. De fábrica sigue a Windows (oscuro neutro o claro);
//! también hay «Abismo» (azul casi negro, detalles en turquesa) y otros azules.
//!
//! Todos los colores y medidas viven aquí: ninguna pantalla inventa los suyos.
//! Para cambiar el aspecto de toda la app basta con tocar las constantes.

use std::sync::atomic::{AtomicUsize, Ordering};

use eframe::egui::{self, Color32, FontId, Margin, RichText, Rounding, Stroke, TextStyle, Vec2};

use super::motion;
use crate::core::detector;
use crate::core::effects::Fx;
use crate::core::settings::ColorMode;

// ---------------------------------------------------------------- colores

/// Juego de colores de la app.
pub struct Palette {
    pub dark: bool,
    /// Fondo de la ventana.
    pub bg: Color32,
    /// Tarjetas, barras y ventanas: un escalón distinto del fondo.
    pub surface: Color32,
    /// Botones en reposo.
    pub control: Color32,
    /// Botones con el ratón encima.
    pub control_hover: Color32,
    /// Bordes finos.
    pub border: Color32,
    /// Cuadros de texto.
    pub field: Color32,
    /// Su borde: más claro que los demás, para que se vea dónde se escribe.
    pub field_edge: Color32,
    /// Fondo de lo seleccionado (opción elegida en un selector).
    pub selected: Color32,
    /// Texto normal.
    pub text: Color32,
    /// Texto secundario (ayudas, datos de menos importancia).
    pub text_weak: Color32,
    /// Azul del icono: el botón principal de cada pantalla (con texto blanco).
    pub accent: Color32,
    pub accent_hover: Color32,
    /// Bajo el ratón, el botón principal se oscurece: aclararlo dejaría su texto poco legible.
    pub accent_darkens: bool,
    /// Turquesa del icono: barras de progreso, datos destacados.
    pub teal: Color32,
    /// Estados: bien, cuidado y error.
    pub ok: Color32,
    pub warn: Color32,
    pub error: Color32,
}

/// «Abismo»: el azul del icono casi en negro.
const ABYSS: Palette = Palette {
    bg: Color32::from_rgb(4, 7, 15),
    surface: Color32::from_rgb(10, 16, 32),
    control: Color32::from_rgb(17, 26, 48),
    control_hover: Color32::from_rgb(26, 39, 69),
    border: Color32::from_rgb(27, 41, 71),
    field: Color32::from_rgb(2, 4, 9),
    field_edge: Color32::from_rgb(82, 98, 128),
    selected: Color32::from_rgb(18, 45, 102),
    text: Color32::from_rgb(230, 236, 247),
    text_weak: Color32::from_rgb(138, 154, 186),
    accent: Color32::from_rgb(25, 75, 210),
    accent_hover: Color32::from_rgb(76, 132, 255),
    accent_darkens: false,
    teal: Color32::from_rgb(15, 181, 165),
    ..RETRO
};

/// «Profundo»: entre «Abismo» y «Retro».
const DEEP: Palette = Palette {
    bg: Color32::from_rgb(8, 13, 24),
    surface: Color32::from_rgb(14, 22, 38),
    control: Color32::from_rgb(22, 33, 58),
    control_hover: Color32::from_rgb(31, 46, 77),
    border: Color32::from_rgb(32, 48, 82),
    field: Color32::from_rgb(5, 9, 18),
    field_edge: Color32::from_rgb(85, 101, 134),
    selected: Color32::from_rgb(23, 54, 111),
    accent: Color32::from_rgb(29, 86, 224),
    teal: Color32::from_rgb(16, 191, 174),
    ..ABYSS
};

/// «Retro»: azul pizarra, los colores con los que nació PathShift.
const RETRO: Palette = Palette {
    dark: true,
    bg: Color32::from_rgb(15, 20, 28),
    surface: Color32::from_rgb(22, 29, 40),
    control: Color32::from_rgb(31, 40, 54),
    control_hover: Color32::from_rgb(41, 53, 71),
    border: Color32::from_rgb(42, 52, 69),
    field: Color32::from_rgb(11, 15, 21),
    field_edge: Color32::from_rgb(95, 106, 123),
    selected: Color32::from_rgb(30, 58, 107),
    text: Color32::from_rgb(227, 232, 239),
    text_weak: Color32::from_rgb(148, 159, 175),
    accent: Color32::from_rgb(37, 99, 235),
    accent_hover: Color32::from_rgb(59, 118, 246),
    accent_darkens: true,
    teal: Color32::from_rgb(20, 184, 166),
    ok: Color32::from_rgb(95, 208, 138),
    warn: Color32::from_rgb(232, 180, 74),
    error: Color32::from_rgb(240, 104, 96),
};

/// «Oscuro»: gris neutro, casi negro.
const DARK: Palette = Palette {
    bg: Color32::from_rgb(11, 11, 11),
    surface: Color32::from_rgb(20, 20, 20),
    control: Color32::from_rgb(32, 32, 32),
    control_hover: Color32::from_rgb(44, 44, 44),
    border: Color32::from_rgb(43, 43, 43),
    field: Color32::from_rgb(6, 6, 6),
    field_edge: Color32::from_rgb(100, 100, 100),
    selected: Color32::from_rgb(34, 64, 116),
    text: Color32::from_rgb(238, 238, 238),
    text_weak: Color32::from_rgb(166, 166, 166),
    error: Color32::from_rgb(244, 118, 110),
    ..RETRO
};

/// «Claro».
const LIGHT: Palette = Palette {
    dark: false,
    bg: Color32::from_rgb(243, 245, 249),
    surface: Color32::from_rgb(255, 255, 255),
    control: Color32::from_rgb(237, 240, 245),
    control_hover: Color32::from_rgb(224, 229, 237),
    border: Color32::from_rgb(207, 214, 224),
    field: Color32::from_rgb(255, 255, 255),
    field_edge: Color32::from_rgb(138, 148, 162),
    selected: Color32::from_rgb(212, 226, 255),
    text: Color32::from_rgb(27, 36, 48),
    text_weak: Color32::from_rgb(88, 100, 117),
    accent: Color32::from_rgb(37, 99, 235),
    accent_hover: Color32::from_rgb(29, 78, 216),
    accent_darkens: true,
    teal: Color32::from_rgb(11, 120, 110),
    ok: Color32::from_rgb(20, 116, 58),
    warn: Color32::from_rgb(146, 88, 0),
    error: Color32::from_rgb(190, 40, 30),
};

impl Palette {
    /// Un botón de color, según cuánto se señala (0.0 a 1.0).
    pub fn pointed(&self, fill: Color32, lit: f32) -> Color32 {
        if fill == self.accent && self.accent_darkens {
            mix(fill, Color32::BLACK, 0.1 * lit)
        } else {
            mix(fill, Color32::WHITE, 0.12 * lit)
        }
    }
}

const PALETTES: [&Palette; 5] = [&ABYSS, &DEEP, &RETRO, &DARK, &LIGHT];
/// Cuál de `PALETTES` está puesta.
static ACTIVE: AtomicUsize = AtomicUsize::new(0);

/// Los colores en uso. Pedirlos en cada dibujo: pueden cambiar con la app abierta.
pub fn colors() -> &'static Palette {
    PALETTES[ACTIVE.load(Ordering::Relaxed)]
}

/// Tres colores que enseñan cómo es cada opción.
pub fn sample(choice: ColorMode) -> [Color32; 3] {
    let of = |p: &Palette| [p.bg, p.accent, p.teal];
    match choice {
        ColorMode::Abyss => of(&ABYSS),
        ColorMode::Deep => of(&DEEP),
        ColorMode::Retro => of(&RETRO),
        ColorMode::Dark => of(&DARK),
        ColorMode::Light => of(&LIGHT),
        ColorMode::Windows => [DARK.bg, DARK.text_weak, LIGHT.bg],
    }
}

/// Cuál de `PALETTES` toca con esa opción.
fn wanted(choice: ColorMode) -> usize {
    match choice {
        ColorMode::Abyss => 0,
        ColorMode::Deep => 1,
        ColorMode::Retro => 2,
        ColorMode::Dark => 3,
        ColorMode::Light => 4,
        ColorMode::Windows if detector::windows_is_light() => 4,
        ColorMode::Windows => 3,
    }
}

/// Los colores van a cambiar en el fotograma siguiente.
pub fn colors_change(choice: ColorMode) -> bool {
    wanted(choice) != ACTIVE.load(Ordering::Relaxed)
}

/// Pone los colores elegidos. Devuelve `true` si cambiaron.
pub fn set_colors(ctx: &egui::Context, choice: ColorMode) -> bool {
    if choice == ColorMode::Windows {
        // Windows puede cambiar con la app quieta: volver a mirar de vez en cuando.
        ctx.request_repaint_after(std::time::Duration::from_secs(2));
    }
    let new = wanted(choice);
    if ACTIVE.swap(new, Ordering::Relaxed) == new {
        return false;
    }
    paint(ctx);
    true
}

/// Lleva los colores en uso a egui y a la barra de título de la ventana.
fn paint(ctx: &egui::Context) {
    let (theme, title_bar) = if colors().dark {
        (egui::Theme::Dark, egui::SystemTheme::Dark)
    } else {
        (egui::Theme::Light, egui::SystemTheme::Light)
    };
    ctx.set_theme(theme);
    ctx.style_mut_of(theme, style);
    ctx.send_viewport_cmd(egui::ViewportCommand::SetTheme(title_bar));
}

// ---------------------------------------------------------------- medidas

/// Esquinas de botones, campos y filas.
pub const RADIUS: f32 = 8.0;
/// Esquinas de tarjetas, listas y ventanas: lo que lleva cosas dentro.
pub const CARD_RADIUS: f32 = 12.0;
/// Alto de los botones y cuadros de texto.
pub const CONTROL_H: f32 = 40.0;
/// Alto de las filas de una lista.
pub const ROW_H: f32 = 32.0;
/// Los espacios salen de 4, 8, 16 y 24. Separación entre bloques de una pantalla.
pub const GAP: f32 = 16.0;
/// Separación entre las filas de un formulario (campos con su botón al lado).
pub const FORM_GAP: f32 = 16.0;
/// Margen interior de las tarjetas.
pub const PAD: f32 = 16.0;

/// Tamaños de letra: solo estos.
pub const SIZE_TITLE: f32 = 22.0;
pub const SIZE_BODY: f32 = 16.0;
pub const SIZE_SMALL: f32 = 14.0;
/// Iconos: junto a un texto, a la cabeza de una fila y los que mandan.
pub const ICON: f32 = 18.0;
pub const ICON_BIG: f32 = 24.0;
pub const ICON_HUGE: f32 = 32.0;

// ---------------------------------------------------------------- tamaño de la interfaz

/// Escala real de lo que se enseña como «100 %».
const SCALE_BASE: f32 = 0.9;
/// Tamaño de inicio: «Normal · 100 %».
pub const SCALE_DEFAULT: f32 = SCALE_BASE;
/// Límites del ajuste fino y de Ctrl + / Ctrl −: 50 % y 200 %. Más pequeño no se podría
/// leer ni el botón para volver.
pub const SCALE_MIN: f32 = 0.5 * SCALE_BASE;
pub const SCALE_MAX: f32 = 2.0 * SCALE_BASE;
/// Lo que cambian Ctrl + y Ctrl −: 10 %.
pub const SCALE_STEP: f32 = 0.1 * SCALE_BASE;

/// Escala real -> el número que ve el usuario.
pub fn percent(z: f32) -> f32 {
    (z / SCALE_BASE * 100.0).round()
}

/// Lo contrario de `percent`.
pub fn from_percent(p: f32) -> f32 {
    clamp_scale(p / 100.0 * SCALE_BASE)
}

/// Lo mínimo que necesita la ventana para que nada se corte (al 100 %).
pub const MIN_WINDOW: Vec2 = Vec2::new(844.0, 500.0);

/// El mayor tamaño de interfaz con el que la ventana aún cabe en este monitor.
pub fn max_scale(ctx: &egui::Context) -> f32 {
    let points = ctx.input(|i| i.viewport().monitor_size).map(|m| m * ctx.zoom_factor());
    points.map_or(SCALE_MAX, scale_that_fits)
}

/// `monitor`: su tamaño, ya descontada la escala de Windows.
fn scale_that_fits(monitor: Vec2) -> f32 {
    const TASKBAR: f32 = 48.0;
    let fits = (monitor.x / MIN_WINDOW.x).min((monitor.y - TASKBAR) / MIN_WINDOW.y);
    ((fits / SCALE_BASE * 20.0).floor() / 20.0 * SCALE_BASE).clamp(SCALE_DEFAULT, SCALE_MAX)
}

/// Redondea a pasos de 5 % (de los que ve el usuario) y lo deja dentro de los límites.
pub fn clamp_scale(z: f32) -> f32 {
    ((z / SCALE_BASE * 20.0).round() / 20.0 * SCALE_BASE).clamp(SCALE_MIN, SCALE_MAX)
}

/// Aplica el estilo a toda la app (al abrir).
pub fn apply(ctx: &egui::Context) {
    ctx.set_fonts(fonts());
    paint(ctx);
    // Ctrl + / Ctrl − / Ctrl 0 los maneja la app (Ctrl 0 vuelve a Normal).
    ctx.options_mut(|o| o.zoom_with_keyboard = false);
}

/// Letra de Windows (Segoe UI), leída del propio sistema: no se distribuye con la
/// app. Si faltara, se usa la que trae egui.
///
/// Iconos (Phosphor): en los textos van como `\u{E…}`; la lista con sus nombres
/// está en `egui_phosphor::regular`.
fn fonts() -> egui::FontDefinitions {
    use egui::{FontData, FontFamily};
    let mut fonts = egui::FontDefinitions::default();
    egui_phosphor::add_to_fonts(&mut fonts, egui_phosphor::Variant::Regular);
    let mut strong = fonts.families[&FontFamily::Proportional].clone();
    let dir = std::env::var_os("SystemRoot").map(|r| std::path::Path::new(&r).join("Fonts"));
    let read = |file: &str| dir.as_ref().and_then(|d| std::fs::read(d.join(file)).ok());
    if let Some(data) = read("segoeui.ttf") {
        fonts.font_data.insert("segoe".into(), FontData::from_owned(data));
        fonts.families.entry(FontFamily::Proportional).or_default().insert(0, "segoe".into());
    }
    if let Some(data) = read("seguisb.ttf") {
        fonts.font_data.insert("segoe-strong".into(), FontData::from_owned(data));
        strong.insert(0, "segoe-strong".into());
    }
    fonts.families.insert(FontFamily::Name(STRONG.into()), strong);
    fonts
}

/// Nombre de la letra seminegrita, para los títulos.
const STRONG: &str = "strong";

/// Texto de título (seminegrita).
pub fn title(text: impl Into<String>) -> RichText {
    RichText::new(text).font(strong_font(SIZE_TITLE)).color(colors().text)
}

/// La letra seminegrita, para lo que se pinta a mano.
pub fn strong_font(size: f32) -> FontId {
    FontId::new(size, egui::FontFamily::Name(STRONG.into()))
}

fn style(s: &mut egui::Style) {

    use egui::FontFamily::{Monospace, Proportional};
    s.text_styles = [
        (TextStyle::Heading, FontId::new(SIZE_TITLE, Proportional)),
        (TextStyle::Body, FontId::new(SIZE_BODY, Proportional)),
        (TextStyle::Button, FontId::new(SIZE_BODY, Proportional)),
        (TextStyle::Small, FontId::new(SIZE_SMALL, Proportional)),
        (TextStyle::Monospace, FontId::new(SIZE_SMALL, Monospace)),
    ]
    .into();

    let sp = &mut s.spacing;
    sp.item_spacing = Vec2::splat(8.0);
    sp.button_padding = Vec2::new(16.0, 8.0);
    sp.interact_size = Vec2::new(CONTROL_H, CONTROL_H);
    sp.window_margin = Margin::same(PAD);
    sp.menu_margin = Margin::same(8.0);
    sp.icon_width = 19.0;
    sp.icon_width_inner = 11.0;

    let v = &mut s.visuals;
    let r = Rounding::same(RADIUS);
    v.dark_mode = colors().dark;
    v.override_text_color = None;
    v.panel_fill = colors().bg;
    v.window_fill = colors().surface;
    v.window_stroke = Stroke::new(1.0_f32, colors().border);
    v.window_rounding = Rounding::same(CARD_RADIUS);
    v.menu_rounding = r;
    v.faint_bg_color = colors().surface;
    v.extreme_bg_color = colors().field;
    v.code_bg_color = colors().field;
    v.hyperlink_color = colors().teal;
    v.warn_fg_color = colors().warn;
    v.error_fg_color = colors().error;
    // Texto marcado y parte llena de los deslizadores; en claro, un azul que deje leer.
    v.selection.bg_fill = if colors().dark { colors().accent } else { Color32::from_rgb(150, 190, 255) };
    v.selection.stroke = Stroke::new(1.0_f32, colors().accent_hover);
    v.slider_trailing_fill = true;
    v.collapsing_header_frame = true;

    let w = &mut v.widgets;
    w.noninteractive.bg_fill = colors().surface;
    w.noninteractive.weak_bg_fill = colors().surface;
    w.noninteractive.bg_stroke = Stroke::new(1.0_f32, colors().border);
    w.noninteractive.fg_stroke = Stroke::new(1.0_f32, colors().text);
    w.noninteractive.rounding = r;

    for (wv, fill, stroke) in [
        (&mut w.inactive, colors().control, colors().border),
        (&mut w.hovered, colors().control_hover, colors().text_weak),
        (&mut w.active, colors().control_hover, colors().teal),
        (&mut w.open, colors().control_hover, colors().border),
    ] {
        wv.bg_fill = fill;
        wv.weak_bg_fill = fill;
        wv.bg_stroke = Stroke::new(1.0_f32, stroke);
        wv.fg_stroke = Stroke::new(1.5_f32, colors().text);
        wv.rounding = r;
        wv.expansion = 0.0;
    }
    // Las casillas y los deslizadores usan `bg_fill` para su interior.
    w.inactive.bg_fill = if colors().dark { colors().field } else { colors().border };
}

// ---------------------------------------------------------------- piezas

/// Borde de lo que flota: se tiene que distinguir de cualquier fondo.
pub fn list_edge() -> Color32 {
    mix(colors().border, colors().text_weak, 0.4)
}

/// Un botón normal. Todos salen de aquí: llevan los efectos.
pub fn button(text: impl Into<egui::WidgetText>) -> motion::Button {
    motion::Button::new(text)
}

/// El botón importante de la pantalla (solo uno a la vista).
pub fn primary(text: &str) -> motion::Button {
    button(RichText::new(text).color(Color32::WHITE))
        .fill(colors().accent)
        .stroke(Stroke::new(1.0_f32, colors().accent))
        .min_size(Vec2::new(0.0, CONTROL_H))
}

/// Un texto que se puede pulsar, sin forma de botón («Ver detalles», «Cambiar»).
pub fn quiet(text: impl Into<String>) -> motion::Button {
    button(RichText::new(text).size(SIZE_SMALL).color(colors().text_weak)).flat()
}

/// Un botón que propone el siguiente paso de una fila (p. ej. «Reparar»).
pub fn suggested(text: impl Into<String>) -> motion::Button {
    button(text.into()).fill(colors().selected).stroke(Stroke::new(1.0_f32, colors().accent))
}

/// Cuánto tarda en abrirse o cerrarse algo.
pub const OPENING: f32 = 0.24;

/// Pasa de 0.0 a 1.0 en `seconds` cuando `on`, arrancando y frenando suave. Al instante si
/// «Deslizar y desplegar» está apagado aquí o en Windows.
pub fn ease(ui: &egui::Ui, id: egui::Id, on: bool, seconds: f32) -> f32 {
    ease_in(ui.ctx(), id, on, seconds)
}

/// Como `ease`, para lo que flota y no tiene `Ui`.
pub fn ease_in(ctx: &egui::Context, id: egui::Id, on: bool, seconds: f32) -> f32 {
    motion::soft(ctx, id, on, motion::time(ctx, Fx::Base, seconds))
}

/// Lo que se va a dibujar en `ui` aparece poco a poco cuando cambia `what` (otra página, otro
/// momento). La primera vez, no.
pub fn appear(ui: &mut egui::Ui, id: impl std::hash::Hash, what: impl std::hash::Hash) {
    const SECONDS: f64 = 0.14;
    let id = egui::Id::new(("appear", id));
    let (now, what) = (motion::now(ui.ctx()), egui::Id::new(what));
    let (seen, since) = ui.data(|d| d.get_temp::<(egui::Id, f64)>(id)).unwrap_or((what, f64::MIN));
    let since = if seen == what { since } else { now };
    ui.data_mut(|d| d.insert_temp(id, (what, since)));
    let Some(play) = motion::of(ui.ctx(), Fx::Base) else { return };
    let part = ((now - since) / SECONDS) as f32 / play.pace;
    if part < 1.0 {
        ui.multiply_opacity(egui::lerp((1.0 - 0.8 * play.strength).max(0.0)..=1.0, part.max(0.0)));
        ui.ctx().request_repaint();
    }
}

/// Fila con icono a la izquierda, textos en medio y `right` al final.
pub fn row(
    ui: &mut egui::Ui,
    id: impl std::hash::Hash,
    icon: (Color32, &str),
    right: impl FnOnce(&mut egui::Ui),
    texts: impl FnOnce(&mut egui::Ui),
) {
    let left = |ui: &mut egui::Ui| {
        ui.label(RichText::new(icon.1).size(ICON_BIG).color(icon.0));
    };
    row_with(ui, id, left, right, texts);
}

/// Aire a los lados de una fila que se abre: su fondo llega más allá de lo que lleva dentro.
const FOLD_PAD: f32 = 10.0;

/// La casilla de una fila que se puede elegir. `on`: `None` si solo lo está una parte.
pub struct Tick {
    pub on: Option<bool>,
    pub name: String,
}

/// Lo que se pulsó en una fila.
#[derive(Default)]
pub struct Pressed {
    pub row: bool,
    pub tick: bool,
}

/// Fila que se abre al pulsar en cualquier parte de ella (menos en sus botones): cambia de tono
/// bajo el ratón y destella al pulsarla. `open`: `None` si ahora no se puede abrir. Devuelve si
/// se pulsó; lo que sale debajo, con `unfold`.
pub fn fold_row(
    ui: &mut egui::Ui,
    id: impl std::hash::Hash,
    open: Option<bool>,
    name: &str,
    icon: (Color32, &str),
    right: impl FnOnce(&mut egui::Ui),
    texts: impl FnOnce(&mut egui::Ui),
) -> bool {
    ticked_row(ui, id, open, name, None, icon, right, texts).row
}

/// Como `fold_row`, con una casilla delante. `tick`: `None` si en la lista no hay casillas, y
/// `Some(None)` si esta fila no la lleva pero las demás sí (se deja su hueco).
#[allow(clippy::too_many_arguments)]
pub fn ticked_row(
    ui: &mut egui::Ui,
    id: impl std::hash::Hash,
    open: Option<bool>,
    name: &str,
    tick: Option<Option<Tick>>,
    icon: (Color32, &str),
    right: impl FnOnce(&mut egui::Ui),
    texts: impl FnOnce(&mut egui::Ui),
) -> Pressed {
    // Se registra antes que los botones de la fila: así ellos quedan encima.
    let key = ui.id().with(("fold", id));
    let height = ui.data(|d| d.get_temp::<f32>(key)).unwrap_or(CONTROL_H);
    let area = egui::Rect::from_min_size(ui.cursor().min, Vec2::new(ui.available_width(), height)).expand2(Vec2::new(0.0, 7.0));
    let mut pressed = Pressed::default();
    if let Some(open) = open {
        let resp = ui.interact(area, key, egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::CollapsingHeader, ui.is_enabled(), open, name));
        fold_back(ui, area, &resp, open);
        pressed.row = resp.clicked();
    }
    let ticked = &mut pressed.tick;
    let left = |ui: &mut egui::Ui| {
        if let Some(tick) = tick {
            let size = Vec2::splat(ICON_BIG);
            match tick {
                Some(tick) => {
                    let mut on = tick.on == Some(true);
                    let resp = ui
                        .scope(|ui| {
                            ui.spacing_mut().interact_size = size;
                            let marked = tick.on != Some(false);
                            let w = &mut ui.visuals_mut().widgets;
                            for look in [&mut w.inactive, &mut w.hovered, &mut w.active] {
                                look.rounding = Rounding::same(4.0);
                                look.bg_fill = colors().field;
                                look.bg_stroke = Stroke::new(1.5_f32, if marked { colors().accent } else { colors().text_weak });
                                if marked {
                                    look.bg_fill = colors().accent;
                                    look.fg_stroke = Stroke::new(2.0_f32, Color32::WHITE);
                                }
                            }
                            ui.add_sized(size, egui::Checkbox::without_text(&mut on).indeterminate(tick.on.is_none()))
                        })
                        .inner;
                    resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Checkbox, true, on, &tick.name));
                    *ticked = resp.clicked();
                }
                None => _ = ui.allocate_space(size),
            }
            ui.add_space(4.0);
        }
        ui.label(RichText::new(icon.1).size(ICON_BIG).color(icon.0));
    };
    let drawn = egui::Frame::none().inner_margin(egui::Margin::symmetric(FOLD_PAD, 0.0)).show(ui, |ui| {
        // Un texto que se puede seleccionar se quedaría con el clic.
        ui.style_mut().interaction.selectable_labels = false;
        row_with(ui, key, left, |ui| {
            if let Some(open) = open {
                let color = if open || ui.rect_contains_pointer(area) { colors().text } else { colors().text_weak };
                caret(ui, key.with("caret"), open, color);
                ui.add_space(4.0);
            }
            right(ui);
        }, texts);
    });
    ui.data_mut(|d| d.insert_temp(key, drawn.response.rect.height()));
    pressed
}

/// Flecha de lo que se abre: gira al abrirse.
fn caret(ui: &mut egui::Ui, id: egui::Id, open: bool, color: Color32) {
    let turn = std::f32::consts::PI * ease(ui, id, open, OPENING);
    let galley = ui.painter().layout_no_wrap(egui_phosphor::regular::CARET_DOWN.to_owned(), FontId::proportional(ICON), color);
    let (rect, _) = ui.allocate_exact_size(galley.size(), egui::Sense::hover());
    // Se gira desde su esquina: se coloca para que el centro no se mueva.
    let at = rect.center() - egui::emath::Rot2::from_angle(turn) * (galley.size() / 2.0);
    ui.painter().add(egui::epaint::TextShape::new(at, galley, color).with_angle(turn));
}

/// Fondo de `fold_row`.
fn fold_back(ui: &egui::Ui, area: egui::Rect, resp: &egui::Response, open: bool) {
    const FLASH: f32 = 0.3;
    let c = colors();
    let lit = ease(ui, resp.id.with("lit"), open || resp.has_focus() || (ui.is_enabled() && ui.rect_contains_pointer(area)), 0.12);
    let mut flash = ease(ui, resp.id.with("flash"), false, FLASH);
    if resp.clicked() {
        flash = ui.ctx().animate_bool_with_time(resp.id.with("flash"), true, 0.0);
    }
    if lit > 0.0 || flash > 0.0 {
        ui.painter().rect_filled(area, Rounding::same(RADIUS), mix(c.control_hover, c.accent, 0.55 * flash).gamma_multiply(lit.max(flash)));
    }
    if resp.has_focus() {
        ui.painter().rect_stroke(area.shrink(1.0), Rounding::same(RADIUS), Stroke::new(1.0_f32, c.accent));
    }
}

/// Lo que sale debajo de una fila, abriéndose o cerrándose poco a poco. `None`: cerrada del todo.
pub fn unfold<R>(ui: &mut egui::Ui, id: impl std::hash::Hash, open: bool, add: impl FnOnce(&mut egui::Ui) -> R) -> Option<R> {
    unfold_by(ui, id, open, true, add)
}

/// Como `unfold`, para lo que sale solo (un aviso, un mensaje): la página no se mueve para enseñarlo.
pub fn unfold_still<R>(ui: &mut egui::Ui, id: impl std::hash::Hash, open: bool, add: impl FnOnce(&mut egui::Ui) -> R) -> Option<R> {
    unfold_by(ui, id, open, false, add)
}

fn unfold_by<R>(ui: &mut egui::Ui, id: impl std::hash::Hash, open: bool, follow: bool, add: impl FnOnce(&mut egui::Ui) -> R) -> Option<R> {
    let id = ui.id().with(("unfold", id));
    let part = ease(ui, id, open, OPENING);
    if part <= 0.0 {
        return None;
    }
    let known = ui.data(|d| d.get_temp::<f32>(id)).unwrap_or(0.0);
    let all = ui.available_rect_before_wrap();
    let seen = all.with_max_y(all.top() + known * part);
    let mut inner = ui.new_child(egui::UiBuilder::new().id_salt(id).max_rect(all));
    inner.set_clip_rect(ui.clip_rect().intersect(seen.expand2(Vec2::new(1.0, 0.0))));
    let faint = motion::of(ui.ctx(), Fx::Base).map_or(0.0, |p| (0.6 * p.strength).min(1.0));
    inner.multiply_opacity(egui::lerp(1.0 - faint..=1.0, part));
    let out = add(&mut inner);
    let height = inner.min_rect().height();
    ui.data_mut(|d| d.insert_temp(id, height));
    if part >= 1.0 && (height - known).abs() > 0.5 {
        // Sin animación no habría otro fotograma que lo enseñara entero.
        ui.ctx().request_discard("alto de lo desplegado");
    }
    // El hueco que se deja tras cada cosa también crece poco a poco.
    let gap = ui.spacing().item_spacing.y;
    let taken = height * part - gap * (1.0 - part);
    if taken < 0.0 {
        ui.add_space((height + gap) * part);
    } else {
        ui.allocate_space(Vec2::new(all.width(), taken));
    }
    let moving = id.with("moving");
    if part < 1.0 {
        ui.ctx().request_repaint();
        ui.data_mut(|d| d.insert_temp(moving, true));
    }
    // Un fotograma más al llegar: la página va siempre uno por detrás.
    let moves = part < 1.0 || ui.data_mut(|d| d.remove_temp::<bool>(moving)).is_some();
    let in_page = part < 1.0 && Moves::note(ui, id, open, follow, (all.top(), height, taken));
    if moves && open && follow && !in_page {
        keep_in_view(ui, all.top(), all.top() + height * part, part);
    }
    Some(out)
}

/// Dónde empieza la página centrada, dónde acaba su sitio y hasta qué pasada algo se está abriendo en ella.
#[derive(Clone, Copy, Default)]
struct Opening {
    top: f32,
    bottom: f32,
    pass: u64,
}

/// Lo que se abre o se cierra dentro de `page_scroll`, según se dibuja: con ello `middle` prevé cómo acaba la página.
#[derive(Clone, Copy, Default)]
struct Moves {
    /// En qué pasada, y si se está dibujando lo de dentro.
    pass: u64,
    inside: bool,
    /// Con qué va al paso la página: lo que se abre o, si no hay, lo que se cierra.
    lead: Option<(egui::Id, bool)>,
    /// Lo que se abre: dónde empieza y cuánto medirá.
    opens: Option<(f32, f32)>,
    /// Lo que falta por crecer (o encoger, negativo) encima de ello, y en total.
    above: f32,
    all: f32,
    /// Lo de `page_scroll`: dónde empieza, cuánto se ha desplazado y cuánto mide lo de dentro.
    top: f32,
    offset: f32,
    content: f32,
}

impl Moves {
    fn id() -> egui::Id {
        egui::Id::new("page_moves")
    }

    /// Apunta algo a medio abrir o cerrar. `false`: no está en una página que se desplace.
    fn note(ui: &egui::Ui, id: egui::Id, open: bool, follow: bool, (top, height, taken): (f32, f32, f32)) -> bool {
        let left = if open { height - taken } else { -taken - ui.spacing().item_spacing.y };
        ui.data_mut(|d| {
            let m = d.get_temp_mut_or_default::<Moves>(Self::id());
            if !m.inside {
                return false;
            }
            // Recién salido no llega ni al hueco entre filas: aún no se puede medir bien.
            if taken < 0.0 {
                return true;
            }
            m.all += left;
            if m.opens.is_none() {
                if open && follow {
                    (m.opens, m.lead) = (Some((top, height)), Some((id, open)));
                } else {
                    m.above += left;
                    m.lead = m.lead.or(Some((id, open)));
                }
            }
            true
        })
    }
}

/// El viaje de una página mientras algo se abre o se cierra en ella: se sabe desde el principio dónde acaba, y va
/// hacia allí al mismo paso. Si no, se queda quieta hasta que lo abierto toca el borde y entonces arranca de golpe.
#[derive(Clone, Copy)]
struct Trip {
    lead: (egui::Id, bool),
    /// Por dónde iba lo que se abre cuando se empezó.
    start: f32,
    top: (f32, f32),
    offset: (f32, f32),
    pass: u64,
    /// El usuario se está desplazando: manda él.
    free: bool,
}

impl Trip {
    fn id() -> egui::Id {
        egui::Id::new("page_trip")
    }

    /// Al empezar a dibujar la página, que mide `room` y ahora empieza en `top`; todo lo suyo mide `total`.
    fn plan(ui: &egui::Ui, top: f32, total: f32, room: egui::Rect) {
        let ctx = ui.ctx();
        let pass = ctx.cumulative_pass_nr();
        let Some(m) = ui.data(|d| d.get_temp::<Moves>(Moves::id())).filter(|m| m.pass + 1 == pass) else { return };
        let known = Self::now(ui);
        let Some(lead) = m.lead.filter(|l| known.is_none_or(|k| k.lead != *l)) else { return };
        let start = ease_in(ctx, lead.0, lead.1, OPENING);
        let end_top = top.min((room.height() - total - m.all).max(0.0));
        let rise = top - end_top;
        let most = (m.content + m.all - (room.bottom() - m.top + rise)).max(0.0);
        let need = m.opens.map_or(0.0, |(at, height)| {
            let at = at + m.above - rise;
            // Lo de arriba (con su cabecera) no se esconde por enseñar lo de abajo.
            (at + height + GAP - room.bottom()).max(0.0).min(at - CONTROL_H - GAP - (m.top - rise))
        });
        let trip = Self { lead, start, top: (top, end_top), offset: (m.offset, (m.offset + need).clamp(0.0, most)), pass, free: false };
        ui.data_mut(|d| d.insert_temp(Self::id(), trip));
    }

    /// El viaje en marcha.
    fn now(ui: &egui::Ui) -> Option<Self> {
        ui.data(|d| d.get_temp::<Self>(Self::id())).filter(|t| t.pass + 1 >= ui.ctx().cumulative_pass_nr())
    }

    /// Dónde empieza ahora la página y cuánto se ha desplazado.
    fn step(ui: &egui::Ui) -> Option<(f32, Option<f32>)> {
        let mut t = Self::now(ui)?;
        let (id, open) = t.lead;
        let end = if open { 1.0 } else { 0.0 };
        let part = ease_in(ui.ctx(), id, open, OPENING);
        let done = if part == end { 1.0 } else { ((part - t.start) / (end - t.start)).clamp(0.0, 1.0) };
        t.free |= ui.input(|i| i.smooth_scroll_delta.y != 0.0 || i.pointer.is_decidedly_dragging());
        // Al llegar ya no se renueva: caduca solo.
        if done < 1.0 {
            t.pass = ui.ctx().cumulative_pass_nr();
        }
        ui.data_mut(|d| d.insert_temp(Self::id(), t));
        Some((egui::lerp(t.top.0..=t.top.1, done), (!t.free).then(|| egui::lerp(t.offset.0..=t.offset.1, done))))
    }
}

fn opening_id() -> egui::Id {
    egui::Id::new("page_opening")
}

/// Que lo que se abre no se quede por debajo de lo que se ve. La página lo sigue paso a paso, sin animación propia:
/// si no, primero se abría a escondidas y después la página pegaba un tirón para alcanzarlo.
fn keep_in_view(ui: &egui::Ui, top: f32, bottom: f32, part: f32) {
    let (view, pass) = (ui.clip_rect(), ui.ctx().cumulative_pass_nr());
    let page = ui.data_mut(|d| {
        let page = d.get_temp_mut_or_default::<Opening>(opening_id());
        page.pass = pass;
        *page
    });
    // Una página centrada sube antes de desplazarse.
    let rises = if (page.bottom - view.bottom()).abs() < 8.0 { page.top } else { 0.0 };
    let under = bottom + GAP * part - view.bottom() - rises;
    // Lo de arriba (con su cabecera) no se esconde por enseñar lo de abajo.
    let by = under.min(top - CONTROL_H - GAP - view.top() - rises);
    // Lo pedido en el fotograma anterior aún no se ve en este: no se pide dos veces.
    let asked = ui.id().with("asked");
    let before = ui.data(|d| d.get_temp::<(u64, f32)>(asked)).filter(|a| a.0 + 1 == pass).map_or(0.0, |a| a.1);
    let by = (by - before).max(0.0);
    ui.data_mut(|d| d.insert_temp(asked, (pass, by)));
    if by > 0.0 {
        ui.scroll_with_delta_animation(Vec2::new(0.0, -by), egui::style::ScrollAnimation::none());
    }
}

/// Una cabecera con lo que se abre debajo. Al bajar, la cabecera se queda arriba del todo mientras
/// se vea algo de lo suyo, para poder cerrarlo sin volver a subir. `pad`: aire sobre ella cuando
/// está fija. `head` devuelve si se pulsó.
pub fn pinned(ui: &mut egui::Ui, id: impl std::hash::Hash, open: bool, pad: f32, head: impl FnOnce(&mut egui::Ui) -> bool, body: impl FnOnce(&mut egui::Ui)) -> bool {
    let id = ui.id().with(("pinned", id));
    let height = ui.data(|d| d.get_temp::<f32>(id)).unwrap_or(CONTROL_H);
    let (_, home) = ui.allocate_space(Vec2::new(ui.available_width(), height));
    unfold(ui, id, open, body);
    let (view, pass) = (ui.clip_rect(), ui.ctx().cumulative_pass_nr());
    let top = (view.top() + pad).min(ui.min_rect().bottom() - height).max(home.top());
    let at = egui::Rect::from_min_size(egui::pos2(home.left(), top), home.size());
    if top > home.top() {
        // Tapa lo que pasa por detrás.
        ui.data_mut(|d| d.insert_temp(egui::Id::new("pinned_top"), (pass, view.top())));
        ui.painter().rect_filled(egui::Rect::from_x_y_ranges(at.x_range().expand(1.0), view.top()..=at.bottom() + pad), 0.0, colors().surface);
    }
    // Se dibuja lo último: queda encima, también para el ratón.
    let mut child = ui.new_child(egui::UiBuilder::new().id_salt(id).max_rect(at).layout(egui::Layout::top_down(egui::Align::Min)));
    let pressed = head(&mut child);
    let now = child.min_rect().height();
    if (now - height).abs() > 0.5 {
        ui.data_mut(|d| d.insert_temp(id, now));
        ui.ctx().request_discard("alto de la cabecera");
    }
    pressed
}

/// Donde puede salir lo que flota: debajo de la barra de la ventana y sin tocar los bordes.
pub fn room(ctx: &egui::Context) -> egui::Rect {
    ctx.available_rect().shrink(8.0)
}

/// Como `row`, con cualquier cosa a la izquierda. `right` se dibuja de derecha a
/// izquierda. Todo centrado en alto aunque los textos ocupen varias líneas.
pub fn row_with(
    ui: &mut egui::Ui,
    id: impl std::hash::Hash,
    left: impl FnOnce(&mut egui::Ui),
    right: impl FnOnce(&mut egui::Ui),
    texts: impl FnOnce(&mut egui::Ui),
) {
    // El alto de los textos no se sabe hasta dibujarlos: se guarda y, si cambia,
    // se repite el fotograma antes de enseñarlo.
    let id = ui.id().with(id);
    let known = ui.data(|d| d.get_temp::<f32>(id)).unwrap_or(CONTROL_H);
    let height = known.max(CONTROL_H);
    let size = Vec2::new(ui.available_width(), height);
    let measured = ui
        .allocate_ui_with_layout(size, egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.set_min_height(height);
            right(ui);
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                left(ui);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    ui.add_space((height - known) / 2.0);
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.scope(texts).response.rect.height()
                })
                .inner
            })
            .inner
        })
        .inner;
    if (measured - known).abs() > 0.5 {
        ui.data_mut(|d| d.insert_temp(id, measured));
        ui.ctx().request_discard("alto de la fila");
    }
}

/// Una línea que, si no cabe, se corta con «…», se desliza al pasar el ratón y, si se
/// deja quieto, enseña el texto completo en un recuadro.
pub fn slide(ui: &mut egui::Ui, text: impl Into<RichText>) -> egui::Response {
    slide_with(ui, text, egui::Sense::hover())
}

/// Como `slide`, para textos que además se pulsan.
pub fn slide_with(ui: &mut egui::Ui, text: impl Into<RichText>, sense: egui::Sense) -> egui::Response {
    let text = text.into();
    let whole = text.text().to_owned();
    let (resp, cut) = slide_line(ui, text, sense);
    if cut { full_text(resp, &whole) } else { resp }
}

/// Como `slide`, para lo que ya tiene su propio recuadro de ayuda.
pub fn slide_quiet(ui: &mut egui::Ui, text: impl Into<RichText>) {
    slide_line(ui, text.into(), egui::Sense::hover());
}

/// El recuadro con el texto completo.
fn full_text(resp: egui::Response, text: &str) -> egui::Response {
    resp.on_hover_ui(|ui| {
        ui.set_max_width(520.0);
        ui.add(egui::Label::new(text).selectable(false).wrap());
    })
}

/// La línea, y si no cabía entera.
fn slide_line(ui: &mut egui::Ui, text: RichText, sense: egui::Sense) -> (egui::Response, bool) {
    let text = egui::WidgetText::from(text);
    let layout = |ui: &egui::Ui, wrap, width| text.clone().into_galley(ui, Some(wrap), width, TextStyle::Body);
    let whole = layout(ui, egui::TextWrapMode::Extend, f32::INFINITY);
    let width = whole.size().x.min(ui.available_width());
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, whole.size().y), sense);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, text.text()));
    let over = whole.size().x - width;
    if over < 0.5 {
        ui.painter().galley(rect.min, whole, colors().text);
    } else if let Some(dx) = slide_by(ui, resp.id, resp.hovered() || resp.is_tooltip_open(), over) {
        ui.painter().with_clip_rect(rect.intersect(ui.clip_rect())).galley(rect.min - Vec2::new(dx, 0.0), whole, colors().text);
    } else {
        let cut = layout(ui, egui::TextWrapMode::Truncate, width);
        ui.painter().galley(rect.min, cut, colors().text);
    }
    (resp, over >= 0.5)
}

/// Cuánto va recorrido un texto que sobresale `over`; `None` si el ratón no está encima.
fn slide_by(ui: &egui::Ui, id: egui::Id, hovered: bool, over: f32) -> Option<f32> {
    let id = id.with("slide");
    if !hovered {
        ui.data_mut(|d| d.remove::<f64>(id));
        return None;
    }
    let now = ui.input(|i| i.time);
    let start = ui.data_mut(|d| *d.get_temp_mut_or(id, now));
    let dx = slide_offset((now - start) as f32, over);
    if dx < over {
        ui.ctx().request_repaint();
    }
    Some(dx)
}

/// Espera un momento, avanza a paso de lectura y se queda en el final.
fn slide_offset(seconds: f32, over: f32) -> f32 {
    ((seconds - 0.35) * 90.0).clamp(0.0, over)
}

/// Un campo de texto, con su borde. Todos salen de aquí.
pub fn field(ui: &mut egui::Ui, size: Vec2, edit: egui::TextEdit) -> egui::Response {
    let usual = std::mem::replace(&mut ui.visuals_mut().widgets.inactive.bg_stroke.color, colors().field_edge);
    let resp = ui.add_sized(size, edit);
    ui.visuals_mut().widgets.inactive.bg_stroke.color = usual;
    resp
}

/// Campo para una ruta. Si no cabe, se desliza y se enseña entera al pasar el ratón
/// (salvo al escribir).
pub fn path_field(ui: &mut egui::Ui, value: &mut String, hint: &str, width: f32) {
    const SIDE: f32 = 12.0;
    let edit = egui::TextEdit::singleline(value)
        .hint_text(hint)
        .vertical_align(egui::Align::Center)
        .margin(Vec2::new(SIDE, 4.0));
    let resp = field(ui, Vec2::new(width, CONTROL_H), edit);
    let font = FontId::new(SIZE_BODY, egui::FontFamily::Proportional);
    let inside = resp.rect.shrink2(Vec2::new(SIDE, 2.0));
    let hovered = (resp.hovered() || resp.is_tooltip_open()) && !resp.has_focus();
    let text = ui.painter().layout_no_wrap(if hovered { value.clone() } else { String::new() }, font, colors().text);
    let over = text.size().x - inside.width();
    if let Some(dx) = slide_by(ui, resp.id, hovered && over > 0.0, over) {
        let painter = ui.painter().with_clip_rect(inside.intersect(ui.clip_rect()));
        painter.rect_filled(inside, 0.0, colors().field);
        painter.galley(egui::pos2(inside.left() - dx, inside.center().y - text.size().y / 2.0), text, colors().text);
        full_text(resp, value);
    }
}

/// Opción de `choices`: valor, icono, nombre y explicación.
pub type Choice<'a, T> = (T, &'a str, &'a str, &'a str);

/// Tarjetas para elegir una opción, con su explicación. Si no caben en fila, en columna.
pub fn choices<T: PartialEq + Copy>(
    ui: &mut egui::Ui,
    value: &mut T,
    options: &[Choice<T>],
    enabled: impl Fn(T) -> bool,
) -> Vec<egui::Response> {
    const GAP_X: f32 = 8.0;
    const TEXT_X: f32 = 44.0;
    let n = options.len().max(1) as f32;
    let row_w = (ui.available_width() - GAP_X * (n - 1.0)) / n;
    let in_row = row_w >= 150.0;
    let width = if in_row { row_w } else { ui.available_width() };
    let body = |size| FontId::new(size, egui::FontFamily::Proportional);
    // Todas del mismo alto: el de la explicación más larga.
    let details: Vec<_> = options
        .iter()
        .map(|o| ui.painter().layout(o.3.to_owned(), body(SIZE_SMALL), Color32::PLACEHOLDER, width - TEXT_X - 10.0))
        .collect();
    let height = details.iter().map(|g| g.size().y).fold(0.0, f32::max) + 45.0;
    let mut out = Vec::new();
    let draw = |ui: &mut egui::Ui| {
        ui.spacing_mut().item_spacing = Vec2::splat(GAP_X);
        let group = ui.id().with(("choices", options.first().map(|o| o.2)));
        let fade = |c: Color32, usable: bool| if usable { c } else { c.gamma_multiply(0.5) };
        let mut chosen = None;
        for (n, (v, _, name, _)) in options.iter().enumerate() {
            let (on, usable) = (*value == *v, enabled(*v));
            let sense = if usable { egui::Sense::click() } else { egui::Sense::hover() };
            let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, height), sense);
            resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::RadioButton, usable, on, *name));
            let lit = motion::lit(ui.ctx(), resp.id, usable && !on && resp.hovered());
            let edge = mix(colors().border, colors().text_weak, lit);
            let edge = if resp.has_focus() { colors().teal } else { edge };
            let from = motion::mark(ui);
            ui.painter().rect(rect, Rounding::same(RADIUS), fade(mix(colors().control, colors().control_hover, lit), usable), Stroke::new(1.0_f32, fade(edge, usable)));
            motion::sink(ui, &resp, from, rect);
            if on {
                chosen = Some((n, rect, usable, if resp.has_focus() { colors().teal } else { colors().accent }));
            }
            out.push(resp);
        }
        // La marca de la elegida se desliza de una a otra, por detrás de los textos.
        if let Some((n, rect, usable, edge)) = chosen {
            let mark = motion::glide(ui.ctx(), group, n, rect);
            ui.painter().rect(mark, Rounding::same(RADIUS), fade(colors().selected, usable), Stroke::new(1.0_f32, fade(edge, usable)));
        }
        for (((v, icon, name, _), detail), resp) in options.iter().zip(details).zip(&out) {
            let (on, usable, rect) = (*value == *v, enabled(*v), resp.rect);
            let fade = |c: Color32| fade(c, usable);
            let from = motion::mark(ui);
            let p = ui.painter();
            let at = rect.min + Vec2::new(TEXT_X, 11.0);
            p.text(rect.min + Vec2::new(12.0, 10.0), egui::Align2::LEFT_TOP, icon, body(ICON_BIG), fade(colors().teal));
            p.text(at, egui::Align2::LEFT_TOP, name, body(SIZE_BODY), fade(colors().text));
            let weak = if on { colors().text } else { colors().text_weak };
            p.galley(at + Vec2::new(0.0, 23.0), detail, fade(weak));
            motion::touch(ui, resp, from, rect, RADIUS);
        }
        if let Some((o, _)) = options.iter().zip(&out).find(|(_, r)| r.clicked()) {
            *value = o.0;
        }
    };
    if in_row {
        ui.horizontal(draw);
    } else {
        ui.vertical(draw);
    }
    out
}

/// Tarjeta centrada para elegir entre dos cosas: icono, nombre y explicación.
/// `color`: el de la elegida (borde e icono).
pub fn big_choice(ui: &mut egui::Ui, on: bool, color: Color32, texts: (&str, &str, &str), width: f32) -> egui::Response {
    let (icon, name, detail) = texts;
    let c = colors();
    let font = |size| FontId::new(size, egui::FontFamily::Proportional);
    let weak = if on { c.text } else { c.text_weak };
    let detail = ui.painter().layout(detail.to_owned(), font(SIZE_SMALL), weak, width - 2.0 * PAD);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 84.0 + detail.size().y), egui::Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::RadioButton, true, on, name));
    let lit = motion::lit(ui.ctx(), resp.id, resp.hovered());
    let picked = ease(ui, resp.id.with("on"), on, OPENING);
    let fill = mix(mix(c.control, c.control_hover, lit), mix(c.surface, color, 0.2), picked);
    let edge = mix(mix(c.border, c.text_weak, lit), color, picked);
    let edge = if resp.has_focus() { c.teal } else { edge };
    let from = motion::mark(ui);
    let p = ui.painter();
    p.rect(rect, Rounding::same(RADIUS), fill, Stroke::new(1.0_f32, edge));
    let at = |dy: f32| rect.center_top() + Vec2::new(0.0, dy);
    p.text(at(27.0), egui::Align2::CENTER_CENTER, icon, font(ICON_BIG), if on { c.text } else { c.text_weak });
    p.text(at(56.0), egui::Align2::CENTER_CENTER, name, strong_font(SIZE_BODY), c.text);
    p.galley(at(70.0) - Vec2::new(detail.size().x / 2.0, 0.0), detail, weak);
    motion::touch(ui, &resp, from, rect, RADIUS);
    resp
}

/// `a` con una parte (0.0 a 1.0) de `b`.
pub fn mix(a: Color32, b: Color32, part: f32) -> Color32 {
    let f = |a: u8, b: u8| (f32::from(a) + (f32::from(b) - f32::from(a)) * part).round() as u8;
    Color32::from_rgb(f(a.r(), b.r()), f(a.g(), b.g()), f(a.b(), b.b()))
}

/// Interruptor. Solo dibuja `on`: quien lo usa decide qué pasa al pulsarlo. `color`: encendido (ámbar,
/// solo para lo peligroso).
pub fn switch(ui: &mut egui::Ui, on: bool, color: Color32, name: &str) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(42.0, 24.0), egui::Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Checkbox, true, on, name));
    let c = colors();
    let t = ease(ui, resp.id, on, 0.1);
    let slid = motion::spring(ui.ctx(), resp.id.with("knob"), f32::from(u8::from(on)), 0.2);
    let edge = if resp.has_focus() { c.teal } else if resp.hovered() { c.text_weak } else { c.border };
    let p = ui.painter();
    p.rect(rect, Rounding::same(12.0), mix(c.field, color, t), Stroke::new(1.0_f32, edge));
    let x = rect.left() + 12.0 + (rect.width() - 24.0) * slid;
    p.circle_filled(egui::pos2(x, rect.center().y), 7.5, mix(c.text_weak, c.surface, t));
    resp
}

/// Dibuja dentro de un hueco ya reservado, sin mover lo que viene después.
pub fn inside<R>(ui: &mut egui::Ui, rect: egui::Rect, layout: egui::Layout, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    add(&mut ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(layout)))
}

/// Una fila centrada a lo ancho (p. ej. dos botones).
pub fn centered_row(ui: &mut egui::Ui, id: impl std::hash::Hash, add: impl FnOnce(&mut egui::Ui)) {
    // El ancho no se sabe hasta dibujarla: se guarda y se repite el fotograma.
    let id = ui.id().with(id);
    let known = ui.data(|d| d.get_temp::<f32>(id)).unwrap_or(0.0);
    let space = ((ui.available_width() - known) / 2.0).max(0.0);
    let measured = ui
        .horizontal(|ui| {
            ui.add_space(space);
            ui.scope(|ui| ui.horizontal(add).response.rect.width()).inner
        })
        .inner;
    if (measured - known).abs() > 0.5 {
        ui.data_mut(|d| d.insert_temp(id, measured));
        ui.ctx().request_discard("ancho de la fila");
    }
}

/// Un botón que borra algo o es peligroso.
pub fn danger(text: impl Into<String>) -> motion::Button {
    button(RichText::new(text.into()).color(colors().error))
}


/// Color según lo lleno que esté un disco: bien, a partir del 70 % cuidado y del 90 % lleno.
pub fn level(used: f32) -> Color32 {
    if used >= 0.9 {
        colors().error
    } else if used >= 0.7 {
        colors().warn
    } else {
        colors().teal
    }
}

/// Barrita de espacio de un disco: tramos seguidos (parte de 0.0 a 1.0 y color).
pub fn meter(ui: &mut egui::Ui, parts: &[(f32, Color32)]) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 6.0), egui::Sense::hover());
    meter_in(ui, rect, parts);
}

/// `meter` en un hueco ya reservado.
pub fn meter_in(ui: &egui::Ui, rect: egui::Rect, parts: &[(f32, Color32)]) {
    let r = Rounding::same(rect.height() / 2.0);
    ui.painter().rect_filled(rect, r, colors().border);
    let mut x = rect.left();
    for (part, color) in parts {
        let end = (x + rect.width() * part.max(0.0)).min(rect.right());
        let piece = egui::Rect::from_x_y_ranges(x..=end, rect.y_range());
        ui.painter().rect_filled(piece, r, *color);
        x = end;
    }
}

/// Tarjeta: recuadro con título opcional para agrupar.
pub fn card<R>(ui: &mut egui::Ui, title: Option<&str>, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    lit_frame(ui, card_frame(colors().border), |ui| {
        ui.set_width(ui.available_width());
        if let Some(title) = title {
            ui.label(RichText::new(title).font(strong_font(SIZE_BODY)).color(colors().text));
            ui.add_space(4.0);
        }
        add(ui)
    })
    .inner
}

/// Un recuadro grande con la luz que sigue al ratón, por detrás de lo que lleva dentro.
pub fn lit_frame<R>(ui: &mut egui::Ui, frame: egui::Frame, add: impl FnOnce(&mut egui::Ui) -> R) -> egui::InnerResponse<R> {
    let id = ui.next_auto_id();
    let round = frame.rounding.nw;
    let mut open = frame.begin(ui);
    let behind = open.content_ui.painter().add(egui::Shape::Noop);
    let inner = add(&mut open.content_ui);
    let painter = open.content_ui.painter().clone();
    let response = open.end(ui);
    painter.set(behind, motion::light(ui, id, response.rect, round));
    egui::InnerResponse::new(inner, response)
}

/// Marco de tarjeta con un borde de color (p. ej. rojo para lo peligroso).
pub fn card_frame(border: Color32) -> egui::Frame {
    egui::Frame::none()
        .fill(colors().surface)
        .stroke(Stroke::new(1.0_f32, border))
        .rounding(Rounding::same(CARD_RADIUS))
        .inner_margin(Margin::same(PAD))
}

/// Encabezado de página: título, lo que vaya a su derecha y una línea de ayuda (o "").
/// Todas las páginas lo usan, para que el contenido empiece con el mismo aire.
pub fn header(ui: &mut egui::Ui, title: &str, help_text: &str, right: impl FnOnce(&mut egui::Ui)) {
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        ui.horizontal(|ui| {
            ui.label(self::title(title));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), right);
        });
        if !help_text.is_empty() {
            help(ui, help_text);
        }
    });
    // Sin ayuda, la fila del título ya trae aire por debajo.
    ui.add_space(if help_text.is_empty() { GAP - 8.0 } else { GAP - 4.0 });
}

/// Filas de un formulario, con aire entre ellas.
pub fn form(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = FORM_GAP;
        add(ui);
    });
}

/// Barrita de desplazamiento delgada, que no ocupa sitio.
pub fn thin_bar() -> egui::style::ScrollStyle {
    egui::style::ScrollStyle {
        bar_width: 5.0,
        floating_width: 4.0,
        floating_allocated_width: 0.0,
        bar_inner_margin: 0.0,
        bar_outer_margin: 1.0,
        dormant_handle_opacity: 0.6,
        ..egui::style::ScrollStyle::floating()
    }
}

/// Contenido con desplazamiento dentro de `rect`, sin aire entre filas. La barrita sale en
/// el margen, a la derecha, solo si no cabe todo. Devuelve el alto de todo el contenido.
pub fn scroll_in(ui: &mut egui::Ui, rect: egui::Rect, id: impl std::hash::Hash, bar: bool, add: impl FnOnce(&mut egui::Ui)) -> f32 {
    inside(ui, rect.with_max_x(rect.right() + 7.0), egui::Layout::top_down(egui::Align::Min), |ui| {
        let sp = ui.spacing_mut();
        sp.item_spacing.y = 0.0;
        sp.scroll = thin_bar();
        let shown = if bar { egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded } else { egui::scroll_area::ScrollBarVisibility::AlwaysHidden };
        let out = egui::ScrollArea::vertical().id_salt(id).scroll_bar_visibility(shown).auto_shrink(false).max_height(rect.height()).show(ui, |ui| {
            ui.set_max_width(rect.width());
            add(ui);
        });
        fade_edges(ui, &out, rect.width(), colors().surface);
        out.content_size.y
    })
}

/// Alto de lo que se desvanece en el borde donde hay más por ver.
const FADE: f32 = 28.0;

/// Desvanece los bordes de lo que se desplaza hacia donde hay más: `back` es el color de detrás.
pub fn fade_edges<R>(ui: &egui::Ui, out: &egui::scroll_area::ScrollAreaOutput<R>, width: f32, back: Color32) {
    let view = out.inner_rect;
    let above = out.state.offset.y;
    let below = out.content_size.y - view.height() - above;
    let covered = ui.data(|d| d.get_temp::<(u64, f32)>(egui::Id::new("pinned_top")));
    // Una cabecera fija ya tapa lo de arriba: no se desvanece ella.
    let covered = covered.is_some_and(|(pass, top)| pass == ui.ctx().cumulative_pass_nr() && (top - view.top()).abs() < 8.0);
    let x = (view.left() - 1.0)..=(view.left() + width + 1.0);
    let clear = Color32::TRANSPARENT;
    let mut mesh = egui::Mesh::default();
    let mut band = |outer: f32, inner: f32, hidden: f32| {
        // Sale poco a poco: a un paso del final ya casi no está.
        let color = back.gamma_multiply((hidden / FADE).clamp(0.0, 1.0));
        // egui deja asomar lo de dentro unos puntos por fuera del borde: ahí, liso.
        let past = outer + ui.visuals().clip_rect_margin * (outer - inner).signum();
        for (from, to, end) in [(past, outer, color), (outer, inner, clear)] {
            let n = mesh.vertices.len() as u32;
            for (x, y, c) in [(x.start(), from, color), (x.end(), from, color), (x.end(), to, end), (x.start(), to, end)] {
                mesh.colored_vertex(egui::pos2(*x, y), c);
            }
            mesh.add_triangle(n, n + 1, n + 2);
            mesh.add_triangle(n, n + 2, n + 3);
        }
    };
    let depth = FADE.min(view.height() / 4.0);
    if above > 0.5 && !covered {
        band(view.top(), view.top() + depth, above);
    }
    if below > 0.5 {
        band(view.bottom(), view.bottom() - depth, below);
    }
    if !mesh.is_empty() {
        ui.painter().add(mesh);
    }
}

/// Línea fina entre filas, con el mismo aire arriba y abajo.
pub fn divider(ui: &mut egui::Ui) {
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        ui.add(egui::Separator::default().spacing(16.0));
    });
}

/// Texto de ayuda (pequeño y gris).
pub fn help(ui: &mut egui::Ui, text: &str) {
    ui.add(egui::Label::new(RichText::new(text).size(SIZE_SMALL).color(colors().text_weak)).wrap());
}

/// Mensaje de estado (verde, ámbar o rojo) que se parte en varias líneas.
pub fn status(ui: &mut egui::Ui, color: Color32, text: &str) {
    ui.add(egui::Label::new(RichText::new(text).color(color)).wrap());
}


/// Una franja de aviso que sale de su borde de la ventana y se va por ahí. `add` se sigue llamando
/// mientras se cierra: tiene que saber dibujar lo último que dijo.
pub fn strip(ctx: &egui::Context, id: &'static str, top: bool, open: bool, add: impl FnOnce(&mut egui::Ui)) {
    let id = egui::Id::new(id);
    let known = ctx.data(|d| d.get_temp::<f32>(id));
    if known.is_none() {
        // Aunque ya haga falta al abrir PathShift, también sale de su borde.
        ctx.data_mut(|d| d.insert_temp(id, 0.0_f32));
        ctx.request_repaint();
    }
    let part = ease_in(ctx, id, open && known.is_some(), OPENING);
    if part <= 0.0 {
        return;
    }
    let tall = known.unwrap_or(0.0);
    let panel = if top { egui::TopBottomPanel::top(id) } else { egui::TopBottomPanel::bottom(id) };
    panel.frame(egui::Frame::none()).show_separator_line(false).exact_height(tall * part).show(ctx, |ui| {
        // Aparte: lo que aún no cabe no agranda la franja. La de arriba baja con su borde de abajo.
        let room = ui.max_rect();
        let from = if top { room.bottom() - tall } else { room.top() };
        let all = egui::Rect::from_x_y_ranges(room.x_range(), from..=from + tall.max(200.0));
        let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(all));
        let now = bar_frame().show(&mut inner, |ui| {
            ui.set_width(ui.available_width());
            ui.add_space(4.0);
            add(ui);
            ui.add_space(4.0);
        }).response.rect.height();
        if (now - tall).abs() > 0.5 {
            ctx.data_mut(|d| d.insert_temp(id, now));
            ctx.request_repaint();
        }
    });
}

/// Marco de los avisos de arriba.
pub fn bar_frame() -> egui::Frame {
    egui::Frame::none()
        .fill(colors().surface)
        .stroke(Stroke::new(1.0_f32, colors().border))
        .inner_margin(Margin::symmetric(16.0, 8.0))
}

/// Marco del contenido de cada pestaña.
pub fn page_frame() -> egui::Frame {
    egui::Frame::none().fill(colors().bg).inner_margin(Margin { top: 16.0, ..Margin::same(24.0) })
}

/// Ancho máximo de las páginas: más anchas cuesta seguirlos con la vista.
const PAGE_MAX: f32 = 1100.0;

/// Contenido centrado y sin pasar de `PAGE_MAX`.
pub fn centered<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let all = ui.available_rect_before_wrap();
    let rect = egui::Rect::from_center_size(all.center(), Vec2::new(all.width().min(PAGE_MAX), all.height()));
    ui.allocate_new_ui(egui::UiBuilder::new().max_rect(rect), add).inner
}

/// Lo que `middle` recuerda entre fotogramas.
#[derive(Clone, Copy)]
struct Middle {
    key: egui::Id,
    top: f32,
    /// Lo que mide todo, también lo que no se ve.
    total: f32,
    /// Cuándo se centró: cada vez empieza quieta.
    since: u64,
    /// Fotogramas que faltan para dar por buena la medida.
    settle: u8,
}

/// Adónde tiene que ir el desplazamiento de la página en este fotograma, si va de viaje.
fn scroll_to_id() -> egui::Id {
    egui::Id::new("page_scroll_to")
}

/// Alto que quedó escondido en la página (hay que desplazarse para verlo).
fn hidden_id() -> egui::Id {
    egui::Id::new("page_hidden")
}
pub fn set_hidden(ui: &egui::Ui, height: f32) {
    ui.data_mut(|d| d.insert_temp(hidden_id(), height));
}

/// Página corta: su contenido va algo por encima del centro. Solo se recoloca al
/// cambiar `key` o el tamaño de la ventana; si el contenido crece, crece hacia abajo.
pub fn middle<R>(ui: &mut egui::Ui, key: impl std::hash::Hash, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let id = egui::Id::new("page_middle");
    let all = ui.available_size();
    let key = egui::Id::new((key, all.x.round() as i32, all.y.round() as i32));
    let known = ui.data(|d| d.get_temp::<Middle>(id)).filter(|m| m.key == key);
    let mut m = known.unwrap_or(Middle { key, top: 0.0, total: 0.0, since: ui.ctx().cumulative_pass_nr(), settle: 4 });
    set_hidden(ui, 0.0);
    let room = ui.available_rect_before_wrap();
    if m.settle == 0 {
        Trip::plan(ui, m.top, m.total, room);
    }
    let trip = Trip::step(ui).filter(|_| m.settle == 0);
    // Ya centrada, si crece sube poco a poco; si es que algo se abre, a su paso.
    let opens = ui.data(|d| d.get_temp::<Opening>(opening_id())).is_some_and(|o| o.pass + 2 >= ui.ctx().cumulative_pass_nr());
    let seconds = if opens || trip.is_some() { 0.0 } else { motion::time(ui.ctx(), Fx::Base, 0.24) };
    m.top = trip.map_or(m.top, |t| t.0);
    let shown = if m.settle > 0 { m.top } else { motion::follow(ui.ctx(), id.with(m.since), m.top, seconds, 0.0) };
    ui.data_mut(|d| {
        let page = d.get_temp_mut_or_default::<Opening>(opening_id());
        (page.top, page.bottom) = (shown, room.bottom());
        d.insert_temp(scroll_to_id(), trip.and_then(|t| t.1));
    });
    ui.add_space(shown);
    let out = ui.scope(add);
    let hidden = ui.data(|d| d.get_temp::<f32>(hidden_id())).unwrap_or(0.0);
    m.total = out.response.rect.height() + hidden;
    let room = (all.y - m.total).max(0.0);
    let top = match m.settle {
        0 if trip.is_some() => m.top,
        0 => m.top.min(room),
        _ => room * 0.4,
    };
    if (top - m.top).abs() > 0.5 {
        if m.settle > 0 {
            ui.ctx().request_discard("sitio de la página");
        }
        ui.ctx().request_repaint();
    }
    if m.settle > 0 {
        m.settle -= 1;
        ui.ctx().request_repaint();
    }
    m.top = top;
    ui.data_mut(|d| d.insert_temp(id, m));
    out.inner
}

/// Lo que se desplaza en una página centrada con `middle`: solo tan alto como su contenido.
/// La barrita va en el margen de la página, para no tapar lo que hay al final de cada fila.
pub fn page_scroll(ui: &mut egui::Ui, id: impl std::hash::Hash, add: impl FnOnce(&mut egui::Ui)) {
    let all = ui.available_rect_before_wrap();
    let mut wide = ui.new_child(egui::UiBuilder::new().max_rect(all.with_max_x(all.right() + 15.0)));
    let normal = wide.spacing().scroll;
    let beside = egui::style::ScrollStyle { floating_allocated_width: 0.0, bar_inner_margin: 0.0, bar_outer_margin: 0.0, ..normal };
    wide.spacing_mut().scroll = beside;
    let to = ui.data_mut(|d| d.remove_temp::<Option<f32>>(scroll_to_id())).flatten();
    let mut area = egui::ScrollArea::vertical().id_salt(id).auto_shrink([false, true]);
    if let Some(to) = to {
        area = area.vertical_scroll_offset(to);
    }
    let pass = ui.ctx().cumulative_pass_nr();
    ui.data_mut(|d| d.insert_temp(Moves::id(), Moves { pass, inside: true, top: all.top(), ..Default::default() }));
    let mut content = 0.0;
    let out = egui::ScrollArea::show(area, &mut wide, |ui| {
        ui.spacing_mut().scroll = normal;
        ui.set_max_width(all.width());
        add(ui);
        content = ui.min_rect().height();
        // A medio abrir puede faltar aún contenido para llegar tan abajo: se completa con aire.
        if let Some(to) = to.filter(|to| *to > 0.0) {
            ui.allocate_space(Vec2::new(0.0, (to + all.height() - content - ui.spacing().item_spacing.y).max(0.0)));
        }
    });
    ui.data_mut(|d| {
        let m = d.get_temp_mut_or_default::<Moves>(Moves::id());
        (m.inside, m.offset, m.content) = (false, out.state.offset.y, content);
    });
    fade_edges(ui, &out, all.width(), colors().bg);
    ui.allocate_space(Vec2::new(all.width(), wide.min_rect().height()));
    // Con el aire de más, lo que se ve puede medir más que lo que hay.
    set_hidden(ui, content - out.content_size.y.min(out.inner_rect.height()));
}

/// `page_scroll` (`id`) que cambia entera al elegir otra cosa arriba (`index`): se va por un lado y llega por el otro.
pub fn page_turn(ui: &mut egui::Ui, name: &str, index: usize, id: impl std::hash::Hash, add: impl FnOnce(&mut egui::Ui)) {
    ui.scope(|ui| {
        // Lo que se desliza no pasa por encima de lo de arriba.
        let top = ui.available_rect_before_wrap().top() - ui.visuals().clip_rect_margin;
        let clip = ui.clip_rect();
        ui.set_clip_rect(clip.with_min_y(top.max(clip.top())));
        // Por fuera del desplazamiento: así su barrita y sus bordes desvanecidos llegan con lo demás.
        motion::turn(ui, name, index, Vec2::RIGHT, |ui| page_scroll(ui, id, add));
    });
}

/// La página que viene se enseña desde arriba.
pub fn page_to_top(ui: &egui::Ui) {
    ui.data_mut(|d| {
        d.remove::<Trip>(Trip::id());
        d.insert_temp(scroll_to_id(), Some(0.0_f32));
    });
}

/// Barra de progreso con los colores de la app.
pub fn progress(fraction: f32, text: String) -> egui::ProgressBar {
    egui::ProgressBar::new(fraction)
        .fill(colors().teal.gamma_multiply(0.75))
        .rounding(Rounding::same(RADIUS))
        .text(RichText::new(text).color(colors().text))
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
