use std::path::{Path, PathBuf};

use eframe::egui;

use super::move_link::{self, MoveState};
use super::move_visual::{self, Trip};
use super::shortcuts::{drop_on, Side};
use super::taskbar::Progress;
use super::{theme, green, red, yellow};
use crate::app::SharedJournal;
use crate::core::preflight::SpaceForecast;
use crate::core::settings::{MoveView, Settings};
use crate::core::volume::Disk;
use crate::core::i18n::t;
use crate::core::{self, detector, LinkError, LinkKind};
use crate::tr;

#[derive(Default)]
pub struct CreateLinkState {
    move_state: MoveState,
    link_only: LinkOnlyState,
}

impl CreateLinkState {
    pub fn poll(&mut self) {
        self.move_state.poll();
    }

    pub fn progress(&self) -> Option<Progress> {
        self.move_state.progress()
    }

    /// Hay una operación en curso que no debe interrumpirse.
    pub fn is_busy(&self) -> bool {
        self.move_state.is_running()
    }

    /// Al cambiar de idioma: quita los mensajes escritos en el anterior.
    pub fn forget_texts(&mut self) {
        self.move_state.forget_texts();
        self.link_only.status = None;
    }

    /// Carpeta soltada sobre la ventana: pasa a ser la carpeta a mover.
    pub fn drop_folder(&mut self, path: &Path) {
        if !self.is_busy() {
            self.move_state.drop_source(path);
        }
    }

    /// Lo que cambiará el espacio de los discos, según la última simulación.
    pub fn forecast(&self) -> Option<&SpaceForecast> {
        self.move_state.forecast()
    }

    /// Un atajo usado en «Mover carpeta».
    pub fn move_shortcut(&mut self, side: Side, path: &Path) {
        if !self.is_busy() {
            self.move_state.use_shortcut(side, path);
        }
    }

    /// Un atajo usado en «Solo enlazar».
    pub fn link_shortcut(&mut self, side: Side, path: &Path) {
        self.link_only.use_shortcut(side, path);
    }

    /// Aplica el tipo de enlace por defecto (al abrir o al cambiarlo en Configuración).
    pub fn set_default_kind(&mut self, kind: LinkKind) {
        self.move_state.set_kind(kind);
    }
}

/// Página «Mover carpeta», con el selector de vista (`view`) en el título.
pub fn show_move(
    ui: &mut egui::Ui,
    st: &mut CreateLinkState,
    journal: Option<&SharedJournal>,
    cfg: &Settings,
    disks: &[Disk],
    view: &mut MoveView,
) {
    theme::middle(ui, ("move", *view), |ui| {
        theme::header(ui, t("Mover una carpeta", "Move a folder"), "", |ui| view_switch(ui, view));
        move_link::show(ui, &mut st.move_state, journal, cfg, disks, *view);
    });
}

/// «Visual» o «Sencilla», a la derecha del título. Vale para las dos páginas.
fn view_switch(ui: &mut egui::Ui, view: &mut MoveView) {
    // Al revés: se dibuja de derecha a izquierda.
    let options = [(MoveView::Simple, t("Sencilla", "Simple")), (MoveView::Visual, t("Visual", "Visual"))];
    for resp in theme::segmented(ui, view, &options, |_| true) {
        resp.on_hover_text(t(
            "Cambia cómo se ven «Mover carpeta» y «Solo enlazar». Hacen lo mismo.",
            "Changes how «Move folder» and «Link only» look. They do the same.",
        ));
    }
}

/// Contenido con desplazamiento que deja siempre a la vista los botones de debajo.
pub(super) fn above_buttons<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let height = ui.available_height() - theme::CONTROL_H - theme::GAP - ui.spacing().item_spacing.y;
    let out = egui::ScrollArea::vertical().auto_shrink([false, true]).max_height(height).show(ui, add);
    theme::set_hidden(ui, (out.content_size.y - out.inner_rect.height()).max(0.0));
    ui.add_space(theme::GAP);
    out.inner
}

