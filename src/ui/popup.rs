//! Una ventanita sin marco para lo que no cabe dentro de la de PathShift (la lista de un selector).
//!
//! egui sabe abrir ventanas; `sys::popup` le pide al sistema lo que le falta para portarse como una lista:
//! no quitarle el foco a la principal, no salir en la barra de tareas ni en Alt + Tab, y aparecer ya
//! dibujada. Las ideas vienen de Dear ImGui (`imgui_impl_win32.cpp`) y de Avalonia (`PopupImpl`), ambos
//! con licencia MIT; el código es propio.

use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use eframe::egui::{self, Rect, ViewportBuilder, ViewportId};

use super::sys::popup::{self as window, Edge};
use super::{motion, theme};

/// Por este nombre, con su número detrás, se reconoce la ventanita; no se ve en ningún sitio.
const TITLE: &str = "PathShift popup";
/// Las esquinas mientras se mueve; quieta, las pone Windows.
pub(super) const ROUND: f32 = 8.0;
/// Si en este tiempo no se ha dibujado, algo falla: se vuelve a la lista de dentro.
const PATIENCE: Duration = Duration::from_millis(900);

/// La ventana principal. Sin ella (p. ej. en las pruebas) no se abre ninguna otra.
static OWNER: AtomicIsize = AtomicIsize::new(0);
static BROKEN: AtomicBool = AtomicBool::new(false);
/// Cuántas se han abierto: cada una es una ventana nueva, aunque la anterior aún se esté yendo.
static COUNT: AtomicUsize = AtomicUsize::new(0);
pub fn set_owner(hwnd: Option<isize>) {
    OWNER.store(hwnd.unwrap_or(0), Ordering::Relaxed);
}

/// Un sitio de la pantalla, en píxeles: izquierda, arriba, ancho y alto.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub(super) x: i32,
    pub(super) y: i32,
    pub(super) w: i32,
    pub(super) h: i32,
}

impl Place {
    /// `rect`, en puntos de la ventana principal, con la esquina de esta en `origin`.
    fn new(rect: Rect, ppp: f32, origin: (i32, i32)) -> Self {
        let px = |v: f32| (v * ppp).round() as i32;
        Self { x: origin.0 + px(rect.left()), y: origin.1 + px(rect.top()), w: px(rect.width()), h: px(rect.height()) }
    }

    fn fits(&self, room: &Self) -> bool {
        self.x >= room.x && self.y >= room.y && self.x + self.w <= room.x + room.w && self.y + self.h <= room.y + room.h
    }

    fn moved(&self, now: &Self) -> bool {
        (self.x - now.x).abs().max((self.y - now.y).abs()) > 2
    }
}

/// Dónde cae `rect` en la pantalla.
fn on_screen(ctx: &egui::Context, owner: isize, rect: Rect) -> Place {
    Place::new(rect, ctx.pixels_per_point(), window::corner(owner))
}

/// El sitio de `rect` si cabe entero en el monitor de la ventana, sin la barra de tareas.
pub fn place(ctx: &egui::Context, rect: Rect) -> Option<Place> {
    let owner = OWNER.load(Ordering::Relaxed);
    if owner == 0 || ctx.embed_viewports() || BROKEN.load(Ordering::Relaxed) {
        return None;
    }
    let place = on_screen(ctx, owner, rect);
    window::room(owner).is_some_and(|room| place.fits(&room)).then_some(place)
}

struct Inner {
    place: Place,
    since: Instant,
    drawn: bool,
    /// Lo que mide en puntos y la fila de la que sale, si se mueve.
    size: egui::Vec2,
    row: Option<Rect>,
    /// Desde cuándo está a la vista, en la hora de las animaciones.
    shown: Option<f64>,
    /// El trozo que se ve, en puntos de la ventanita. `None`: entera.
    seen: Option<Rect>,
    leaving: bool,
}

/// Lo que se dibuja en ella.
pub type Draw = Arc<dyn Fn(&mut egui::Ui) + Send + Sync>;

/// La que se está recogiendo.
#[derive(Clone)]
struct Going {
    popup: Popup,
    /// Su borde.
    edge: Option<Edge>,
    size: egui::Vec2,
    draw: Draw,
    /// De dónde a dónde.
    from: Rect,
    row: Rect,
    /// Lo que baja lo de dentro mientras tanto.
    slide: f32,
    /// Desde cuándo. `None`: aún no; antes la principal dibuja lo que cambió al elegir.
    since: Option<f64>,
    pass: u64,
}

fn going_id() -> egui::Id {
    egui::Id::new("popup_going")
}

