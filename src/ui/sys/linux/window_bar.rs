//! La ventana sin la barra del sistema: mover, estirar y agrandar se le piden al escritorio, así acomodarla en un borde de
//! la pantalla sigue funcionando.
//!
//! Se mira el ratón al empezar cada fotograma, antes que nadie: lo que se pulsa en la barra o en un borde es de la ventana, no de lo que
//! haya debajo. La barra propia la dibuja `ui/window_bar.rs`. Si en algún escritorio va mal, `PATHSHIFT_SYSTEM_BAR=1` deja la suya.

use std::cell::Cell;
use std::sync::{Arc, Mutex, PoisonError};

use eframe::egui::{self, viewport::ResizeDirection, CursorIcon, PointerButton, Pos2, Rect, ViewportCommand};

use crate::ui::theme;

/// Lo que se pulsa de cada borde para estirar, y lo que miden las esquinas, en puntos.
const EDGE: f32 = 6.0;
const CORNER: f32 = 16.0;

/// ¿Se pidió conservar la barra del escritorio?
pub fn system_bar() -> bool {
    std::env::var_os("PATHSHIFT_SYSTEM_BAR").is_some_and(|v| !v.is_empty() && v != "0")
}

/// En puntos de la ventana: por dónde se arrastra y lo que se pulsa dentro.
#[derive(Clone, Copy)]
struct Zones {
    drag: Rect,
    hole: Rect,
}

impl Zones {
    fn moves(&self, at: Pos2) -> bool {
        self.drag.contains(at) && !self.hole.contains(at)
    }
}

/// La ventana sin la barra del escritorio.
pub struct Frame {
    ctx: egui::Context,
    zones: Arc<Mutex<Zones>>,
    /// El tamaño mínimo pedido, en píxeles.
    min: Cell<(i32, i32)>,
}

impl Frame {
    pub fn new(ctx: &egui::Context, _id: isize) -> Option<Self> {
        if system_bar() {
            return None;
        }
        let zones = Arc::new(Mutex::new(Zones { drag: Rect::NOTHING, hole: Rect::NOTHING }));
        let shared = zones.clone();
        ctx.on_begin_pass("window_bar", Arc::new(move |ctx| press(ctx, *shared.lock().unwrap_or_else(PoisonError::into_inner))));
        ctx.on_end_pass("window_bar", Arc::new(finish));
        Some(Self { ctx: ctx.clone(), zones, min: Cell::new((0, 0)) })
    }

    fn zones(&self, change: impl FnOnce(&mut Zones)) {
        change(&mut self.zones.lock().unwrap_or_else(PoisonError::into_inner));
    }

    /// Los archivos copiados llegan también como texto: no hace falta mirar la tecla.
    pub fn take_paste(&self) -> bool {
        false
    }

    /// «Agrandar» es un botón como los demás: ya lo ve egui.
    pub fn on_maximize(&self) -> bool {
        false
    }

    /// Por dónde se arrastra, en puntos.
    pub fn set_zones(&self, drag: Rect, _maximize: Rect, _ppp: f32) {
        self.zones(|z| z.drag = drag);
    }

    /// Lo que se pulsa dentro de la barra.
    pub fn set_holes(&self, [hole]: [Rect; 1], _ppp: f32) {
        self.zones(|z| z.hole = hole);
    }

    /// Lo menos que puede medir el contenido, en píxeles; si ya mide menos, crece.
    pub fn keep_min_size(&self, min: (i32, i32)) {
        if self.min.replace(min) == min {
            return;
        }
        let min = egui::vec2(min.0 as f32, min.1 as f32) / self.ctx.pixels_per_point();
        self.ctx.send_viewport_cmd(ViewportCommand::MinInnerSize(min));
        let size = self.ctx.screen_rect().size();
        if !filled(&self.ctx) && (size.x < min.x || size.y < min.y) {
            self.ctx.send_viewport_cmd(ViewportCommand::InnerSize(size.max(min)));
        }
    }
}

/// Ocupa la pantalla entera: no se estira.
fn filled(ctx: &egui::Context) -> bool {
    ctx.input(|i| i.viewport().maximized == Some(true) || i.viewport().fullscreen == Some(true))
}

