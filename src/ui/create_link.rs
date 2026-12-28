use std::path::{Path, PathBuf};

use eframe::egui;

use super::manager::Freeing;
use super::move_link::{self, MoveState, ToLinks};
use super::guide::{self, Now};
use super::folder_list::{self, Aims, ListUi, Mark, Places, Row};
use super::move_visual::{self, name_of, Head, Trip};
use super::shortcuts::{drop_on, Side};
use super::taskbar::Progress;
use super::{help, motion, theme, green, red, yellow};
use egui_phosphor::regular as icon;
use crate::app::SharedJournal;
use crate::core::batch::{self, Item};
use crate::core::preflight::{self, SpaceForecast};
use crate::core::settings::{Settings, Shortcut};
use crate::core::volume::Disk;
use crate::core::i18n::t;
use crate::core::{self, count, detector, LinkKind};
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

    /// Lo último acabó bien y se pidió apagar la PC al terminar.
    pub fn take_off_due(&mut self) -> bool {
        self.move_state.take_off_due()
    }

    pub fn progress(&self) -> Option<Progress> {
        self.move_state.progress()
    }

    /// Hay una operación en curso que no debe interrumpirse.
    pub fn is_busy(&self) -> bool {
        self.move_state.is_running()
    }

    /// Algo cambió en el disco fuera de esta página: lo revisado ya no vale.
    pub fn check_again(&mut self) {
        self.move_state.check_again();
    }

    /// Al cambiar de idioma: quita los mensajes escritos en el anterior.
    pub fn forget_texts(&mut self) {
        self.move_state.forget_texts();
        self.link_only.failed = None;
        self.link_only.loose = None;
    }

    /// Carpetas soltadas sobre la ventana o llegadas del Explorador: se añaden a lo que se
    /// va a mover.
    pub fn add_folders(&mut self, paths: &[PathBuf]) {
        self.move_state.add_sources(paths);
    }

    /// Carpetas soltadas en «Mover», y en qué punto si es encima de una carpeta maestra.
    pub fn drop_folders(&mut self, paths: &[PathBuf], at: Option<eframe::egui::Pos2>) {
        self.move_state.drop_sources(paths, at);
    }

    /// La carpeta maestra que se ve en ese punto de «Mover».
    pub fn master_at(&self, at: eframe::egui::Pos2) -> Option<(eframe::egui::Rect, String)> {
        self.move_state.master_at(at)
    }

    /// Carpetas soltadas en «Solo enlazar»: se añaden a las que tendrán enlace.
    pub fn link_folders(&mut self, paths: &[PathBuf]) {
        self.link_only.add_targets(paths);
    }

    /// Dónde apuntar lo que falta por mover (y recuperar lo que quedó de la última vez).
    pub fn remember_in(&mut self, file: Option<PathBuf>) {
        self.move_state.remember_in(file);
    }

    /// Lo que cambiará el espacio de los discos, según la última revisión.
    pub fn forecast(&self) -> Vec<SpaceForecast> {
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

    /// Cómo va lo que se pidió liberar en «Listo». Devuelve si todavía se habla de eso.
    pub fn set_freeing(&mut self, freeing: Option<Freeing>) -> bool {
        self.move_state.set_freeing(freeing)
    }

    /// Los sitios recién usados, como atajos de «Hacia» hasta cerrar PathShift.
    pub fn temp_shortcuts(&mut self, own: &[Shortcut]) -> Vec<Shortcut> {
        self.move_state.temp_shortcuts(own)
    }

    pub fn set_temp_shortcuts(&mut self, temp: Vec<Shortcut>) {
        self.move_state.set_temp_shortcuts(temp);
    }

    /// Aplica el tipo de enlace por defecto (al abrir o al cambiarlo en Configuración).
    pub fn set_default_kind(&mut self, kind: LinkKind) {
        self.move_state.set_kind(kind);
    }
}