/// En cada fotograma de la principal: sigue recogiendo la lista que se cerró.
pub fn going(ctx: &egui::Context) {
    let Some(mut g) = ctx.data(|d| d.get_temp::<Going>(going_id())) else { return };
    if g.since.is_none() && ctx.cumulative_pass_nr() > g.pass + 1 {
        g.since = Some(motion::now(ctx));
        if let Some(hwnd) = g.popup.find() {
            window::undress(hwnd);
        }
        let started = g.clone();
        ctx.data_mut(|d| d.insert_temp(going_id(), started));
    }
    let (_, seconds) = motion::list_times(ctx);
    let t = if seconds > 0.0 { g.since.map_or(0.0, |at| (motion::now(ctx) - at) as f32 / seconds) } else { 1.0 };
    if t >= 1.0 {
        stop_going(ctx);
        return;
    }
    // Solo se recorta: volver a dibujarla le quitaría turnos a la principal.
    let band = motion::band(g.from, g.row, t, true);
    g.popup.roll(band, g.size, g.slide * motion::away(t));
    if let Some(edge) = g.edge {
        edge.put(band, g.size);
    }
    g.popup.show(ctx, g.size, g.draw);
    ctx.request_repaint();
}

fn stop_going(ctx: &egui::Context) {
    if let Some(g) = ctx.data(|d| d.get_temp::<Going>(going_id())) {
        ctx.data_mut(|d| d.remove::<Going>(going_id()));
        if let Some(edge) = g.edge {
            edge.close();
        }
        g.popup.hide();
    }
}

/// Una ventanita abierta.
#[derive(Clone)]
pub struct Popup(Arc<Mutex<Inner>>, usize);

impl Popup {
    pub fn new(ctx: &egui::Context, place: Place, size: egui::Vec2, row: Rect) -> Self {
        stop_going(ctx);
        window::set_leaving(false);
        let row = (motion::list_times(ctx).0 > 0.0).then_some(row);
        let inner = Inner { place, since: Instant::now(), drawn: false, size, row, shown: None, seen: None, leaving: false };
        Self(Arc::new(Mutex::new(inner)), COUNT.fetch_add(1, Ordering::Relaxed))
    }

    pub fn viewport(&self) -> ViewportId {
        ViewportId(egui::Id::new(("popup", self.1)))
    }

