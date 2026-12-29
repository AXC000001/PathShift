//! Los colores: las paletas que se pueden elegir y la que está puesta.

use std::sync::atomic::{AtomicUsize, Ordering};

use eframe::egui::{self, Color32};

use crate::core::detector;
use crate::core::settings::ColorMode;
use super::style;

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

pub(super) const PALETTES: [&Palette; 5] = [&ABYSS, &DEEP, &RETRO, &DARK, &LIGHT];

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
pub(super) fn paint(ctx: &egui::Context) {
    let (theme, title_bar) = if colors().dark {
        (egui::Theme::Dark, egui::SystemTheme::Dark)
    } else {
        (egui::Theme::Light, egui::SystemTheme::Light)
    };
    ctx.set_theme(theme);
    ctx.style_mut_of(theme, style);
    ctx.send_viewport_cmd(egui::ViewportCommand::SetTheme(title_bar));
}

/// `a` con una parte (0.0 a 1.0) de `b`.
pub fn mix(a: Color32, b: Color32, part: f32) -> Color32 {
    let f = |a: u8, b: u8| (f32::from(a) + (f32::from(b) - f32::from(a)) * part).round() as u8;
    Color32::from_rgb(f(a.r(), b.r()), f(a.g(), b.g()), f(a.b(), b.b()))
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
