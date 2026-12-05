use std::path::{Path, PathBuf};

use eframe::egui;

use super::move_link::{self, MoveState};
use super::{theme, GREEN, RED, YELLOW};
use crate::app::SharedJournal;
use crate::core::settings::Settings;
use crate::core::i18n::t;
use crate::core::{self, detector, LinkError, LinkKind};
use crate::tr;

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Mode {
    #[default]
    MoveAndLink,
    LinkOnly,
}

#[derive(Default)]
pub struct CreateLinkState {
    mode: Mode,
    move_state: MoveState,
    link_only: LinkOnlyState,
}

impl CreateLinkState {
    /// Hay una operación en curso que no debe interrumpirse.
    pub fn is_busy(&self) -> bool {
        self.move_state.is_running()
    }

    /// Al cambiar de idioma: quita los mensajes escritos en el anterior.
    pub fn forget_texts(&mut self) {
        self.move_state.forget_texts();
        self.link_only.status = None;
    }

    /// Carpeta soltada sobre la ventana: abre «Mover y enlazar» con ella como origen.
    pub fn drop_folder(&mut self, path: &Path) {
        if !self.is_busy() {
            self.mode = Mode::MoveAndLink;
            self.move_state.drop_source(path);
        }
    }

    /// Aplica el tipo de enlace por defecto (al abrir o al cambiarlo en Configuración).
    pub fn set_default_kind(&mut self, kind: LinkKind) {
        self.move_state.set_kind(kind);
    }
}

pub fn show(
    ui: &mut egui::Ui,
    st: &mut CreateLinkState,
    journal: Option<&SharedJournal>,
    cfg: &Settings,
) {
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(t("Crear enlace", "Create link")).size(theme::SIZE_TITLE).strong().color(theme::TEXT));
        ui.add_space(12.0);
        // Con una copia en curso no se cambia de modo (la operación sigue en el otro).
        let free = !st.is_busy();
        let resp = theme::segmented(
            ui,
            &mut st.mode,
            &[
                (Mode::MoveAndLink, t("📦 Mover y enlazar", "📦 Move and link")),
                (Mode::LinkOnly, t("🔗 Solo enlazar", "🔗 Link only")),
            ],
            |_| free,
        );
        resp[0].clone().on_hover_text(t("Mueve una carpeta a otro disco y deja un enlace en su lugar.", "Moves a folder to another drive and leaves a link in its place."));
        resp[1].clone().on_hover_text(t("Crea un enlace hacia una carpeta que ya existe. No mueve nada.", "Creates a link to a folder that already exists. Nothing is moved."));
    });
    ui.add_space(4.0);
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| match st.mode {
            Mode::MoveAndLink => move_link::show(ui, &mut st.move_state, journal, cfg),
            Mode::LinkOnly => show_link_only(ui, &mut st.link_only),
        });
}

// ---------- Widgets compartidos ----------

/// Ancho de las etiquetas de la izquierda (rutas, tipo de enlace), para que todo quede alineado.
const LABEL_W: f32 = 160.0;

/// Etiqueta de la columna izquierda, alineada a la izquierda y centrada en alto.
fn label_cell(ui: &mut egui::Ui, text: &str) -> egui::Response {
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
    const BUTTON_W: f32 = 120.0;
    ui.horizontal(|ui| {
        label_cell(ui, label).on_hover_text(help);
        // De derecha a izquierda: el botón primero y el campo llena lo que queda, así
        // todos los «Examinar» quedan alineados.
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let browse = ui
                .add_sized([BUTTON_W, theme::CONTROL_H], egui::Button::new(t("📂 Examinar…", "📂 Browse…")))
                .clicked();
            let field_w = ui.available_width().max(150.0);
            ui.add_sized(
                [field_w, theme::CONTROL_H],
                egui::TextEdit::singleline(value)
                .hint_text(hint)
                .vertical_align(egui::Align::Center)
                .margin(egui::vec2(8.0, 4.0)),
            );
            browse
        })
        .inner
    })
    .inner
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
    let picked = dialog.pick_folder()?;
    if let Ok(mut g) = LAST_PICKED.lock() {
        *g = Some(picked.clone());
    }
    Some(picked)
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
    ui.horizontal(|ui| {
        label_cell(ui, t("Tipo de enlace:", "Link type:"));
        let options: Vec<(LinkKind, &str)> = LinkKind::ALL.iter().map(|k| (*k, k.label())).collect();
        let resps = theme::segmented(ui, kind, &options, &enabled);
        for (k, resp) in LinkKind::ALL.iter().zip(resps) {
            resp.on_hover_text(k.tooltip())
                .on_disabled_hover_text(tr!("{}\n\n(Próximamente)", "{}\n\n(Coming soon)", k.tooltip()));
        }
    });
    symlink_hint(ui, *kind);
}