    fn title(&self) -> String {
        format!("{TITLE} {}", self.1)
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Lo que señalaba (`rect`) ya no está donde estaba.
    pub fn moved(&self, ctx: &egui::Context, rect: Rect) -> bool {
        self.lock().place.moved(&on_screen(ctx, OWNER.load(Ordering::Relaxed), rect))
    }

    /// Hay que llamarlo en cada fotograma mientras esté abierta. `false`: Windows no la abrió, y ya no se
    /// intentará más.
    pub fn show(&self, ctx: &egui::Context, size: egui::Vec2, draw: Draw) -> bool {
        {
            let inner = self.lock();
            if !inner.drawn && inner.since.elapsed() > PATIENCE {
                BROKEN.store(true, Ordering::Relaxed);
                return false;
            }
            if !inner.drawn {
                ctx.request_repaint_after(PATIENCE);
            }
        }
        // Nace lejos de la pantalla: se trae cuando ya tiene algo dibujado, y así no parpadea.
        let builder = ViewportBuilder::default()
            .with_title(self.title())
            .with_position([-30_000.0, -30_000.0])
            .with_inner_size(size)
            .with_decorations(false)
            .with_resizable(false)
            .with_active(false)
            .with_taskbar(false);
        let this = self.clone();
        ctx.show_viewport_deferred(self.viewport(), builder, move |ctx, _| {
            egui::CentralPanel::default().frame(egui::Frame::none().fill(theme::colors().control)).show(ctx, |ui| draw(ui));
            this.settle(ctx);
        });
        true
    }

    /// La expande desde `row`, hacia arriba y hacia abajo. Hay que llamarlo cada vez que se dibuja.
    pub fn unfold(&self, ui: &egui::Ui, row: Rect) {
        let all = ui.max_rect();
        let (seconds, _) = motion::list_times(ui.ctx());
        let (shown, seen) = {
            let inner = self.lock();
            if inner.leaving {
                return;
            }
            (inner.shown, inner.seen)
        };
        let t = shown.map_or(0.0, |at| if seconds > 0.0 { (motion::now(ui.ctx()) - at) as f32 / seconds } else { 1.0 });
        if t < 1.0 {
            let band = motion::band(row, all, t, false);
            // El borde de Windows no sale hasta que se ve entera.
            let edge = egui::Stroke::new(1.0_f32, theme::list_edge());
            ui.painter().rect_stroke(band.shrink(0.5), ROUND, edge);
            self.cut(Some(band), all.size(), true);
            ui.ctx().request_repaint();
        } else if seen.is_some() {
            self.cut(None, all.size(), true);
        }
    }

    /// Deja a la vista solo `band`; con `None`, entera y con las esquinas y el borde de Windows.
    fn cut(&self, band: Option<Rect>, size: egui::Vec2, redraw: bool) {
        let px = {
            let mut inner = self.lock();
            inner.seen = band;
            inner.place.h as f32 / size.y
        };
        // Recortarla hace que Windows le hable: que no haya nada cogido.
        let Some(hwnd) = self.find() else { return };
        window::cut(hwnd, band, size.x, px, redraw);
    }

    /// Como `cut`, con lo de dentro `down` puntos más abajo. No se vuelve a dibujar: se mueve la ventanita entera y el
    /// recorte, al revés, así que a la vista solo se mueve lo de dentro.
    fn roll(&self, band: Rect, size: egui::Vec2, down: f32) {
        let Place { x, y, h, .. } = self.lock().place;
        let px = h as f32 / size.y;
        // En píxeles enteros los dos, o el recorte temblaría.
        let steps = (down * px).round();
        if let Some(hwnd) = self.find() {
            window::shift(hwnd, x, y + steps as i32);
        }
        self.cut(Some(band.translate(egui::Vec2::new(0.0, -steps / px))), size, false);
    }

    /// Ya no recibe el ratón. Mientras se mueve sobre la ventanita, Windows le da a ella todos los turnos de dibujo y
    /// la principal, que es la que aplica lo elegido, espera (medido: más de medio segundo).
    pub fn let_go(&self) {
        self.lock().leaving = true;
        window::set_leaving(true);
        window::wake(OWNER.load(Ordering::Relaxed));
    }

    /// Se cierra recogiéndose en `row` mientras lo de dentro baja `slide`. `still`: sigue en su sitio; si no, se quita sin más.
    pub fn leave(&self, ctx: &egui::Context, size: egui::Vec2, draw: Draw, row: Rect, slide: f32, still: bool) {
        self.let_go();
        let (shown, seen) = {
            let inner = self.lock();
            (inner.shown, inner.seen)
        };
        if !still || shown.is_none() || motion::list_times(ctx).1 <= 0.0 {
            self.hide();
            return;
        }
        let from = seen.unwrap_or(Rect::from_min_size(egui::Pos2::ZERO, size));
        let place = self.lock().place;
        // El de Windows se quita al empezar a moverse: con los dos un instante, no parpadea.
        let edge = self.find().and_then(|hwnd| Edge::new(hwnd, place, from, size));
        let new = Going { popup: self.clone(), edge, size, draw, from, row, slide, since: None, pass: ctx.cumulative_pass_nr() };
        ctx.data_mut(|d| d.insert_temp(going_id(), new));
        ctx.request_repaint();
    }

    /// La quita de la vista ya, sin esperar a la ventana principal.
    fn hide(&self) {
        let Some(hwnd) = self.find() else { return };
        if window::hide(hwnd) {
            window::wake(OWNER.load(Ordering::Relaxed));
        }
    }

    /// Tras dibujarse la primera vez, se viste de lista; a la segunda, se trae a su sitio.
    fn settle(&self, ctx: &egui::Context) {
        if ctx.cumulative_pass_nr_for(ctx.viewport_id()) < 1 {
            ctx.request_repaint();
            return;
        }
        let mut inner = self.lock();
        if inner.drawn {
            return;
        }
        let Some(hwnd) = self.find() else {
            ctx.request_repaint();
            return;
        };
        inner.drawn = true;
        let place = inner.place;
        let (size, row) = (inner.size, inner.row);
        // Mover la ventana hace que Windows le hable: que no haya nada cogido.
        drop(inner);
        // Nació visible, y Windows sigue con su animación de abrir ventanas: se esconde para cortarla y sale
        // ya en su sitio, sin otra (`dress` la quita).
        window::dress(hwnd, OWNER.load(Ordering::Relaxed));
        window::hide(hwnd);
        if let Some(row) = row {
            self.cut(Some(row), size, false);
        }
        window::appear(hwnd, place);
        self.lock().shown = Some(motion::now(ctx));
        ctx.request_repaint();
    }

    /// Su ventana.
    fn find(&self) -> Option<isize> {
        window::find(&self.title())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{pos2, vec2};

    #[test]
    fn it_opens_only_where_it_fits_whole() {
        let screen = Place { x: 0, y: 0, w: 1920, h: 1040 };
        let list = |y: f32, origin: (i32, i32)| Place::new(Rect::from_min_size(pos2(100.0, y), vec2(300.0, 240.0)), 1.5, origin);
        // Se sale por arriba de la ventana, pero no de la pantalla.
        assert_eq!(list(-100.0, (200, 200)), Place { x: 350, y: 50, w: 450, h: 360 });
        assert!(list(-100.0, (200, 200)).fits(&screen));
        assert!(!list(-100.0, (200, 100)).fits(&screen), "se saldría por arriba");
        assert!(!list(500.0, (0, 0)).fits(&screen), "taparía la barra de tareas");
        assert!(!list(0.0, (-300, 0)).fits(&screen));
        // Un redondeo no es moverse.
        assert!(!list(0.0, (0, 0)).moved(&list(1.0, (0, 0))) && list(0.0, (0, 0)).moved(&list(0.0, (0, 9))));
    }

    #[test]
    fn without_a_main_window_it_stays_inside() {
        assert!(place(&egui::Context::default(), Rect::from_min_size(pos2(0.0, 0.0), vec2(10.0, 10.0))).is_none());
    }
}