/// Página «Solo enlazar».
pub fn show_link_only(ui: &mut egui::Ui, st: &mut CreateLinkState, view: &mut MoveView) {
    let help = t(
        "Crea un enlace en una ruta nueva que apunta a una carpeta que ya existe. No mueve nada.",
        "Creates a link at a new path that points to a folder that already exists. Nothing is moved.",
    );
    theme::middle(ui, ("link", *view), |ui| {
        theme::header(ui, t("Solo enlazar", "Link only"), help, |ui| view_switch(ui, view));
        link_only(ui, &mut st.link_only, *view);
    });
}

// ---------- Widgets compartidos ----------

/// Ancho de las etiquetas de la izquierda (rutas, tipo de enlace), para que todo quede alineado.
const LABEL_W: f32 = 136.0;

/// Etiqueta de la columna izquierda, alineada a la izquierda y centrada en alto.
pub(super) fn label_cell(ui: &mut egui::Ui, text: &str) -> egui::Response {
    label_cell_sized(ui, text, theme::CONTROL_H)
}

/// Como `label_cell`, para filas más bajas.
pub(super) fn label_cell_sized(ui: &mut egui::Ui, text: impl Into<egui::WidgetText>, height: f32) -> egui::Response {
    ui.allocate_ui_with_layout(
        egui::vec2(LABEL_W, height),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.set_min_size(egui::vec2(LABEL_W, height));
            ui.label(text)
        },
    )
    .inner
}

/// Fila «etiqueta | campo que ocupa el ancho disponible | Examinar».
/// Devuelve `true` si se pulsó «Examinar».
pub(super) fn path_row(
    ui: &mut egui::Ui,
    label: &str,
    help: &str,
    value: &mut String,
    hint: &str,
) -> bool {
    const BUTTON_W: f32 = 104.0;
    ui.horizontal(|ui| {
        label_cell(ui, label).on_hover_text(help);
        // De derecha a izquierda: el botón primero y el campo llena lo que queda, así
        // todos los «Examinar» quedan alineados.
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let browse = ui
                .add_sized([BUTTON_W, theme::CONTROL_H], egui::Button::new(t("Examinar", "Browse")))
                .clicked();
            let field_w = ui.available_width().max(150.0);
            theme::path_field(ui, value, hint, field_w);
            browse
        })
        .inner
    })
    .inner
}

/// Como `path_row`, donde además se puede soltar un atajo: devuelve también su carpeta.
pub(super) fn path_row_drop(
    ui: &mut egui::Ui,
    side: Side,
    label: &str,
    help: &str,
    value: &mut String,
    hint: &str,
) -> (bool, Option<PathBuf>) {
    let row = ui.scope(|ui| path_row(ui, label, help, value, hint));
    (row.inner, drop_on(ui, row.response.rect.expand(4.0), side))
}

/// Última carpeta elegida en esta sesión (solo en memoria: al cerrar se olvida).
static LAST_PICKED: std::sync::Mutex<Option<PathBuf>> = std::sync::Mutex::new(None);

/// Diálogo «elegir carpeta». Se abre en: la carpeta existente más cercana a lo
/// escrito en el campo → la última elegida en esta sesión → lo que recuerde
/// Windows (la última carpeta usada en este diálogo). La app no supone nada.
pub(super) fn pick_folder(title: &str, near: &str) -> Option<PathBuf> {
    let last = LAST_PICKED.lock().ok().and_then(|g| g.clone());
    let mut dialog = rfd::FileDialog::new().set_title(title);
    if let Some(dir) = start_dir(near, last) {
        dialog = dialog.set_directory(dir);
    }
    // Con dueña, el diálogo no se queda detrás de la ventana ni esta guarda clics.
    if let Some(owner) = Owner::current() {
        dialog = dialog.set_parent(&owner);
    }
    let picked = dialog.pick_folder()?;
    if let Ok(mut g) = LAST_PICKED.lock() {
        *g = Some(picked.clone());
    }
    Some(picked)
}

/// La ventana de PathShift, como dueña de un diálogo.
struct Owner(std::num::NonZeroIsize);

impl Owner {
    fn current() -> Option<Self> {
        // SAFETY: solo pregunta por la ventana activa de este hilo.
        let hwnd = unsafe { windows_sys::Win32::UI::Input::KeyboardAndMouse::GetActiveWindow() };
        std::num::NonZeroIsize::new(hwnd as isize).map(Self)
    }
}

