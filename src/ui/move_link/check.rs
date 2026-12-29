//! La revisión en segundo plano: qué se quiere mover y qué se encontró.

use std::path::PathBuf;
use std::sync::{Arc, mpsc};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use eframe::egui;

use crate::core::{LinkKind, volume};
use crate::core::batch::{self, Trip};
use crate::core::preflight::{self, Plan};

#[derive(Clone, PartialEq)]
pub(super) struct Inputs {
    pub(super) trips: Vec<Trip>,
    pub(super) kind: LinkKind,
    /// Opciones del modo experto (si cambian, la revisión ya no vale).
    pub(super) opts: preflight::Options,
    /// Datos de otros enlaces, para no guardar nada dentro.
    pub(super) data: Vec<PathBuf>,
}

/// Con las rutas de red ya preguntadas: si allí ya hay una carpeta, se guarda dentro. (Las
/// que tienen letra se miran antes, al enseñarlas.)
pub(super) fn resolved(trips: &[Trip]) -> Vec<Trip> {
    let resolve = |trip: &Trip| match volume::drive_root(&trip.dest) {
        Some(_) => trip.clone(),
        None => Trip { dest: preflight::dest_in_folder(&trip.source, &trip.dest), ..trip.clone() },
    };
    trips.iter().map(resolve).collect()
}

/// Lo revisado y con qué datos.
pub(super) struct Checked {
    pub(super) inputs: Inputs,
    pub(super) trips: Vec<Trip>,
    /// Uno por carpeta, en el mismo orden.
    pub(super) plans: Vec<Plan>,
}

impl Checked {
    /// Carpetas que se pueden mover.
    pub(super) fn ready(&self) -> impl Iterator<Item = (&Trip, &Plan)> {
        self.trips.iter().zip(&self.plans).filter(|(_, p)| p.can_execute())
    }

    pub(super) fn blocked(&self) -> impl Iterator<Item = (&Trip, &Plan)> {
        self.trips.iter().zip(&self.plans).filter(|(_, p)| !p.can_execute())
    }
}

/// Revisión corriendo en segundo plano (analizar carpetas grandes tarda). Al soltarla, para.
pub(super) struct CheckJob {
    pub(super) inputs: Inputs,
    pub(super) rx: mpsc::Receiver<Checked>,
    pub(super) progress: Arc<AtomicU64>,
    pub(super) stop: Arc<AtomicBool>,
}

impl CheckJob {
    pub(super) fn start(ctx: &egui::Context, inputs: Inputs) -> Self {
        let (tx, rx) = mpsc::channel();
        let (progress, stop) = (Arc::new(AtomicU64::new(0)), Arc::new(AtomicBool::new(false)));
        let (counter, halt, ctx, i) = (progress.clone(), stop.clone(), ctx.clone(), inputs.clone());
        std::thread::spawn(move || {
            let trips = resolved(&i.trips);
            let plans = batch::check(&trips, &i.data, i.kind, i.opts, &counter, &halt);
            let _ = tx.send(Checked { inputs: i, trips, plans });
            ctx.request_repaint();
        });
        Self { inputs, rx, progress, stop }
    }
}

impl Drop for CheckJob {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}
