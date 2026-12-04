use std::path::{Path, PathBuf};

use eframe::egui;

use super::move_link::{self, MoveState};
use super::{GREEN, RED, YELLOW};
use crate::app::SharedJournal;
use crate::core::settings::Settings;
use crate::core::{self, LinkError, LinkKind};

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
}

pub fn show(
    ui: &mut egui::Ui,
    st: &mut CreateLinkState,
    journal: Option<&SharedJournal>,
    cfg: &Settings,
) {
    ui.heading("Crear enlace");
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.selectable_value(&mut st.mode, Mode::MoveAndLink, "📦 Mover y enlazar")
            .on_hover_text("Mueve una carpeta a otro disco y deja un enlace en su lugar.");
        ui.selectable_value(&mut st.mode, Mode::LinkOnly, "🔗 Solo enlazar")
            .on_hover_text("Crea un enlace hacia una carpeta que ya existe. No mueve nada.");
    });
    ui.separator();
    ui.add_space(4.0);
    match st.mode {
        Mode::MoveAndLink => move_link::show(ui, &mut st.move_state, journal, cfg),
        Mode::LinkOnly => show_link_only(ui, &mut st.link_only),
    }
}

// ---------- Widgets compartidos ----------

/// Fila «etiqueta | campo que ocupa el ancho disponible | Examinar».
/// Devuelve `true` si se pulsó «Examinar».
pub(super) fn path_row(
    ui: &mut egui::Ui,
    label: &str,
    help: &str,
    value: &mut String,
    hint: &str,
) -> bool {
    const LABEL_W: f32 = 170.0;
    const BUTTON_W: f32 = 110.0;
    ui.horizontal(|ui| {
        ui.add_sized([LABEL_W, 22.0], egui::Label::new(label))
            .on_hover_text(help);
        let field_w = (ui.available_width() - BUTTON_W - ui.spacing().item_spacing.x).max(150.0);
        ui.add_sized(
            [field_w, 22.0],
            egui::TextEdit::singleline(value).hint_text(hint),
        );
        ui.add_sized([BUTTON_W, 22.0], egui::Button::new("📂 Examinar…"))
            .clicked()
    })
    .inner
}

/// Selector de tipo de enlace; `enabled` decide qué tipos se pueden elegir.
pub(super) fn kind_selector(
    ui: &mut egui::Ui,
    kind: &mut LinkKind,
    enabled: impl Fn(LinkKind) -> bool,
) {
    ui.horizontal(|ui| {
        ui.label("Tipo de enlace:");
        for k in LinkKind::ALL {
            let resp = ui
                .add_enabled(enabled(k), egui::SelectableLabel::new(*kind == k, k.label()))
                .on_hover_text(k.tooltip())
                .on_disabled_hover_text(format!("{}\n\n(Próximamente)", k.tooltip()));
            if resp.clicked() {
                *kind = k;
            }
        }
    });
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
    ui.weak("Crea un enlace en una ruta nueva que apunta a una carpeta que ya existe. No mueve nada.");
    ui.add_space(12.0);

    if path_row(
        ui,
        "Enlace nuevo:",
        "Ruta donde aparecerá el enlace. No debe existir todavía.\n\
         «Examinar» elige la carpeta padre y usa el nombre de la carpeta real.",
        &mut st.link_path,
        r"A:\x-enlace",
    ) {
        if let Some(parent) = rfd::FileDialog::new()
            .set_title("Carpeta donde se creará el enlace")
            .pick_folder()
        {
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
        "Carpeta real:",
        "Carpeta existente a la que apuntará el enlace.",
        &mut st.target_path,
        r"A:\a",
    ) {
        if let Some(p) = rfd::FileDialog::new()
            .set_title("Carpeta real (existente)")
            .pick_folder()
        {
            st.target_path = p.display().to_string();
        }
    }

    ui.add_space(12.0);
    kind_selector(ui, &mut st.kind, |k| k == LinkKind::Symlink);

    ui.add_space(16.0);
    let ready = !st.link_path.trim().is_empty() && !st.target_path.trim().is_empty();
    let button = egui::Button::new("🔗 Crear enlace").min_size(egui::vec2(180.0, 34.0));
    if ui.add_enabled(ready, button).clicked() {
        let link = PathBuf::from(st.link_path.trim());
        let target = PathBuf::from(st.target_path.trim());
        st.status = Some(match core::create_link(st.kind, &link, &target) {
            Ok(()) => {
                let msg = format!(
                    "✅ Enlace creado: {}  ->  {}",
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
        ui.add_space(12.0);
        ui.colored_label(*color, text);
    }
}

/// Si la ruta del enlace ya existe, lo avisa al momento y ofrece un nombre libre.
fn link_path_hint(ui: &mut egui::Ui, link_path: &mut String) {
    let path = PathBuf::from(link_path.trim());
    if path.as_os_str().is_empty() || std::fs::symlink_metadata(&path).is_err() {
        return;
    }
    ui.horizontal(|ui| {
        ui.add_space(178.0);
        ui.colored_label(YELLOW, "⚠ Esa ruta ya existe. El enlace se crea en una ruta NUEVA.");
        if let Some(free) = free_sibling(&path) {
            if ui.button(format!("Usar {}", free.display())).clicked() {
                *link_path = free.display().to_string();
            }
        }
    });
}

/// `A:\x` -> `A:\x-enlace` (o `A:\x-enlace-2`, …) que no exista todavía.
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