impl raw_window_handle::HasWindowHandle for Owner {
    fn window_handle(&self) -> Result<raw_window_handle::WindowHandle<'_>, raw_window_handle::HandleError> {
        let raw = raw_window_handle::Win32WindowHandle::new(self.0);
        // SAFETY: es la ventana de la app, que sigue abierta mientras dura el diálogo.
        Ok(unsafe { raw_window_handle::WindowHandle::borrow_raw(raw.into()) })
    }
}

impl raw_window_handle::HasDisplayHandle for Owner {
    fn display_handle(&self) -> Result<raw_window_handle::DisplayHandle<'_>, raw_window_handle::HandleError> {
        Ok(raw_window_handle::DisplayHandle::windows())
    }
}

fn start_dir(near: &str, last: Option<PathBuf>) -> Option<PathBuf> {
    let near = Path::new(near.trim());
    if near.is_absolute() {
        if let Some(existing) = near.ancestors().find(|p| p.is_dir()) {
            return Some(existing.to_path_buf());
        }
    }
    // Sin nada: que decida Windows (no la carpeta desde donde se lanzó la app,
    // que suele ser Descargas o la carpeta del .exe).
    last.filter(|p| p.is_dir())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn start_dir_prefers_field_then_last_then_windows() {
        let tmp = std::env::temp_dir();
        // Campo con una ruta que aún no existe: su carpeta existente más cercana.
        let field = tmp.join("no-existe-aun").join("App");
        assert_eq!(start_dir(&field.display().to_string(), None), Some(tmp.clone()));
        // Campo vacío: la última elegida; si no hay, nada (decide Windows).
        assert_eq!(start_dir("", Some(tmp.clone())), Some(tmp));
        assert_eq!(start_dir("  ", None), None);
        // Una ruta relativa o una última carpeta que ya no existe se ignoran.
        assert_eq!(start_dir("x", None), None);
        assert_eq!(start_dir("", Some(PathBuf::from(r"Z:\ya\no\existe"))), None);
    }
}

/// Selector de tipo de enlace; `enabled` decide qué tipos se pueden elegir.
pub(super) fn kind_selector(
    ui: &mut egui::Ui,
    kind: &mut LinkKind,
    enabled: impl Fn(LinkKind) -> bool,
) {
    // Más juntos que las filas del formulario: la explicación es de la barra.
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 4.0;
        ui.horizontal(|ui| {
            label_cell(ui, t("Tipo de enlace", "Link type"));
            let options: Vec<(LinkKind, &str)> = LinkKind::ALL.iter().map(|k| (*k, k.label())).collect();
            kind_choices(theme::joined(ui, kind, &options, &enabled));
        });
        ui.spacing_mut().interact_size.y = 0.0; // si no, la fila mide como un botón
        ui.horizontal(|ui| {
            ui.add_space(LABEL_W + ui.spacing().item_spacing.x);
            theme::help(ui, kind.summary());
        });
    });
    symlink_hint(ui, *kind);
}

/// Ayuda de cada tipo de enlace al pasar el ratón.
pub(super) fn kind_choices(resps: Vec<egui::Response>) {
    for (k, resp) in LinkKind::ALL.iter().zip(resps) {
        if resp.sense.click {
            resp.on_hover_text(k.tooltip());
        } else {
            resp.on_hover_text(tr!("{}\n\n(No disponible aquí)", "{}\n\n(Not available here)", k.tooltip()));
        }
    }
}

/// Aviso si se eligió Symlink pero este proceso no puede crearlos.
pub(super) fn symlink_hint(ui: &mut egui::Ui, kind: LinkKind) {
    if kind == LinkKind::Symlink && !detector::can_create_symlinks() {
        ui.colored_label(
            yellow(),
            t("\u{E4E0} Para usar Symlink activa el Modo de desarrollador (Configuración) o cierra \
             PathShift y ábrelo con clic derecho > «Ejecutar como administrador». \
             Junction funciona sin nada de eso.", "\u{E4E0} To use Symlink turn on Developer Mode (Settings) or close \
             PathShift and open it with right click > «Run as administrator». \
             Junction works without any of that."),
        );
    }
}

// ---------- Modo «Solo enlazar» ----------

