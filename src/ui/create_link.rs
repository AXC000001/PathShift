use std::path::{Path, PathBuf};

use eframe::egui;

use super::move_link::{self, MoveState};
use super::guide::{self, Now};
use super::move_visual::{self, Trip};
use super::shortcuts::{drop_on, Side};
use super::taskbar::Progress;
use super::{theme, green, red, yellow};
use egui_phosphor::regular as icon;
use crate::app::SharedJournal;
use crate::core::preflight::SpaceForecast;
use crate::core::settings::{Settings, Shortcut};
use crate::core::volume::Disk;
use crate::core::i18n::t;
use crate::core::{self, detector, LinkKind};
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
        self.link_only.failed = None;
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

/// Página «Mover carpeta». `true`: se pidió ver «Mis enlaces».
pub fn show_move(ui: &mut egui::Ui, st: &mut CreateLinkState, journal: Option<&SharedJournal>, cfg: &Settings, disks: &[Disk]) -> bool {
    theme::middle(ui, "move", |ui| {
        theme::header(ui, t("Mover una carpeta", "Move a folder"), "", |_| {});
        move_link::show(ui, &mut st.move_state, journal, cfg, disks)
    })
}

/// Página «Solo enlazar».
pub fn show_link_only(ui: &mut egui::Ui, st: &mut CreateLinkState) {
    theme::middle(ui, "link", |ui| {
        theme::header(ui, t("Solo enlazar", "Link only"), "", |_| {});
        link_only(ui, &mut st.link_only);
    });
}

// ---------- Widgets compartidos ----------

/// Ancho de las etiquetas de la izquierda (rutas, tipo de enlace), para que todo quede alineado.
const LABEL_W: f32 = 136.0;

/// Etiqueta de la columna izquierda, alineada a la izquierda y centrada en alto.
pub(super) fn label_cell(ui: &mut egui::Ui, text: &str) -> egui::Response {
    ui.allocate_ui_with_layout(
        egui::vec2(LABEL_W, theme::CONTROL_H),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.set_min_size(egui::vec2(LABEL_W, theme::CONTROL_H));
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
    /// Por qué no se pudo crear, y con qué enlace y carpeta se intentó.
    failed: Option<(String, [String; 2])>,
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
        self.failed = None;
        match side {
            Side::From => self.link_in(path),
            Side::To => self.pick_target(&path.display().to_string()),
        }
    }

    /// Si ya están escritos el enlace y la carpeta.
    fn filled(&self) -> [bool; 2] {
        [&self.link_path, &self.target_path].map(|p| !p.trim().is_empty())
    }

    /// Donde iría el enlace ya hay algo.
    fn taken(&self) -> bool {
        let path = Path::new(self.link_path.trim());
        !path.as_os_str().is_empty() && !self.just_created() && std::fs::symlink_metadata(path).is_ok()
    }

    /// Por qué falló, mientras no se cambie nada.
    fn failure(&self) -> Option<&str> {
        self.failed.as_ref().filter(|f| f.1[0] == self.link_path && f.1[1] == self.target_path).map(|f| f.0.as_str())
    }

    /// El enlace que se ve en los campos es el que se acaba de crear.
    fn just_created(&self) -> bool {
        self.created_link.as_deref().is_some_and(|p| p == Path::new(self.link_path.trim()))
    }
}

#[derive(Clone, Copy)]
enum LinkAction {
    Create,
    Again,
}

fn link_only(ui: &mut egui::Ui, st: &mut LinkOnlyState) {
    let (_, action) = guide::show(ui, st, link_only_boxes, |st, ()| link_only_now(st), |ui, st, ()| link_only_body(ui, st));
    match action {
        Some(LinkAction::Create) => create(st),
        Some(LinkAction::Again) => *st = LinkOnlyState { kind: st.kind, ..Default::default() },
        None => {}
    }
}

/// Dónde estará el enlace > a qué carpeta lleva.
fn link_only_boxes(ui: &mut egui::Ui, st: &mut LinkOnlyState) {
    let (link, target) = (PathBuf::from(st.link_path.trim()), PathBuf::from(st.target_path.trim()));
    let taken = st.taken();
    let trip = if st.just_created() { Trip::Done } else { Trip::Idle };
    let inside = |p: &Path, empty: &str| match p.parent().filter(|_| p.file_name().is_some()) {
        Some(parent) => tr!("Dentro de {}", "Inside {}", parent.display()),
        None => empty.to_owned(),
    };
    let (mut pick_link, mut pick_target) = (false, false);
    let (top, bottom) = move_visual::pair(
        ui,
        trip,
        |ui| {
            let detail = inside(&link, t("Una ruta que aún no exista", "A path that does not exist yet"));
            move_visual::title(ui, (t("El enlace estará en", "The link will be at"), ""), icon::LINK, &link, t("Elige dónde", "Choose where"), &detail);
            pick_link = move_visual::path_field(ui, &mut st.link_path, r"C:\Users\X\Juegos\MiJuego");
            if taken {
                link_path_hint(ui, &mut st.link_path);
            }
        },
        |ui| {
            let detail = inside(&target, t("Una carpeta que ya tengas", "A folder you already have"));
            move_visual::title(ui, (t("Apunta a", "Points to"), ""), icon::FOLDER, &target, t("Elige la carpeta", "Choose the folder"), &detail);
            pick_target = move_visual::path_field(ui, &mut st.target_path, r"D:\Juegos\MiJuego");
        },
    );
    if pick_link {
        st.pick_link();
    }
    if pick_target {
        st.pick_target(&st.target_path.clone());
    }
    for (rect, side) in [(top, Side::From), (bottom, Side::To)] {
        if let Some(path) = drop_on(ui, rect, side) {
            st.use_shortcut(side, &path);
        }
    }
    ui.add_space(theme::GAP);
    move_visual::kind_card(ui, &mut st.kind, |k| k == LinkKind::Symlink);
    symlink_hint(ui, st.kind);
}

