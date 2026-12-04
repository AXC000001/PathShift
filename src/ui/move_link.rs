//! Modo «Mover y enlazar». Por ahora solo simula (preflight): no toca el disco.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc};
use std::time::Duration;

use eframe::egui;

use super::create_link::{kind_selector, path_row};
use super::{GREEN, RED, YELLOW};
use crate::core::preflight::{self, Level, Plan};
use crate::core::{count, human_bytes, LinkKind};

#[derive(Default)]
pub struct MoveState {
    source: String,
    dest: String,
    kind: LinkKind,
    job: Option<Job>,
    /// Última simulación y los datos con los que se hizo.
    result: Option<(Inputs, Plan)>,
}

#[derive(Clone, PartialEq)]
struct Inputs {
    source: String,
    dest: String,
    kind: LinkKind,
}

/// Simulación corriendo en segundo plano (analizar carpetas grandes tarda).
struct Job {
    inputs: Inputs,
    rx: mpsc::Receiver<Plan>,
    progress: Arc<AtomicU64>,
}

pub fn show(ui: &mut egui::Ui, st: &mut MoveState) {
    ui.weak(
        "Mueve una carpeta a otro disco y deja un enlace en su lugar, \
         para que las aplicaciones no noten el cambio.",
    );
    ui.colored_label(YELLOW, "Por ahora solo se puede SIMULAR: nada se mueve ni se borra.");
    ui.add_space(12.0);

    if path_row(
        ui,
        "Carpeta a mover:",
        "Carpeta con datos que quieres sacar de este disco.",
        &mut st.source,
        r"C:\Users\X\AppData\Roaming\Discord",
    ) {
        if let Some(p) = rfd::FileDialog::new()
            .set_title("Carpeta a mover")
            .pick_folder()
        {
            st.source = p.display().to_string();
        }
    }
    ui.add_space(6.0);
    if path_row(
        ui,
        "Nueva ubicación:",
        "Dónde quedarán los datos. No debe existir: se creará.\n\
         «Examinar» elige la carpeta padre y añade el nombre de la carpeta a mover.",
        &mut st.dest,
        r"D:\AppData\Discord",
    ) {
        if let Some(parent) = rfd::FileDialog::new()
            .set_title("¿En qué carpeta guardar los datos?")
            .pick_folder()
        {
            let name = Path::new(st.source.trim())
                .file_name()
                .map(PathBuf::from)
                .unwrap_or_default();
            st.dest = parent.join(name).display().to_string();
        }
    }
    ui.add_space(12.0);
    kind_selector(ui, &mut st.kind, |_| true);

    poll_job(st);

    let inputs = Inputs {
        source: st.source.trim().to_owned(),
        dest: st.dest.trim().to_owned(),
        kind: st.kind,
    };
    // Si cambió algo, la simulación anterior ya no vale.
    if st.result.as_ref().is_some_and(|(i, _)| *i != inputs) {
        st.result = None;
    }

    ui.add_space(16.0);
    ui.horizontal(|ui| {
        let ready = !inputs.source.is_empty() && !inputs.dest.is_empty() && st.job.is_none();
        let simulate = egui::Button::new("🔍 Simular").min_size(egui::vec2(140.0, 34.0));
        if ui
            .add_enabled(ready, simulate)
            .on_hover_text("Revisa todo sin tocar nada y muestra qué se haría.")
            .clicked()
        {
            st.result = None;
            st.job = Some(start_job(ui.ctx(), inputs.clone()));
        }
        let run = egui::Button::new("📦 Mover y enlazar").min_size(egui::vec2(180.0, 34.0));
        ui.add_enabled(false, run)
            .on_disabled_hover_text("Llegará en el próximo paso.");
    });

    if let Some(job) = &st.job {
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(format!(
                "Analizando… {} archivos",
                job.progress.load(Ordering::Relaxed)
            ));
        });
        ui.ctx().request_repaint_after(Duration::from_millis(100));
    }

    if let Some((_, plan)) = &st.result {
        ui.add_space(12.0);
        show_plan(ui, plan);
    }
}

fn start_job(ctx: &egui::Context, inputs: Inputs) -> Job {
    let (tx, rx) = mpsc::channel();
    let progress = Arc::new(AtomicU64::new(0));
    let (counter, ctx, i) = (progress.clone(), ctx.clone(), inputs.clone());
    std::thread::spawn(move || {
        let plan = preflight::build_plan(Path::new(&i.source), Path::new(&i.dest), i.kind, &counter);
        let _ = tx.send(plan);
        ctx.request_repaint();
    });
    Job {
        inputs,
        rx,
        progress,
    }
}

fn poll_job(st: &mut MoveState) {
    let Some(job) = &st.job else { return };
    match job.rx.try_recv() {
        Ok(plan) => {
            if let Some(job) = st.job.take() {
                st.result = Some((job.inputs, plan));
            }
        }
        Err(mpsc::TryRecvError::Empty) => {}
        Err(mpsc::TryRecvError::Disconnected) => st.job = None,
    }
}

fn show_plan(ui: &mut egui::Ui, plan: &Plan) {
    egui::ScrollArea::vertical()
        .auto_shrink([false, true])
        .show(ui, |ui| {
            if let Some(s) = &plan.scan {
                ui.label(format!(
                    "📁 {} · {} · {}",
                    count(s.files, "archivo", "archivos"),
                    count(s.dirs, "carpeta", "carpetas"),
                    human_bytes(s.bytes)
                ));
                ui.add_space(6.0);
            }
            ui.strong("Comprobaciones");
            for c in &plan.checks {
                let (color, icon) = match c.level {
                    Level::Ok => (GREEN, "✔"),
                    Level::Warn => (YELLOW, "⚠"),
                    Level::Block => (RED, "✖"),
                };
                ui.colored_label(color, format!("{icon} {}", c.msg));
            }
            ui.add_space(10.0);
            if plan.can_execute() {
                ui.colored_label(GREEN, "✅ Todo listo. Esto es lo que se haría, en este orden:");
                for (i, step) in plan.steps.iter().enumerate() {
                    ui.label(format!("   {}. {step}", i + 1));
                }
            } else {
                ui.colored_label(
                    RED,
                    "❌ No se puede ejecutar: resuelve lo marcado en rojo y vuelve a simular.",
                );
            }
        });
}