#[derive(Default)]
struct LinkOnlyState {
    /// Ruta donde se creará el enlace (todavía no debe existir).
    link_path: String,
    /// Carpeta real a la que apuntará el enlace (debe existir).
    target_path: String,
    kind: LinkKind,
    status: Option<(egui::Color32, String)>,
    /// Último enlace creado: su ruta "ya existe", pero no hay que avisar por eso.
    created_link: Option<PathBuf>,
}

impl LinkOnlyState {
    /// Elige la carpeta padre del enlace y le añade el nombre de la carpeta real.
    fn pick_link(&mut self) {
        if let Some(parent) = pick_folder(t("Carpeta donde se creará el enlace", "Folder where the link will be created"), &self.link_path) {
            self.link_in(&parent);
        }
    }

    fn link_in(&mut self, parent: &Path) {
        let name = Path::new(self.target_path.trim())
            .file_name()
            .map(PathBuf::from)
            .unwrap_or_default();
        self.link_path = parent.join(name).display().to_string();
    }

    /// `near`: dónde se abre «Examinar».
    fn pick_target(&mut self, near: &str) {
        if let Some(p) = pick_folder(t("Carpeta real (existente)", "Real folder (existing)"), near) {
            self.target_path = p.display().to_string();
        }
    }

    /// «Desde» dice dónde poner el enlace; en «Hacia» se elige la carpeta real.
    fn use_shortcut(&mut self, side: Side, path: &Path) {
        self.status = None;
        match side {
            Side::From => self.link_in(path),
            Side::To => self.pick_target(&path.display().to_string()),
        }
    }

    /// El enlace que se ve en los campos es el que se acaba de crear.
    fn just_created(&self) -> bool {
        self.created_link.as_deref().is_some_and(|p| p == Path::new(self.link_path.trim()))
    }
}

fn link_only(ui: &mut egui::Ui, st: &mut LinkOnlyState, view: MoveView) {
    above_buttons(ui, |ui| {
        match view {
            MoveView::Simple => {
                theme::card(ui, None, |ui| theme::form(ui, |ui| link_only_fields(ui, st)));
                ui.add_space(theme::GAP);
                theme::card(ui, None, |ui| kind_selector(ui, &mut st.kind, |k| k == LinkKind::Symlink));
            }
            MoveView::Visual => link_only_visual(ui, st),
        }
        if let Some((color, text)) = &st.status {
            ui.add_space(theme::GAP);
            theme::card(ui, None, |ui| theme::status(ui, *color, text));
        }
    });
    link_only_actions(ui, st);
}

/// Dónde estará el enlace > a qué carpeta lleva.
fn link_only_visual(ui: &mut egui::Ui, st: &mut LinkOnlyState) {
    use egui_phosphor::regular as icon;
    let (link, target) = (PathBuf::from(st.link_path.trim()), PathBuf::from(st.target_path.trim()));
    let trip = if st.just_created() { Trip::Done } else { Trip::Idle };
    let inside = |p: &Path, empty: &str| match p.parent().filter(|_| p.file_name().is_some()) {
        Some(parent) => tr!("Dentro de {}", "Inside {}", parent.display()),
        None => empty.to_owned(),
    };
    let (mut pick_link, mut pick_target) = (false, false);
    let (left, right) = move_visual::pair(
        ui,
        trip,
        |ui| {
            let detail = inside(&link, t("Una ruta que aún no exista", "A path that does not exist yet"));
            move_visual::title(ui, t("El enlace estará en", "The link will be at"), icon::LINK, &link, t("Elige dónde", "Choose where"), &detail);
            pick_link = move_visual::path_field(ui, &mut st.link_path, r"C:\Users\X\Juegos\MiJuego");
        },
        |ui| {
            let detail = inside(&target, t("Una carpeta que ya tengas", "A folder you already have"));
            move_visual::title(ui, t("Apunta a", "Points to"), icon::FOLDER, &target, t("Elige la carpeta", "Choose the folder"), &detail);
            pick_target = move_visual::path_field(ui, &mut st.target_path, r"D:\Juegos\MiJuego");
        },
    );
    if pick_link {
        st.pick_link();
    }
    if pick_target {
        st.pick_target(&st.target_path.clone());
    }
    for (rect, side) in [(left, Side::From), (right, Side::To)] {
        if let Some(path) = drop_on(ui, rect, side) {
            st.use_shortcut(side, &path);
        }
    }
    if !st.just_created() {
        link_path_hint(ui, &mut st.link_path, 0.0);
    }
    ui.add_space(theme::GAP);
    move_visual::kind_card(ui, &mut st.kind, |k| k == LinkKind::Symlink);
    symlink_hint(ui, st.kind);
}