/// Aviso si se eligió Symlink pero este proceso no puede crearlos.
pub(super) fn symlink_hint(ui: &mut egui::Ui, kind: LinkKind) {
    if kind == LinkKind::Symlink && !detector::can_create_symlinks() {
        ui.colored_label(
            YELLOW,
            t("⚠ Para usar Symlink activa el Modo de desarrollador (Configuración) o cierra \
             PathShift y ábrelo con clic derecho > «Ejecutar como administrador». \
             Junction funciona sin nada de eso.", "⚠ To use Symlink turn on Developer Mode (Settings) or close \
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

fn show_link_only(ui: &mut egui::Ui, st: &mut LinkOnlyState) {
    theme::help(ui, t("Crea un enlace en una ruta nueva que apunta a una carpeta que ya existe. No mueve nada.", "Creates a link at a new path that points to a folder that already exists. Nothing is moved."));
    ui.add_space(theme::GAP);
    theme::card(ui, None, |ui| link_only_fields(ui, st));
    link_only_actions(ui, st);
}

/// Rutas y tipo de enlace de «Solo enlazar».
fn link_only_fields(ui: &mut egui::Ui, st: &mut LinkOnlyState) {
    if path_row(
        ui,
        t("Enlace nuevo:", "New link:"),
        t("Ruta donde aparecerá el enlace. No debe existir todavía.\n\
         «Examinar» elige la carpeta padre y usa el nombre de la carpeta real.", "Path where the link will appear. It must not exist yet.\n\
         «Browse» picks the parent folder and uses the real folder's name."),
        &mut st.link_path,
        r"C:\Users\X\Juegos\MiJuego",
    ) {
        if let Some(parent) = pick_folder(t("Carpeta donde se creará el enlace", "Folder where the link will be created"), &st.link_path) {
            let name = Path::new(st.target_path.trim())
                .file_name()
                .map(PathBuf::from)
                .unwrap_or_default();
            st.link_path = parent.join(name).display().to_string();
        }
    }
    let just_created = st
        .created_link
        .as_deref()
        .is_some_and(|p| p == Path::new(st.link_path.trim()));
    if !just_created {
        link_path_hint(ui, &mut st.link_path);
    }

    ui.add_space(6.0);
    if path_row(
        ui,
        t("Carpeta real:", "Real folder:"),
        t("Carpeta existente a la que apuntará el enlace.", "Existing folder the link will point to."),
        &mut st.target_path,
        r"D:\Juegos\MiJuego",
    ) {
        if let Some(p) = pick_folder(t("Carpeta real (existente)", "Real folder (existing)"), &st.target_path) {
            st.target_path = p.display().to_string();
        }
    }

    ui.add_space(12.0);
    kind_selector(ui, &mut st.kind, |k| k == LinkKind::Symlink);
}

/// Botón «Crear enlace» y su resultado.
fn link_only_actions(ui: &mut egui::Ui, st: &mut LinkOnlyState) {
    ui.add_space(theme::GAP);
    let ready = !st.link_path.trim().is_empty() && !st.target_path.trim().is_empty();
    let clicked = ui
        .with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add_enabled(ready, theme::primary(t("🔗 Crear enlace", "🔗 Create link"))).clicked()
        })
        .inner;
    if clicked {
        let link = PathBuf::from(st.link_path.trim());
        let target = PathBuf::from(st.target_path.trim());
        st.status = Some(match core::create_link(st.kind, &link, &target) {
            Ok(()) => {
                let msg = tr!(
                    "✅ Enlace creado: {}  ->  {}", "✅ Link created: {}  ->  {}",
                    link.display(),
                    target.display()
                );
                st.created_link = Some(link);
                (GREEN, msg)
            }
            Err(e @ LinkError::PrivilegeNotHeld) => (YELLOW, format!("⚠ {e}")),
            Err(e) => (RED, format!("❌ Error: {e}")),
        });
    }

    if let Some((color, text)) = &st.status {
        ui.add_space(theme::GAP);
        theme::status(ui, *color, text);
    }
}

/// Si la ruta del enlace ya existe, lo avisa al momento y ofrece un nombre libre.
fn link_path_hint(ui: &mut egui::Ui, link_path: &mut String) {
    let path = PathBuf::from(link_path.trim());
    if path.as_os_str().is_empty() || std::fs::symlink_metadata(&path).is_err() {
        return;
    }
    ui.horizontal(|ui| {
        ui.add_space(LABEL_W + ui.spacing().item_spacing.x);
        ui.colored_label(YELLOW, t("⚠ Esa ruta ya existe. El enlace se crea en una ruta NUEVA.", "⚠ That path already exists. The link is created at a NEW path."));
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
