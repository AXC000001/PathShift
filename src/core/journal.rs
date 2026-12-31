//! Registro persistente de operaciones (`journal.json`, en la carpeta de datos).
//!
//! Se escribe ANTES de cada paso, para que si la app o el PC se caen a mitad
//! de una operación se pueda revertir al volver a abrir.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::durable;
use super::volume::VolumeId;
use super::LinkKind;

/// Qué carpeta es, se llame como se llame (`sys::files::id`).
pub type FolderId = (u64, u64);

/// Paso en curso de una operación. El orden importa: el rollback compara etapas.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Stage {
    Planned,
    CreatingParent,
    Copying,
    Verifying,
    RenamingCopy,
    /// Solo en el mismo disco: renombrar origen -> destino.
    Moving,
    SettingAside,
    Linking,
    VerifyingLink,
    Done,
    RolledBack,
    /// El rollback no pudo terminar: hace falta revisión manual.
    RollbackFailed,
    /// Deshaciendo una operación completada (copiando de vuelta).
    Undoing,
    /// Deshecha: los datos volvieron a su sitio original.
    Undone,
}

impl Stage {
    pub fn is_finished(self) -> bool {
        matches!(self, Stage::Done | Stage::RolledBack | Stage::Undone)
    }

    pub fn label(self) -> &'static str {
        use super::i18n::t;
        match self {
            Stage::Planned => t("planificada", "planned"),
            Stage::CreatingParent => t("crear carpeta de destino", "create destination folder"),
            Stage::Copying => t("copiar", "copy"),
            Stage::Verifying => t("verificar copia", "verify copy"),
            Stage::RenamingCopy => t("renombrar copia", "rename copy"),
            Stage::Moving => t("mover", "move"),
            Stage::SettingAside => t("apartar original", "set original aside"),
            Stage::Linking => t("crear enlace", "create link"),
            Stage::VerifyingLink => t("verificar enlace", "verify link"),
            Stage::Done => t("completada", "done"),
            Stage::RolledBack => t("revertida", "rolled back"),
            Stage::RollbackFailed => t("reversión fallida", "rollback failed"),
            Stage::Undoing => t("deshacer", "undo"),
            Stage::Undone => t("deshecha", "undone"),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Operation {
    pub id: u64,
    pub source: PathBuf,
    pub dest: PathBuf,
    pub kind: LinkKind,
    pub same_volume: bool,
    pub stage: Stage,
    /// Carpetas padre que creó la operación (la más profunda primero).
    pub created_dirs: Vec<PathBuf>,
    pub error: Option<String>,
    /// Tamaño de los datos al moverlos.
    #[serde(default)]
    pub bytes: u64,
    /// Ya se mandaron a la Papelera los respaldos (`.bak` / copia sobrante).
    #[serde(default)]
    pub space_released: bool,
    /// Disco de destino, para encontrarlo si cambia de letra.
    #[serde(default)]
    pub dest_volume: Option<VolumeId>,
    /// Enlace que NO creó PathShift (se registró con «Buscar enlaces»): solo
    /// se vigila y repara; no hay respaldo ni se puede deshacer.
    #[serde(default)]
    pub registered: bool,
    /// Se guardó dentro de una carpeta maestra: la que contiene a `dest`.
    #[serde(default)]
    pub in_master: bool,
    /// Cómo quedó el respaldo (`copier::mark`), para no quitarlo si un programa siguió guardando ahí.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backup_mark: Option<u64>,
    /// Lo mismo de la copia del destino, que sobra si se revierte y tras deshacer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spare_mark: Option<u64>,
    /// Qué carpeta tiene que acabar en el origen si se revierte o se deshace, para no confundirla con otra que cree un
    /// programa en su sitio. Al deshacer se apunta cuando la copia ya es buena: mientras no esté, no lo es.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub home: Option<FolderId>,
}

impl Operation {
    /// Su carpeta maestra, si está en una.
    pub fn master(&self) -> Option<&Path> {
        self.dest.parent().filter(|_| self.in_master)
    }
}

pub struct Journal {
    path: PathBuf,
    ops: Vec<Operation>,
}

impl Journal {
    /// Abre el journal. Si está dañado devuelve error y NO lo sobrescribe.
    pub fn open(path: PathBuf) -> io::Result<Self> {
        let ops = match fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => Vec::new(),
            Err(e) => return Err(e),
        };
        Ok(Self { path, ops })
    }

    pub fn ops(&self) -> &[Operation] {
        &self.ops
    }

    pub fn get(&self, id: u64) -> Option<&Operation> {
        self.ops.iter().find(|o| o.id == id)
    }

    /// Operaciones a medias (la app se cerró en medio, o el rollback falló).
    pub fn incomplete(&self) -> impl Iterator<Item = &Operation> {
        self.ops.iter().filter(|o| !o.stage.is_finished())
    }

    /// Cambia varias operaciones que ya están, en una sola escritura: todas o ninguna.
    pub fn put_all(&mut self, changed: &[Operation]) -> io::Result<()> {
        let before = self.ops.clone();
        for op in &mut self.ops {
            if let Some(new) = changed.iter().find(|c| c.id == op.id) {
                *op = new.clone();
            }
        }
        self.save().inspect_err(|_| self.ops = before)
    }

    /// Inserta o reemplaza la operación (por `id`) y guarda en disco.
    pub fn put(&mut self, op: &Operation) -> io::Result<()> {
        match self.ops.iter_mut().find(|o| o.id == op.id) {
            Some(existing) => *existing = op.clone(),
            None => self.ops.push(op.clone()),
        }
        self.save()
    }

    /// Quita una operación del registro (no toca el disco).
    pub fn remove(&mut self, id: u64) -> io::Result<()> {
        self.remove_all(&[id])
    }

    /// Quita varias en una sola escritura: todas o ninguna.
    pub fn remove_all(&mut self, ids: &[u64]) -> io::Result<()> {
        let before = self.ops.clone();
        self.ops.retain(|o| !ids.contains(&o.id));
        self.save().inspect_err(|_| self.ops = before)
    }

    /// En el disco antes de seguir: cada paso se apunta ANTES de hacerlo, también si se va la luz.
    fn save(&self) -> io::Result<()> {
        durable::save(&self.path, &serde_json::to_vec_pretty(&self.ops).map_err(io::Error::other)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::safe_fs::test_util::TempDir;

    fn op(id: u64, stage: Stage) -> Operation {
        Operation {
            id,
            source: r"C:\a".into(),
            dest: r"D:\a".into(),
            kind: LinkKind::Junction,
            same_volume: false,
            stage,
            created_dirs: vec![],
            error: None,
            bytes: 0,
            space_released: false,
            dest_volume: None,
            registered: false,
            in_master: false,
            backup_mark: None,
            spare_mark: None,
            home: None,
        }
    }

    #[test]
    fn persists_and_reloads() {
        let tmp = TempDir::new();
        let path = tmp.path().join("sub").join("journal.json");
        let mut j = Journal::open(path.clone()).unwrap();
        j.put(&op(1, Stage::Copying)).unwrap();
        j.put(&op(2, Stage::Done)).unwrap();
        j.put(&op(1, Stage::Linking)).unwrap();

        let j = Journal::open(path).unwrap();
        assert_eq!(j.ops().len(), 2);
        assert_eq!(j.get(1).unwrap().stage, Stage::Linking);
        let pending: Vec<u64> = j.incomplete().map(|o| o.id).collect();
        assert_eq!(pending, vec![1]);

        let mut j = j;
        j.remove(2).unwrap();
        let j = Journal::open(j.path.clone()).unwrap();
        assert!(j.get(2).is_none());
        assert!(j.get(1).is_some());
    }

    #[test]
    fn corrupt_journal_is_an_error_and_is_kept() {
        let tmp = TempDir::new();
        let path = tmp.path().join("journal.json");
        fs::write(&path, b"{ esto no es json").unwrap();
        assert!(Journal::open(path.clone()).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"{ esto no es json");
    }
}