/// Nombre de una carpeta (o su ruta, si es un disco).
fn short_name(path: &str) -> String {
    Shortcut::new(path.trim().into()).name
}

fn link_only_now(st: &LinkOnlyState) -> Now<LinkAction> {
    let button = |text, action, enabled| vec![guide::Button { text, action, primary: true, enabled, tip: "" }];
    if st.just_created() {
        let short = (t("Enlace creado", "Link created").to_owned(), t("No se movió ningún dato", "No data was moved").to_owned());
        let buttons = button(t("Crear otro enlace", "Create another link"), LinkAction::Again, true);
        return Now { title: t("Listo", "Done"), short, important: false, buttons };
    }
    let [link, target] = st.filled();
    let ready = link && target && !st.taken();
    let buttons = button(t("Crear enlace", "Create link"), LinkAction::Create, ready);
    if let Some(why) = st.failure() {
        let short = (t("No se creó el enlace", "The link was not created").to_owned(), why.to_owned());
        return Now { title: t("No se creó el enlace", "The link was not created"), short, important: true, buttons };
    }
    let (title, short) = if st.taken() {
        (t("Hay algo que resolver", "Something to fix"), (t("Esa ruta ya existe", "That path already exists").to_owned(), t("El enlace necesita una ruta nueva", "The link needs a new path").to_owned()))
    } else if ready {
        let name = short_name(&st.link_path);
        (t("Así quedará", "How it will be"), (tr!("{name} será un enlace nuevo", "{name} will be a new link"), t("No mueve nada", "Nothing is moved").to_owned()))
    } else if link {
        (t("Qué sigue", "What is next"), (t("Elige la carpeta a la que apunta", "Choose the folder it points to").to_owned(), t("Paso 2 de 3", "Step 2 of 3").to_owned()))
    } else {
        (t("Qué sigue", "What is next"), (t("Elige dónde estará el enlace", "Choose where the link will be").to_owned(), t("Paso 1 de 3", "Step 1 of 3").to_owned()))
    };
    Now { title, short, important: false, buttons }
}

fn link_only_body(ui: &mut egui::Ui, st: &LinkOnlyState) {
    let c = theme::colors();
    if st.just_created() {
        let detail = tr!("{} lleva a {}. No se movió ningún dato.", "{} leads to {}. No data was moved.", st.link_path.trim(), st.target_path.trim());
        return guide::line(ui, (green(), icon::CHECK_CIRCLE), t("Enlace creado", "Link created"), &detail);
    }
    let [link, target] = st.filled();
    if let Some(why) = st.failure() {
        guide::line(ui, (red(), icon::WARNING_CIRCLE), why, "");
    } else if st.taken() {
        guide::line(
            ui,
            (yellow(), icon::WARNING),
            t("Esa ruta ya existe", "That path already exists"),
            t("El enlace necesita una ruta nueva. Cámbiala o usa la que se propone.", "The link needs a new path. Change it or use the suggested one."),
        );
    } else if link && target {
        guide::line(ui, (c.accent_hover, icon::LINK), &short_name(&st.link_path), t("Será un enlace nuevo", "It will be a new link"));
        guide::line(ui, (c.accent_hover, icon::ARROW_DOWN), t("Al abrirlo entras en", "Opening it takes you to"), "");
        guide::line(ui, (c.teal, icon::FOLDER), &short_name(&st.target_path), st.target_path.trim());
    } else {
        let names = [
            t("Elige dónde estará el enlace", "Choose where the link will be"),
            t("Elige la carpeta a la que apunta", "Choose the folder it points to"),
            t("Pulsa «Crear enlace»", "Press «Create link»"),
        ];
        guide::steps(ui, names, [link, target]);
    }
    theme::help(ui, t("No mueve nada: solo crea un acceso en otra ruta.", "Nothing is moved: it only creates a way in from another path."));
}

fn create(st: &mut LinkOnlyState) {
    let link = PathBuf::from(st.link_path.trim());
    let target = PathBuf::from(st.target_path.trim());
    match core::create_link(st.kind, &link, &target) {
        Ok(()) => (st.created_link, st.failed) = (Some(link), None),
        Err(e) => st.failed = Some((e.to_string(), [st.link_path.clone(), st.target_path.clone()])),
    }
}

/// La ruta del enlace ya existe: lo avisa al momento y ofrece un nombre libre.
fn link_path_hint(ui: &mut egui::Ui, link_path: &mut String) {
    let path = PathBuf::from(link_path.trim());
    ui.horizontal_wrapped(|ui| {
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