/// De qué borde o esquina se estira en ese punto.
fn edge_at(window: Rect, at: Pos2) -> Option<ResizeDirection> {
    let away = [at.y - window.top(), window.bottom() - at.y, at.x - window.left(), window.right() - at.x];
    if !window.contains(at) || away.iter().all(|d| *d > EDGE) {
        return None;
    }
    let [up, down, left, right] = away.map(|d| d <= CORNER);
    Some(match (up, down, left, right) {
        (true, _, true, _) => ResizeDirection::NorthWest,
        (true, _, _, true) => ResizeDirection::NorthEast,
        (_, true, true, _) => ResizeDirection::SouthWest,
        (_, true, _, true) => ResizeDirection::SouthEast,
        (true, ..) => ResizeDirection::North,
        (_, true, ..) => ResizeDirection::South,
        (_, _, true, _) => ResizeDirection::West,
        _ => ResizeDirection::East,
    })
}

/// Lo que se pulsó en los bordes o en la barra se le pasa al escritorio.
fn press(ctx: &egui::Context, zones: Zones) {
    if ctx.viewport_id() != egui::ViewportId::ROOT {
        return;
    }
    let full = filled(ctx);
    let (window, pointer) = ctx.input(|i| (i.screen_rect, i.pointer.clone()));
    let Some(at) = pointer.interact_pos() else { return };
    let edge = edge_at(window, at).filter(|_| !full && pointer.button_pressed(PointerButton::Primary));
    if let Some(edge) = edge {
        hand_over(ctx, ViewportCommand::BeginResize(edge));
    } else if zones.moves(at) && pointer.button_double_clicked(PointerButton::Primary) {
        hand_over(ctx, ViewportCommand::Maximized(!full));
    } else if pointer.primary_down() && pointer.is_decidedly_dragging() && pointer.press_origin().is_some_and(|from| zones.moves(from)) {
        hand_over(ctx, ViewportCommand::StartDrag);
    }
}

/// Desde aquí el ratón es del escritorio. No avisa de cuándo se suelta: si egui siguiera creyéndolo pulsado, nada se
/// iluminaría al pasar por encima hasta el clic siguiente.
fn hand_over(ctx: &egui::Context, order: ViewportCommand) {
    ctx.send_viewport_cmd(order);
    ctx.input_mut(|i| i.pointer = egui::PointerState::default());
}