/// Página «Mover carpeta». Devuelve si se pidió algo de «Mis enlaces».
pub fn show_move(ui: &mut egui::Ui, st: &mut CreateLinkState, journal: Option<&SharedJournal>, cfg: &Settings, disks: &[Disk]) -> Option<ToLinks> {
    theme::middle(ui, "move", |ui| {
        let title = if st.move_state.many() { t("Mover carpetas", "Move folders") } else { t("Mover una carpeta", "Move a folder") };
        theme::header(ui, title, "", |_| {});
        move_link::show(ui, &mut st.move_state, journal, cfg, disks)
    })
}

/// Página «Solo enlazar».
pub fn show_link_only(ui: &mut egui::Ui, st: &mut CreateLinkState, cfg: &Settings, disks: &[Disk]) {
    theme::middle(ui, "link", |ui| {
        let title = if st.link_only.many() { t("Enlazar carpetas", "Link folders") } else { t("Enlazar una carpeta", "Link a folder") };
        theme::header(ui, title, "", |_| {});
        link_only(ui, &mut st.link_only, cfg, disks);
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
                .add_sized([BUTTON_W, theme::CONTROL_H], theme::button(t("Examinar", "Browse")))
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
    pick(title, near, |dialog| Some(vec![dialog.pick_folder()?])).pop()
}

/// Como `pick_folder`, y se pueden marcar varias.
pub(super) fn pick_folders(title: &str, near: &str) -> Vec<PathBuf> {
    pick(title, near, rfd::FileDialog::pick_folders)
}

fn pick(title: &str, near: &str, ask: impl FnOnce(rfd::FileDialog) -> Option<Vec<PathBuf>>) -> Vec<PathBuf> {
    let last = LAST_PICKED.lock().ok().and_then(|g| g.clone());
    let mut dialog = rfd::FileDialog::new().set_title(title);
    if let Some(dir) = start_dir(near, last) {
        dialog = dialog.set_directory(dir);
    }
    // Con dueña, el diálogo no se queda detrás de la ventana ni esta guarda clics.
    if let Some(owner) = Owner::current() {
        dialog = dialog.set_parent(&owner);
    }
    let picked = ask(dialog).unwrap_or_default();
    if let (Some(first), Ok(mut g)) = (picked.first(), LAST_PICKED.lock()) {
        *g = Some(first.clone());
    }
    picked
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

    #[test]
    fn several_folders_get_their_links_in_one_place() {
        let tmp = crate::core::safe_fs::test_util::TempDir::new();
        let dirs = [r"a\Fotos", r"b\Fotos", "Musica"].map(|n| tmp.path().join(n));
        dirs.iter().for_each(|d| std::fs::create_dir_all(d).unwrap());
        let mut st = LinkOnlyState::default();
        st.add_targets(&dirs[..1]);
        assert!(!st.many() && st.target_path == dirs[0].display().to_string());
        let place = tmp.path().join("Accesos");
        st.link_in(&place);
        st.add_targets(&dirs);
        assert_eq!((st.list.len(), &st.place), (3, &place.display().to_string()));
        assert_eq!(st.aims(), ["Fotos a", "Fotos b", "Musica"].map(|n| place.join(n)));
        // Al quitar hasta dejar una, vuelve la página de siempre con su enlace.
        st.list.truncate(1);
        st.settle();
        assert!(!st.many());
        assert_eq!(st.link_path, place.join("Fotos").display().to_string());
        // Sin decir dónde no hay nada que crear.
        let mut st = LinkOnlyState::default();
        st.add_targets(&dirs);
        assert!(st.aims().is_empty());
    }
}

/// Aviso si se eligió Symlink pero este proceso no puede crearlos.
pub(super) fn symlink_hint(ui: &mut egui::Ui, kind: LinkKind) {
    theme::unfold_still(ui, "symlink", kind == LinkKind::Symlink && !detector::can_create_symlinks(), |ui| {
        ui.colored_label(
            yellow(),
            t("\u{E4E0} Para usar Symlink activa el Modo de desarrollador (Configuración) o cierra \
             PathShift y ábrelo con clic derecho > «Ejecutar como administrador». \
             Junction funciona sin nada de eso.", "\u{E4E0} To use Symlink turn on Developer Mode (Settings) or close \
             PathShift and open it with right click > «Run as administrator». \
             Junction works without any of that."),
        );
    });
}

/// «nota.txt no es una carpeta», o cuántos si son varios.
pub(super) fn not_folders(paths: &[&PathBuf]) -> Option<String> {
    let name = |p: &PathBuf| p.file_name().map_or_else(|| p.display().to_string(), |n| n.to_string_lossy().into_owned());
    match paths {
        [] => None,
        [one] => Some(tr!("{} no es una carpeta", "{} is not a folder", name(one))),
        [first, rest @ ..] => Some(tr!("{} y {} más no son carpetas", "{} and {} more are not folders", name(first), rest.len())),
    }
}

/// Lo que no se añadió por no ser una carpeta.
fn loose_line(ui: &mut egui::Ui, st: &LinkOnlyState) {
    if let Some(title) = &st.loose {
        guide::line(ui, (yellow(), icon::WARNING), title, t("Aquí se enlazan carpetas enteras.", "Whole folders are linked here."));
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
    /// Lo que se añadió sin ser carpeta.
    loose: Option<String>,
    /// Último enlace creado: su ruta "ya existe", pero no hay que avisar por eso.
    created_link: Option<PathBuf>,
    /// Con dos carpetas o más: la lista y dónde se crean los enlaces.
    list: Vec<Item>,
    place: String,
    list_ui: ListUi,
    aims: Aims,
    /// Cómo acabó cada una de la lista (vacío: todavía nada).
    ends: Vec<Result<(), String>>,
}

impl LinkOnlyState {
    fn many(&self) -> bool {
        !self.list.is_empty()
    }

    /// Añade carpetas reales. Con dos o más se forma la lista.
    fn add_targets(&mut self, paths: &[PathBuf]) {
        if self.just_created() || !self.ends.is_empty() {
            *self = Self { kind: self.kind, ..Default::default() };
        }
        self.failed = None;
        self.loose = not_folders(&paths.iter().filter(|p| !p.is_dir()).collect::<Vec<_>>());
        let many = self.many();
        let mut all = std::mem::take(&mut self.list);
        let typed = PathBuf::from(preflight::clean_path(&self.target_path));
        for dir in std::iter::once(&typed).chain(paths).filter(|p| p.is_dir()) {
            batch::add(&mut all, dir);
        }
        if all.len() < 2 {
            if let Some(one) = all.first() {
                self.target_path = one.source.display().to_string();
            }
            return;
        }
        if !many {
            let link = Path::new(preflight::clean_path(&self.link_path));
            self.place = link.parent().filter(|_| !self.target_path.trim().is_empty()).unwrap_or(link).display().to_string();
        }
        self.target_path.clear();
        self.link_path.clear();
        self.list = all;
    }

    /// Si en la lista solo queda una, vuelve la página de una carpeta.
    fn settle(&mut self) {
        if self.list.len() > 1 {
            return;
        }
        if let Some(one) = self.list.first() {
            self.target_path = one.source.display().to_string();
            let root = one.folder.clone().unwrap_or_else(|| preflight::clean_path(&self.place).into());
            if !root.as_os_str().is_empty() {
                self.link_path = batch::targets(&self.list, &root)[0].display().to_string();
            }
        }
        self.list.clear();
        self.place.clear();
    }

    /// «+ Agregar» o un atajo: elige en el buscador de Windows, donde se pueden marcar varias.
    fn pick_more(&mut self, near: &str) {
        let picked = pick_folders(t("Carpetas reales (puedes marcar varias)", "Real folders (you can select several)"), near);
        if !picked.is_empty() {
            self.add_targets(&picked);
        }
    }

    /// Dónde irá el enlace de cada una. Vacío si falta decirlo.
    fn aims(&mut self) -> Vec<PathBuf> {
        let place = preflight::clean_path(&self.place);
        if place.is_empty() && self.list.iter().any(|i| i.folder.is_none()) {
            return Vec::new();
        }
        self.aims.update(&self.list, place).to_vec()
    }

    /// Elige la carpeta padre del enlace y le añade el nombre de la carpeta real.
    fn pick_link(&mut self) {
        let near = if self.many() { &self.place } else { &self.link_path };
        if let Some(parent) = pick_folder(t("Carpeta donde se creará el enlace", "Folder where the link will be created"), near) {
            self.link_in(&parent);
        }
    }

    fn link_in(&mut self, parent: &Path) {
        if self.many() {
            self.place = parent.display().to_string();
            return;
        }
        let name = Path::new(self.target_path.trim())
            .file_name()
            .map(PathBuf::from)
            .unwrap_or_default();
        self.link_path = parent.join(name).display().to_string();
    }

    /// «Examinar»: cambia la carpeta en vez de añadir.
    fn pick_target(&mut self) {
        let picked = pick_folders(t("Carpeta real (puedes marcar varias)", "Real folder (you can select several)"), &self.target_path);
        match &picked[..] {
            [] => {}
            [one] => self.target_path = one.display().to_string(),
            _ => {
                self.target_path.clear();
                self.add_targets(&picked);
            }
        }
    }

    /// «Desde» dice dónde poner el enlace; en «Hacia» se eligen carpetas reales.
    fn use_shortcut(&mut self, side: Side, path: &Path) {
        self.failed = None;
        match side {
            Side::From => self.link_in(path),
            Side::To => self.pick_more(&path.display().to_string()),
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
    /// Con las que no se pudieron.
    Retry,
    Again,
}

fn link_only(ui: &mut egui::Ui, st: &mut LinkOnlyState, cfg: &Settings, disks: &[Disk]) {
    if st.many() {
        return link_many(ui, st, cfg, disks);
    }
    let (_, action) = guide::show(ui, st, link_only_boxes, |st, ()| link_only_now(st), |ui, st, ()| link_only_body(ui, st));
    match action {
        Some(LinkAction::Create) => create(st),
        Some(LinkAction::Again) => *st = LinkOnlyState { kind: st.kind, ..Default::default() },
        Some(LinkAction::Retry) | None => {}
    }
}

/// La página con una lista: dónde se crean los enlaces > a qué carpetas llevan.
fn link_many(ui: &mut egui::Ui, st: &mut LinkOnlyState, cfg: &Settings, disks: &[Disk]) {
    let (links, action) = guide::show(ui, st, |ui, st| link_many_boxes(ui, st, cfg, disks), |st, links| link_many_now(st, links), |ui, st, links| link_many_body(ui, st, links));
    match action {
        Some(LinkAction::Create) => {
            let make = |(item, link): (&Item, &PathBuf)| core::create_link(st.kind, link, &item.source).map_err(|e| e.to_string());
            st.ends = st.list.iter().zip(&links).map(make).collect();
        }
        Some(LinkAction::Again) => *st = LinkOnlyState { kind: st.kind, ..Default::default() },
        Some(LinkAction::Retry) => {
            let ends = std::mem::take(&mut st.ends);
            let mut failed = ends.iter().map(Result::is_err);
            st.list.retain(|_| failed.next().unwrap_or(true));
            st.settle();
        }
        None => {}
    }
}

fn link_many_boxes(ui: &mut egui::Ui, st: &mut LinkOnlyState, cfg: &Settings, disks: &[Disk]) -> Vec<PathBuf> {
    let place = PathBuf::from(preflight::clean_path(&st.place));
    let aims = st.aims();
    let mark = |n: usize| match st.ends.get(n) {
        Some(Ok(())) => Mark::Done(t("Enlace creado", "Link created")),
        Some(Err(why)) => Mark::Failed(why.clone()),
        None => Mark::Ready,
    };
    let rows: Vec<Row> = (0..st.list.len()).map(|n| Row { size: None, mark: mark(n) }).collect();
    let finished = !st.ends.is_empty();
    let trip = if finished && st.ends.iter().all(Result::is_ok) { Trip::Done } else { Trip::Idle };
    let places = Places { shortcuts: &cfg.shortcuts_from, temp: &[], disks, grid: cfg.interface.shortcuts_grid, common: &place, space: false, known: None };
    let (mut browse, mut add) = (false, false);
    let (list, list_ui, typed) = (&mut st.list, &mut st.list_ui, &mut st.place);
    let (top, bottom) = move_visual::pair(
        ui,
        trip,
        |ui| {
            let detail = t("Cada uno con el nombre de su carpeta", "Each with the name of its folder");
            Head { role: t("Los enlaces estarán en", "The links will be in"), side: "", glyph: icon::LINK, name: name_of(&place), empty: t("Elige dónde", "Choose where"), detail, add: false }.show(ui);
            browse = ui.add_enabled_ui(!finished, |ui| move_visual::path_field(ui, typed, r"C:\Users\X\Juegos")).inner;
        },
        |ui| {
            let name = Some(count(list.len() as u64, t("carpeta", "folder"), t("carpetas", "folders")));
            let detail = t("Se quedan en su sitio", "They stay where they are");
            add = Head { role: t("Apuntan a", "Point to"), side: "", glyph: icon::FOLDERS, name, empty: "", detail, add: true }.show(ui);
            motion::swap(ui, "to", 2, |ui| folder_list::show(ui, list_ui, list, &aims, &rows, &places, !finished));
        },
    );
    if browse {
        st.pick_link();
    }
    if add {
        let near = st.list.last().map_or_else(String::new, |i| i.source.display().to_string());
        st.pick_more(&near);
    }
    for (rect, side) in [(top, Side::From), (bottom, Side::To)] {
        if let Some(path) = drop_on(ui, rect, side) {
            st.use_shortcut(side, &path);
        }
    }
    st.settle();
    ui.add_space(theme::GAP);
    move_visual::kind_card(ui, &mut st.kind, |k| k == LinkKind::Symlink);
    symlink_hint(ui, st.kind);
    aims
}

/// «3 enlaces creados», «1 enlace nuevo»…
fn links(n: usize, one: &str, many: &str) -> String {
    if n == 1 { format!("1 {one}") } else { format!("{n} {many}") }
}

fn link_many_now(st: &LinkOnlyState, aims: &[PathBuf]) -> Now<LinkAction> {
    let button = |text: &'static str, action, enabled| vec![guide::Button { text: text.into(), action, primary: true, enabled, tip: "" }];
    let failed = st.ends.iter().filter(|e| e.is_err()).count();
    if !st.ends.is_empty() {
        let made = links(st.ends.len() - failed, t("enlace creado", "link created"), t("enlaces creados", "links created"));
        if failed > 0 {
            let short = (made, links(failed, t("sin crear", "not created"), t("sin crear", "not created")));
            return Now { title: t("Terminó, con avisos", "Finished, with notices"), short, important: true, buttons: button(t("Seguir con las que faltan", "Continue with the rest"), LinkAction::Retry, true) };
        }
        let short = (made, t("No se movió ningún dato", "No data was moved").to_owned());
        return Now { title: t("Listo", "Done"), short, important: false, buttons: button(t("Crear otros enlaces", "Create other links"), LinkAction::Again, true) };
    }
    let buttons = button(t("Crear enlaces", "Create links"), LinkAction::Create, !aims.is_empty());
    let (title, short) = if aims.is_empty() {
        (t("Qué sigue", "What is next"), (t("Elige dónde estarán los enlaces", "Choose where the links will be").to_owned(), String::new()))
    } else {
        (t("Así quedará", "How it will be"), (links(aims.len(), t("enlace nuevo", "new link"), t("enlaces nuevos", "new links")), t("No mueve nada", "Nothing is moved").to_owned()))
    };
    Now { title, short, important: false, buttons }
}

fn link_many_body(ui: &mut egui::Ui, st: &LinkOnlyState, aims: &[PathBuf]) {
    let c = theme::colors();
    let failed = st.ends.iter().filter(|e| e.is_err()).count();
    let made = st.ends.len() - failed;
    if made > 0 {
        let text = links(made, t("enlace creado", "link created"), t("enlaces creados", "links created"));
        guide::line(ui, (green(), icon::CHECK_CIRCLE), &text, t("No se movió ningún dato.", "No data was moved."));
    }
    if failed > 0 {
        let text = links(failed, t("sin crear", "not created"), t("sin crear", "not created"));
        guide::line(ui, (red(), icon::WARNING_CIRCLE), &text, t("En la lista dice por qué.", "The list says why."));
        help::why_all(ui, st.ends.iter().filter_map(|e| e.as_ref().err()).map(String::as_str));
    }
    if !st.ends.is_empty() {
        return;
    }
    loose_line(ui, st);
    if aims.is_empty() {
        guide::line(ui, (c.accent_hover, icon::LINK), t("Elige dónde estarán los enlaces", "Choose where the links will be"), "");
    } else {
        let text = links(aims.len(), t("enlace nuevo", "new link"), t("enlaces nuevos", "new links"));
        guide::line(ui, (c.accent_hover, icon::LINK), &text, t("Pulsa una carpeta para cambiar dónde va su enlace y su nombre.", "Press a folder to change where its link goes and its name."));
    }
    theme::help(ui, t("No mueve nada: solo crea accesos en otra ruta.", "Nothing is moved: it only creates ways in from another path."));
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
    let (mut pick_link, mut pick_target, mut add) = (false, false, false);
    let (top, bottom) = move_visual::pair(
        ui,
        trip,
        |ui| {
            let detail = inside(&link, t("Una ruta que aún no exista", "A path that does not exist yet"));
            Head { role: t("El enlace estará en", "The link will be at"), side: "", glyph: icon::LINK, name: name_of(&link), empty: t("Elige dónde", "Choose where"), detail: &detail, add: false }.show(ui);
            pick_link = move_visual::path_field(ui, &mut st.link_path, r"C:\Users\X\Juegos\MiJuego");
            // Mientras se cierra sigue hablando de la ruta que ya existía.
            let id = ui.id().with("taken");
            if taken {
                ui.data_mut(|d| d.insert_temp(id, st.link_path.clone()));
            }
            let mut path = ui.data(|d| d.get_temp::<String>(id)).unwrap_or_default();
            theme::unfold_still(ui, "taken", taken, |ui| link_path_hint(ui, &mut path));
            if taken {
                st.link_path = path;
            }
        },
        |ui| {
            let detail = inside(&target, t("Una carpeta que ya tengas", "A folder you already have"));
            add = Head { role: t("Apunta a", "Points to"), side: "", glyph: icon::FOLDER, name: name_of(&target), empty: t("Elige la carpeta", "Choose the folder"), detail: &detail, add: true }.show(ui);
            pick_target = motion::swap(ui, "to", 1, |ui| move_visual::path_field(ui, &mut st.target_path, r"D:\Juegos\MiJuego"));
        },
    );
    if pick_link {
        st.pick_link();
    }
    if pick_target {
        st.pick_target();
    }
    if add {
        st.pick_more(&st.target_path.clone());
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
    let button = |text: &'static str, action, enabled| vec![guide::Button { text: text.into(), action, primary: true, enabled, tip: "" }];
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
    loose_line(ui, st);
    let [link, target] = st.filled();
    if let Some(why) = st.failure() {
        guide::line(ui, (red(), icon::WARNING_CIRCLE), why, "");
        help::why(ui, why);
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
            if ui.add(theme::button(tr!("Usar {}", "Use {}", free.display()))).clicked() {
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