/// Rutas de «Solo enlazar».
fn link_only_fields(ui: &mut egui::Ui, st: &mut LinkOnlyState) {
    let (browse, dropped) = path_row_drop(
        ui,
        Side::From,
        t("Enlace nuevo", "New link"),
        t("Ruta donde aparecerá el enlace. No debe existir todavía.\n\
         «Examinar» elige la carpeta padre y usa el nombre de la carpeta real.", "Path where the link will appear. It must not exist yet.\n\
         «Browse» picks the parent folder and uses the real folder's name."),
        &mut st.link_path,
        r"C:\Users\X\Juegos\MiJuego",
    );
    if browse {
        st.pick_link();
    }
    if let Some(path) = dropped {
        st.use_shortcut(Side::From, &path);
    }
    if !st.just_created() {
        link_path_hint(ui, &mut st.link_path, LABEL_W + ui.spacing().item_spacing.x);
    }

    let (browse, dropped) = path_row_drop(
        ui,
        Side::To,
        t("Carpeta real", "Real folder"),
        t("Carpeta existente a la que apuntará el enlace.", "Existing folder the link will point to."),
        &mut st.target_path,
        r"D:\Juegos\MiJuego",
    );
    if browse {
        st.pick_target(&st.target_path.clone());
    }
    if let Some(path) = dropped {
        st.use_shortcut(Side::To, &path);
    }
}

/// Botón «Crear enlace».
fn link_only_actions(ui: &mut egui::Ui, st: &mut LinkOnlyState) {
    let ready = !st.link_path.trim().is_empty() && !st.target_path.trim().is_empty();
    // `horizontal` limita el alto: si no, el botón se centra en toda la página.
    let clicked = ui
        .horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_enabled(ready, theme::primary(t("Crear enlace", "Create link"))).clicked()
            })
            .inner
        })
        .inner;
    if clicked {
        let link = PathBuf::from(st.link_path.trim());
        let target = PathBuf::from(st.target_path.trim());
        st.status = Some(match core::create_link(st.kind, &link, &target) {
            Ok(()) => {
                let msg = tr!(
                    "\u{E184} Enlace creado: {}  ->  {}", "\u{E184} Link created: {}  ->  {}",
                    link.display(),
                    target.display()
                );
                st.created_link = Some(link);
                (green(), msg)
            }
            Err(e @ LinkError::PrivilegeNotHeld) => (yellow(), format!("\u{E4E0} {e}")),
            Err(e) => (red(), format!("\u{E4F8} Error: {e}")),
        });
    }
}

/// Si la ruta del enlace ya existe, lo avisa al momento y ofrece un nombre libre.
/// `indent`: para alinearlo con el campo.
fn link_path_hint(ui: &mut egui::Ui, link_path: &mut String, indent: f32) {
    let path = PathBuf::from(link_path.trim());
    if path.as_os_str().is_empty() || std::fs::symlink_metadata(&path).is_err() {
        return;
    }
    ui.horizontal_wrapped(|ui| {
        ui.add_space(indent);
        ui.colored_label(yellow(), t("\u{E4E0} Esa ruta ya existe. El enlace se crea en una ruta NUEVA.", "\u{E4E0} That path already exists. The link is created at a NEW path."));
        if let Some(free) = free_sibling(&path) {
            if ui.button(tr!("Usar {}", "Use {}", free.display())).clicked() {
                *link_path = free.display().to_string();
            }
        }
    });
}

/// `D:\x` -> `D:\x-enlace` (o `D:\x-enlace-2`, …) que no exista todavía.
fn free_sibling(path: &Path) -> Option<PathBuf> {
    let name = path.file_name()?.to_string_lossy().into_owned();
    let parent = path.parent()?;
    (1..100)
        .map(|i| match i {
            1 => parent.join(format!("{name}-enlace")),
            n => parent.join(format!("{name}-enlace-{n}")),
        })
        .find(|p| std::fs::symlink_metadata(p).is_err())
}