/// Encima de todo: una raya alrededor, porque sin su barra el escritorio no le pone sombra, y la flecha de estirar.
fn finish(ctx: &egui::Context) {
    if ctx.viewport_id() != egui::ViewportId::ROOT || filled(ctx) {
        return;
    }
    let window = ctx.screen_rect();
    let layer = egui::LayerId::new(egui::Order::Foreground, egui::Id::new("window_edge"));
    let line = 1.0 / ctx.pixels_per_point();
    ctx.layer_painter(layer).rect_stroke(window.shrink(line / 2.0), 0.0, egui::Stroke::new(line, theme::colors().border));
    let (at, busy) = ctx.input(|i| (i.pointer.latest_pos(), i.pointer.any_down()));
    if let Some(edge) = at.filter(|_| !busy).and_then(|at| edge_at(window, at)) {
        ctx.set_cursor_icon(match edge {
            ResizeDirection::North => CursorIcon::ResizeNorth,
            ResizeDirection::South => CursorIcon::ResizeSouth,
            ResizeDirection::West => CursorIcon::ResizeWest,
            ResizeDirection::East => CursorIcon::ResizeEast,
            ResizeDirection::NorthWest => CursorIcon::ResizeNorthWest,
            ResizeDirection::NorthEast => CursorIcon::ResizeNorthEast,
            ResizeDirection::SouthWest => CursorIcon::ResizeSouthWest,
            ResizeDirection::SouthEast => CursorIcon::ResizeSouthEast,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{pos2, vec2, Event};

    #[test]
    fn each_edge_and_corner_stretches_its_way() {
        let window = Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0));
        let at = |x, y| edge_at(window, pos2(x, y));
        use ResizeDirection::*;
        for (x, y, way) in [
            (400.0, 2.0, North), (400.0, 598.0, South), (2.0, 300.0, West), (798.0, 300.0, East),
            (2.0, 2.0, NorthWest), (12.0, 3.0, NorthWest), (797.0, 12.0, NorthEast), (3.0, 590.0, SouthWest), (790.0, 599.0, SouthEast),
        ] {
            assert_eq!(at(x, y), Some(way), "{x} {y}");
        }
        assert_eq!((at(12.0, 12.0), at(400.0, 300.0), at(-3.0, 300.0)), (None, None, None));
    }

    /// Una ventana con la barra puesta y un botón en medio de ella.
    struct Window {
        ctx: egui::Context,
        frame: Frame,
        time: f64,
        full: bool,
    }

    const BUTTON: Rect = Rect { min: pos2(300.0, 0.0), max: pos2(400.0, 48.0) };

    impl Window {
        fn new() -> Self {
            let ctx = egui::Context::default();
            let frame = Frame::new(&ctx, 0).unwrap();
            let mut window = Self { ctx, frame, time: 0.0, full: false };
            window.pass(vec![]);
            window
        }

        /// Lo que se le pide al escritorio y si se pulsó el botón.
        fn pass(&mut self, events: Vec<Event>) -> (Vec<ViewportCommand>, bool) {
            self.time += 0.02;
            let mut input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0))),
                time: Some(self.time),
                events,
                ..Default::default()
            };
            input.viewports.entry(egui::ViewportId::ROOT).or_default().maximized = Some(self.full);
            let mut clicked = false;
            let out = self.ctx.run(input, |ctx| {
                self.frame.set_zones(Rect::from_min_max(Pos2::ZERO, pos2(650.0, 48.0)), Rect::NOTHING, 1.0);
                self.frame.set_holes([BUTTON], 1.0);
                egui::CentralPanel::default().show(ctx, |ui| {
                    clicked = ui.interact(BUTTON, ui.id().with("button"), egui::Sense::click()).clicked();
                });
            });
            (out.viewport_output[&egui::ViewportId::ROOT].commands.clone(), clicked)
        }

        fn click(&mut self, at: Pos2) -> (Vec<ViewportCommand>, bool) {
            let press = |pressed| Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Default::default() };
            let first = self.pass(vec![Event::PointerMoved(at), press(true)]).0;
            let (then, clicked) = self.pass(vec![press(false)]);
            ([first, then].concat(), clicked)
        }

        fn drag(&mut self, from: Pos2) -> Vec<ViewportCommand> {
            let press = Event::PointerButton { pos: from, button: PointerButton::Primary, pressed: true, modifiers: Default::default() };
            let mut all = self.pass(vec![Event::PointerMoved(from)]).0;
            all.extend(self.pass(vec![press]).0);
            for n in 1..4 {
                all.extend(self.pass(vec![Event::PointerMoved(from + vec2(10.0, 5.0) * n as f32)]).0);
            }
            all
        }
    }

    #[test]
    fn the_bar_moves_the_window_and_its_buttons_do_not() {
        let mut w = Window::new();
        assert_eq!(w.drag(pos2(100.0, 24.0)), [ViewportCommand::StartDrag], "una sola vez");
        assert!(!w.ctx.input(|i| i.pointer.any_down()), "ya no cree que siga pulsado");
        assert_eq!(Window::new().drag(BUTTON.center()), []);
        assert_eq!(Window::new().drag(pos2(100.0, 200.0)), [], "la página no la mueve");
        let mut w = Window::new();
        assert_eq!(w.click(BUTTON.center()), (vec![], true));
        // Tras moverla, el botón responde a la primera.
        w.drag(pos2(100.0, 24.0));
        assert_eq!(w.click(BUTTON.center()), (vec![], true));
    }

    #[test]
    fn two_clicks_on_the_bar_fill_the_screen() {
        let mut w = Window::new();
        let at = pos2(100.0, 24.0);
        assert_eq!(w.click(at).0, []);
        assert_eq!(w.click(at).0, [ViewportCommand::Maximized(true)]);
        let mut w = Window::new();
        w.full = true;
        w.click(at);
        assert_eq!(w.click(at).0, [ViewportCommand::Maximized(false)]);
    }

    #[test]
    fn an_edge_stretches_unless_it_fills_the_screen() {
        let mut w = Window::new();
        assert_eq!(w.click(pos2(799.0, 300.0)).0, [ViewportCommand::BeginResize(ResizeDirection::East)]);
        // También encima de un botón.
        assert_eq!(w.click(pos2(350.0, 2.0)), (vec![ViewportCommand::BeginResize(ResizeDirection::North)], false));
        w.full = true;
        assert_eq!(w.click(pos2(799.0, 300.0)).0, []);
        assert_eq!(w.click(pos2(350.0, 2.0)), (vec![], true));
    }

    #[test]
    fn a_window_smaller_than_the_least_grows() {
        let mut w = Window::new();
        w.frame.keep_min_size((900, 500));
        assert_eq!(w.pass(vec![]).0, [ViewportCommand::MinInnerSize(vec2(900.0, 500.0)), ViewportCommand::InnerSize(vec2(900.0, 600.0))]);
        w.frame.keep_min_size((900, 500));
        assert_eq!(w.pass(vec![]).0, []);
        w.frame.keep_min_size((700, 500));
        assert_eq!(w.pass(vec![]).0, [ViewportCommand::MinInnerSize(vec2(700.0, 500.0))]);
    }
}
