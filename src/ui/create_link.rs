use std::path::{Path, PathBuf};

use eframe::egui;

use crate::core::{self, LinkError, LinkKind};

#[derive(Default)]
pub struct CreateLinkState {
    /// Ruta donde se creará el enlace (todavía no debe existir).
    link_path: String,
    /// Carpeta real a la que apuntará el enlace (debe existir).
    target_path: String,
    kind: LinkKind,
    status: Option<Status>,
    /// Último enlace creado: su ruta "ya existe", pero no hay que avisar por eso.
    created_link: Option<PathBuf>,
}

enum Status {
    Success(String),
    Warning(String),
    Error(String),
}

pub fn show(ui: &mut egui::Ui, st: &mut CreateLinkState) {
    ui.heading("Crear enlace");
    ui.weak(
        "Por ahora: crea un enlace en una ruta nueva que apunta a una carpeta que ya existe. \
         Todavía no se mueve ningún dato.",
    );
    ui.add_space(12.0);

    let browse_link = path_row(
        ui,
        "Origen (enlace nuevo):",
        "Ruta donde aparecerá el enlace. No debe existir todavía.\n\
         «Examinar» elige la carpeta padre y usa el nombre de la carpeta destino.",
        &mut st.link_path,
        r"C:\Users\X\AppData\Roaming\Discord",
    );
    if browse_link {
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
    let browse_target = path_row(
        ui,
        "Destino (carpeta real):",
        "Carpeta existente a la que apuntará el enlace.",
        &mut st.target_path,
        r"D:\AppData\Discord",
    );
    if browse_target {
        if let Some(p) = rfd::FileDialog::new()
            .set_title("Carpeta destino (existente)")
            .pick_folder()
        {
            st.target_path = p.display().to_string();
        }
    }

    ui.add_space(12.0);
    ui.horizontal(|ui| {
        ui.label("Tipo de enlace:");
        for kind in LinkKind::ALL {
            let available = kind == LinkKind::Symlink;
            let resp = ui
                .add_enabled(
                    available,
                    egui::SelectableLabel::new(st.kind == kind, kind.label()),
                )
                .on_hover_text(kind.tooltip())
                .on_disabled_hover_text(format!("{}\n\n(Próximamente)", kind.tooltip()));
            if resp.clicked() {
                st.kind = kind;
            }
        }
    });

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
                Status::Success(msg)
            }
            Err(e @ LinkError::PrivilegeNotHeld) => Status::Warning(format!("⚠ {e}")),
            Err(e) => Status::Error(format!("❌ Error: {e}")),
        });
    }

    show_status(ui, st);
}

/// Fila «etiqueta | campo que ocupa el ancho disponible | Examinar».
/// Devuelve `true` si se pulsó «Examinar».
fn path_row(ui: &mut egui::Ui, label: &str, help: &str, value: &mut String, hint: &str) -> bool {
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

/// Si la ruta del enlace ya existe, lo avisa al momento y ofrece un nombre libre.
fn link_path_hint(ui: &mut egui::Ui, link_path: &mut String) {
    let path = PathBuf::from(link_path.trim());
    if path.as_os_str().is_empty() || std::fs::symlink_metadata(&path).is_err() {
        return;
    }
    ui.horizontal(|ui| {
        ui.add_space(178.0);
        ui.colored_label(
            egui::Color32::from_rgb(230, 190, 80),
            "⚠ Esa ruta ya existe. El enlace se crea en una ruta NUEVA.",
        );
        if let Some(free) = free_sibling(&path) {
            if ui.button(format!("Usar {}", free.display())).clicked() {
                *link_path = free.display().to_string();
            }
        }
    });
}

/// `A:\x` → `A:\x-enlace` (o `A:\x-enlace-2`, …) que no exista todavía.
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

fn show_status(ui: &mut egui::Ui, st: &CreateLinkState) {
    if let Some(status) = &st.status {
        ui.add_space(12.0);
        let (color, text) = match status {
            Status::Success(t) => (egui::Color32::from_rgb(110, 200, 120), t),
            Status::Warning(t) => (egui::Color32::from_rgb(230, 190, 80), t),
            Status::Error(t) => (egui::Color32::from_rgb(230, 100, 100), t),
        };
        ui.colored_label(color, text);
    }
}
