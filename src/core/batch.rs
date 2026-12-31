//! Varias carpetas de una vez: con qué nombre queda cada una, si se estorban entre ellas,
//! y moverlas una por una. Cada carpeta sigue siendo una operación aparte en el historial.

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

use serde::{Deserialize, Serialize};

use super::journal::{Journal, Operation, Stage};
use super::copier::Cancel;
use super::durable;
use super::mover::{self, MoveError};
use super::preflight::{self, is_inside, same_path, with_suffix, Options, Plan};
use super::i18n::t;
use super::{human_bytes, safe_fs, volume, LinkKind};
use crate::tr;

/// Carpeta maestra: una que guarda dentro a varias de la lista. La llevan todas las suyas.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Master {
    /// Cuál es (para que cambiarle el nombre no la confunda con otra).
    pub id: u32,
    pub name: String,
    /// Dónde está, si no es donde van las demás.
    pub folder: Option<PathBuf>,
    /// El nombre es el que se quiere, aunque ya haya una carpeta así. Si no, se busca uno libre.
    pub fixed: bool,
}

impl Master {
    /// Ruta de la carpeta maestra.
    pub fn path(&self, root: &Path) -> PathBuf {
        let base = self.folder.as_deref().unwrap_or(root);
        let name = self.name.trim().trim_end_matches('.');
        let plain = base.join(if name.is_empty() { t("Carpeta maestra", "Master folder") } else { name });
        // Lo que ya hay ahí puede ser de otro programa: no se mezclan.
        if self.fixed || !in_use(&plain) {
            return plain;
        }
        let other = tr!("Carpetas de {name}", "{name} folders");
        let numbered = (2..=99).map(|k: u32| format!("{other} {k}"));
        std::iter::once(other.clone()).chain(numbered).map(|n| base.join(n)).find(|p| !in_use(p)).unwrap_or(plain)
    }
}

/// ¿Hay algo ahí, que no sea una carpeta vacía?
fn in_use(path: &Path) -> bool {
    taken(path) && fs::read_dir(path).map_or(true, |mut inside| inside.next().is_some())
}

/// Una carpeta de la lista.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Item {
    pub source: PathBuf,
    /// Va dentro de una carpeta maestra (y entonces `folder` no cuenta).
    pub master: Option<Master>,
    /// Dónde guardarla, si no es donde las demás.
    pub folder: Option<PathBuf>,
    /// Nombre elegido (vacío o `None`: el suyo).
    pub name: Option<String>,
}

impl Item {
    pub fn new(source: impl Into<PathBuf>) -> Self {
        Self { source: source.into(), ..Default::default() }
    }

    /// Nombre de la carpeta (o su ruta, si es un disco).
    pub fn label(&self) -> String {
        self.source.file_name().map_or_else(|| self.source.display().to_string(), |n| n.to_string_lossy().into_owned())
    }

    fn chosen_name(&self) -> Option<&str> {
        self.name.as_deref().map(str::trim).filter(|n| !n.is_empty())
    }
}

/// Añade `source` si no estaba.
pub fn add(items: &mut Vec<Item>, source: &Path) {
    if !items.iter().any(|i| same_path(&i.source, source)) {
        items.push(Item::new(source));
    }
}

/// Las sueltas que se llaman igual y van al mismo sitio: su nombre y cuáles son.
pub fn alike(items: &[Item]) -> Vec<(String, Vec<usize>)> {
    let mut out: Vec<(String, Vec<usize>)> = Vec::new();
    for (n, item) in items.iter().enumerate().filter(|(_, i)| i.master.is_none() && i.folder.is_none() && i.chosen_name().is_none()) {
        let label = item.label();
        match out.iter_mut().find(|(name, _)| name.to_lowercase() == label.to_lowercase()) {
            Some((_, who)) => who.push(n),
            None => out.push((label, vec![n])),
        }
    }
    out.retain(|(_, who)| who.len() > 1);
    out
}

/// Una carpeta maestra nueva, todavía sin nadie dentro.
pub fn new_master(items: &[Item], name: &str) -> Master {
    let id = masters(items).iter().map(|m| m.id).max().unwrap_or(0) + 1;
    Master { id, name: name.to_owned(), ..Default::default() }
}

/// Las carpetas maestras de la lista, en el orden en que salen.
pub fn masters(items: &[Item]) -> Vec<&Master> {
    let mut out: Vec<&Master> = Vec::new();
    for m in items.iter().filter_map(|i| i.master.as_ref()) {
        if !out.iter().any(|o| o.id == m.id) {
            out.push(m);
        }
    }
    out
}

/// Deja fijo el nombre de las maestras que ya se usaron (`targets`: dónde quedó cada una), para
/// que lo que falte por mover vaya a la misma.
pub fn fix_masters(items: &mut [Item], targets: &[PathBuf]) {
    for (item, target) in items.iter_mut().zip(targets) {
        if let (Some(m), Some(name)) = (&mut item.master, target.parent().and_then(Path::file_name)) {
            (m.name, m.fixed) = (name.to_string_lossy().into_owned(), true);
        }
    }
}

/// Lo que ya hay movido y cuenta al elegir sitio.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Known {
    /// Carpetas maestras con algo dentro.
    pub masters: Vec<PathBuf>,
    /// Datos de otros enlaces: ahí dentro no se guarda nada.
    pub data: Vec<PathBuf>,
}

impl Known {
    pub fn of(journal: &Journal) -> Self {
        let mut known = Self::default();
        for op in journal.ops().iter().filter(|o| o.stage == Stage::Done && !o.registered) {
            known.data.push(op.dest.clone());
            if let Some(m) = op.master().filter(|m| !known.is_master(m)) {
                known.masters.push(m.to_path_buf());
            }
        }
        known
    }

    pub fn is_master(&self, dir: &Path) -> bool {
        self.masters.iter().any(|m| same_path(m, dir))
    }

    /// La maestra que se llama como esta carpeta; mejor si está en `root`.
    pub fn master_for(&self, label: &str, root: &Path) -> Option<&PathBuf> {
        let named = |m: &&PathBuf| m.file_name().is_some_and(|n| n.to_string_lossy().to_lowercase() == label.to_lowercase());
        let mut found: Vec<&PathBuf> = self.masters.iter().filter(named).collect();
        found.sort_by_key(|m| !m.parent().is_some_and(|p| same_path(p, root)));
        found.first().copied()
    }
}

/// Una maestra que ya existe, para meter ahí algo de la lista.
pub fn existing_master(items: &[Item], path: &Path) -> Master {
    let name = path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    Master { folder: path.parent().map(Path::to_path_buf), fixed: true, ..new_master(items, &name) }
}

/// Quita lo que Windows no admite en el nombre de una carpeta.
pub fn clean_name(text: &str) -> String {
    text.chars().filter(|c| !c.is_control() && !r#"\/:*?"<>|"#.contains(*c)).collect()
}

/// De dónde viene, en corto: «PF», «x86», «Roaming», «Local»…
fn origin(source: &Path) -> String {
    let Some(parent) = source.parent() else { return String::new() };
    match parent.file_name().map(|n| n.to_string_lossy().into_owned()) {
        Some(n) if n.eq_ignore_ascii_case("Program Files") => "PF".to_owned(),
        Some(n) if n.eq_ignore_ascii_case("Program Files (x86)") => "x86".to_owned(),
        Some(n) => n,
        None => preflight::drive_label(parent).trim_end_matches(':').to_owned(),
    }
}

/// Dónde quedaría cada una dentro de `root`. Las que se llaman igual llevan detrás de dónde
/// vienen, y ninguna usa un nombre ya ocupado. Un nombre elegido a mano no se cambia.
pub fn targets(items: &[Item], root: &Path) -> Vec<PathBuf> {
    // La ruta de cada maestra se mira una vez: preguntar al disco cuesta.
    let homes: Vec<(u32, PathBuf)> = masters(items).iter().map(|m| (m.id, m.path(root))).collect();
    let folder = |i: &Item| match &i.master {
        Some(m) => homes.iter().find(|h| h.0 == m.id).map_or_else(PathBuf::new, |h| h.1.clone()),
        None => i.folder.clone().unwrap_or_else(|| root.to_path_buf()),
    };
    let mut out: Vec<PathBuf> = items.iter().map(|i| i.chosen_name().map_or_else(PathBuf::new, |n| folder(i).join(n.trim_end_matches('.')))).collect();
    for (n, item) in items.iter().enumerate() {
        if item.chosen_name().is_some() {
            continue;
        }
        let (dir, name) = (folder(item), item.label());
        // Dentro de «Google», otra «Google» a secas no diría cuál es.
        let echo = item.master.as_ref().is_some_and(|m| m.name.trim().to_lowercase() == name.to_lowercase());
        let twin = echo || items.iter().enumerate().any(|(k, o)| k != n && same_path(&folder(o).join(o.label()), &dir.join(&name)));
        let tagged = format!("{name} {}", origin(&item.source));
        let numbered = (2..=99).map(|k: u32| format!("{tagged} {k}"));
        let free = (!twin).then(|| name.clone()).into_iter().chain([tagged.clone()]).chain(numbered).map(|n| dir.join(n.trim_end())).find(|p| {
            !out.iter().any(|o| same_path(o, p)) && !homes.iter().any(|h| same_path(&h.1, p)) && !taken(p)
        });
        out[n] = free.unwrap_or_else(|| dir.join(name));
    }
    out
}

/// ¿Ya hay algo con ese nombre? Solo rutas con letra: una de red podría tardar segundos.
fn taken(path: &Path) -> bool {
    volume::drive_root(path).is_some()
        && [path.to_path_buf(), with_suffix(path, safe_fs::STAGING_SUFFIX)].iter().any(|p| fs::symlink_metadata(p).is_ok())
}

/// Una carpeta y dónde irá.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Trip {
    pub source: PathBuf,
    pub dest: PathBuf,
    /// La carpeta donde queda es una maestra.
    #[serde(default)]
    pub master: bool,
}

/// Por qué la carpeta `n` no puede ir en la misma lista que otra.
fn clash(trips: &[Trip], n: usize) -> Option<String> {
    let me = &trips[n];
    trips.iter().enumerate().filter(|(k, _)| *k != n).find_map(|(k, o)| {
        let other = o.source.display();
        if same_path(&me.source, &o.source) || is_inside(&me.source, &o.source) {
            Some(tr!("Está dentro de {other}, que también está en la lista. Quita una de las dos.", "It is inside {other}, which is also on the list. Remove one of them."))
        } else if is_inside(&o.source, &me.source) {
            Some(tr!("Contiene a {other}, que también está en la lista. Quita una de las dos.", "It contains {other}, which is also on the list. Remove one of them."))
        } else if [&o.source, &o.dest].iter().any(|p| is_inside(&me.dest, p)) || is_inside(&me.source, &o.dest) {
            Some(tr!("Su destino se cruza con el de {other}. Elige otro lugar para una de las dos.", "Its destination overlaps with {other}. Choose another place for one of them."))
        } else if k < n && same_path(&me.dest, &o.dest) {
            Some(tr!("Quedaría con el mismo nombre que {other}. Ponle otro nombre.", "It would have the same name as {other}. Give it another name."))
        } else {
            None
        }
    })
}

/// Revisa todas sin tocar nada. Lo que cabe se cuenta por disco y en orden: las primeras
/// tienen el sitio. `data`: carpetas que son los datos de otro enlace. `stop`: ya no hace falta (lo devuelto no vale).
pub fn check(trips: &[Trip], data: &[PathBuf], kind: LinkKind, opts: Options, progress: &AtomicU64, stop: &AtomicBool) -> Vec<Plan> {
    let mut arriving: HashMap<String, u64> = HashMap::new();
    let mut plans = Vec::with_capacity(trips.len());
    for (n, trip) in trips.iter().enumerate() {
        let mut plan = preflight::build_plan_until(&trip.source, &trip.dest, kind, opts, progress, stop);
        if let Some(why) = clash(trips, n) {
            plan.refuse(why);
        }
        if let Some(other) = data.iter().find(|d| is_inside(&trip.dest, d)) {
            plan.refuse(tr!(
                "{} son los datos de otra carpeta que ya moviste. Se mezclarían: elige otro lugar u otro nombre.",
                "{} is the data of another folder you already moved. They would get mixed: choose another place or name.",
                other.display()
            ));
        }
        if let Some(space) = plan.space.clone().filter(|_| plan.can_execute()) {
            let before = arriving.entry(space.dest_drive.clone()).or_default();
            let all = before.saturating_add(space.bytes);
            if preflight::space_needed(all) > space.dest_free {
                plan.refuse(tr!(
                    "No cabe en {} junto con las demás. Hay {} libres y con esta harían falta {}. Mándala a otro disco o quítala.",
                    "It does not fit on {} together with the others. There is {} free and {} would be needed with this one. Send it to another drive or remove it.",
                    space.dest_drive,
                    human_bytes(space.dest_free),
                    human_bytes(preflight::space_needed(all))
                ));
            } else {
                *before = all;
            }
        }
        plans.push(plan);
    }
    plans
}

/// Cómo acabó una: la operación y, si no se pudo quitar el respaldo, por qué.
pub type Finished = Result<(Operation, Option<String>), MoveError>;

/// Lo que va pasando al mover. El número es el de la carpeta en la lista.
#[allow(clippy::large_enum_variant)] // hay uno a la vez, no una lista
pub enum Event {
    Start(usize),
    Done(usize, Finished),
}

/// Lo que se comparte con quien mira el avance.
#[derive(Default)]
pub struct Watch {
    /// Bytes copiados de toda la lista.
    pub copied: AtomicU64,
    /// Parar al terminar la carpeta en curso.
    pub stop: AtomicBool,
    /// Cortar la que se está copiando. Las demás se quedan en su sitio.
    pub cancel: Cancel,
}

/// Mueve las carpetas una por una. Si una falla vuelve a su sitio y se sigue con la próxima.
/// `sizes`: lo medido de cada una. `step`: el paso en curso (`None`: quitando el original).
/// `pending`: dónde apuntar lo que falta, por si la app o el PC se cierran de golpe.
#[allow(clippy::too_many_arguments)]
pub fn run(
    trips: &[Trip],
    sizes: &[u64],
    kind: LinkKind,
    opts: Options,
    journal: &Mutex<Journal>,
    watch: &Watch,
    pending: Option<&Path>,
    step: &dyn Fn(Option<Stage>),
    event: &dyn Fn(Event),
) {
    fn lock(journal: &Mutex<Journal>) -> MutexGuard<'_, Journal> {
        journal.lock().unwrap_or_else(PoisonError::into_inner)
    }
    let remember = |left: &[Trip]| {
        if let Some(path) = pending {
            // Si no se puede apuntar, solo se pierde la comodidad de no volver a elegirlas.
            let _ = save_pending(path, kind, left);
        }
    };
    let mut before = 0;
    for (n, trip) in trips.iter().enumerate() {
        if watch.stop.load(Ordering::Relaxed) {
            break;
        }
        remember(&trips[n..]);
        event(Event::Start(n));
        watch.copied.store(before, Ordering::Relaxed);
        watch.cancel.reset();
        let done = mover::execute(&trip.source, &trip.dest, kind, opts, &mut lock(journal), &watch.copied, &watch.cancel, &|stage| {
            step(Some(stage));
            Ok(())
        });
        let done = done.map(|mut op| {
            if trip.master {
                op.in_master = true;
                // Si no se puede apuntar, el enlace funciona igual: solo sale suelto en la lista.
                let _ = lock(journal).put(&op);
            }
            if op.same_volume || !opts.no_backups {
                return (op, None);
            }
            // Lo mismo que «Liberar espacio»: antes vuelve a comprobar que el enlace funciona.
            step(None);
            let released = mover::release_space(&mut lock(journal), op.id, opts.permanent);
            op.space_released = released.is_ok();
            (op, released.err().map(|e| e.to_string()))
        });
        before += sizes.get(n).copied().unwrap_or(0);
        let cancelled = watch.cancel.asked();
        event(Event::Done(n, done));
        if cancelled {
            break;
        }
    }
    remember(&[]);
}

/// Nombre del archivo donde se apunta lo que falta.
pub const PENDING: &str = "pending.json";

#[derive(Serialize, Deserialize)]
struct Pending {
    kind: LinkKind,
    /// Se apuntó a propósito, para seguir en otra ventana: no es que algo se quedara a medias.
    #[serde(default)]
    handed: bool,
    trips: Vec<Trip>,
}

/// Lo que faltaba por mover al cerrarse PathShift.
pub struct Left {
    pub kind: LinkKind,
    pub trips: Vec<Trip>,
    /// Lo pasó otra ventana de PathShift a propósito.
    pub handed: bool,
}

/// Deja la lista para la ventana que se va a abrir (vacía: ya no hace falta).
pub fn hand_over(path: &Path, kind: LinkKind, trips: &[Trip]) -> io::Result<()> {
    write_pending(path, &Pending { kind, handed: true, trips: trips.to_vec() })
}

fn save_pending(path: &Path, kind: LinkKind, trips: &[Trip]) -> io::Result<()> {
    write_pending(path, &Pending { kind, handed: false, trips: trips.to_vec() })
}

fn write_pending(path: &Path, pending: &Pending) -> io::Result<()> {
    durable::save(path, &serde_json::to_vec_pretty(pending).map_err(io::Error::other)?)
}

/// Lo que faltaba por mover cuando la app se cerró de golpe. Se recoge una vez.
pub fn take_pending(path: &Path) -> Option<Left> {
    let mut left: Pending = serde_json::from_slice(&fs::read(path).ok()?).ok()?;
    if left.trips.is_empty() {
        return None;
    }
    save_pending(path, left.kind, &[]).ok()?;
    // Las que sí se llegaron a mover ya son enlaces.
    left.trips.retain(|t| !safe_fs::is_link(&t.source).unwrap_or(false));
    (!left.trips.is_empty()).then_some(Left { kind: left.kind, trips: left.trips, handed: left.handed })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::safe_fs::test_util::TempDir;
    use std::cell::RefCell;

    fn items(sources: &[&str]) -> Vec<Item> {
        sources.iter().map(Item::new).collect()
    }

    fn names(items: &[Item], root: &str) -> Vec<String> {
        targets(items, Path::new(root)).iter().map(|p| p.display().to_string()).collect()
    }

    #[test]
    #[cfg_attr(not(windows), ignore = "etapa 4 (docs/linux.md)")]
    fn folders_with_the_same_name_say_where_they_come_from() {
        let mut list = items(&[
            r"C:\Program Files\Google",
            r"C:\Program Files (x86)\Google",
            r"C:\Users\X\AppData\Roaming\Google",
            r"C:\Users\X\AppData\Local\google",
            r"C:\Juegos\Discord",
            r"C:\Google",
        ]);
        let root = r"Q:\inventado";
        let at = |n: &str| format!(r"{root}\{n}");
        assert_eq!(names(&list, root), ["Google PF", "Google x86", "Google Roaming", "google Local", "Discord", "Google C"].map(at));
        // En otro sitio no hay con quién confundirla; un nombre elegido manda.
        list[2].folder = Some(r"R:\Otro".into());
        list[4].name = Some(" Chat ".into());
        let out = names(&list, root);
        assert_eq!((out[2].as_str(), out[4].clone()), (r"R:\Otro\Google", at("Chat")));
        // Nadie pisa un nombre elegido a mano.
        list[4].name = Some("Google PF".into());
        assert_eq!(names(&list, root)[0], at("Google PF 2"));
        list[4].name = Some("  ".into());
        assert_eq!(names(&list, root)[4], at("Discord"));
    }

    /// `alike` + `new_master`, como al pulsar «Juntar».
    fn join(list: &mut [Item]) {
        let (name, who) = alike(list).remove(0);
        let master = new_master(list, &name);
        who.into_iter().for_each(|n| list[n].master = Some(master.clone()));
    }

    #[test]
    #[cfg_attr(not(windows), ignore = "etapa 4 (docs/linux.md)")]
    fn a_master_folder_keeps_the_ones_with_the_same_name() {
        let tmp = TempDir::new();
        let mut list = items(&[r"C:\Program Files\Google", r"C:\X\Roaming\google", r"C:\X\Roaming\Discord", r"C:\X\Local\Google"]);
        list[3].folder = Some(tmp.path().join("otro"));
        join(&mut list);
        assert!(alike(&list).is_empty() && list[2].master.is_none() && list[3].master.is_none(), "solo esas");
        let at = |n: &str| tmp.path().join(n);
        assert_eq!(targets(&list, tmp.path()), [at(r"Google\Google PF"), at(r"Google\google Roaming"), at("Discord"), at(r"otro\Google")]);
        // Una suelta que se llama como la maestra no ocupa su sitio.
        list[3].folder = None;
        assert_eq!(targets(&list, tmp.path())[3], at("Google Local"));
        // Lo que ya haya ahí es de otro: la maestra busca un nombre libre, salvo que se elija ese.
        fs::create_dir(at("Google")).unwrap();
        assert_eq!(targets(&list, tmp.path())[0], at(r"Google\Google PF"), "vacía no estorba");
        fs::write(at(r"Google\dato.txt"), "x").unwrap();
        assert_eq!(targets(&list, tmp.path())[0], at(r"Carpetas de Google\Google PF"));
        for i in &mut list[..2] {
            i.master.as_mut().unwrap().fixed = true;
        }
        assert_eq!(targets(&list, tmp.path())[0], at(r"Google\Google PF"));
        assert_eq!((masters(&list).len(), new_master(&list, "Otra").id), (1, 2));
    }

    /// Dentro de los datos de otra carpeta movida no se guarda nada: deshacerla se lo llevaría.
    #[test]
    fn nothing_goes_inside_the_data_of_another_link() {
        let tmp = TempDir::new();
        let data = make(&tmp, "Google");
        let trips = [Trip { source: make(&tmp, "a"), dest: data.join("Google PF"), master: true }];
        let plans = check(&trips, std::slice::from_ref(&data), LinkKind::Junction, Options::default(), &AtomicU64::new(0), &AtomicBool::new(false));
        assert!(blocks(&plans[0]).contains("los datos de otra"));
    }

    #[test]
    #[cfg_attr(not(windows), ignore = "etapa 4 (docs/linux.md)")]
    fn a_name_in_use_is_not_taken() {
        let tmp = TempDir::new();
        fs::create_dir(tmp.path().join("Discord")).unwrap();
        let list = items(&[r"C:\Users\X\AppData\Roaming\Discord"]);
        assert_eq!(targets(&list, tmp.path()), [tmp.path().join("Discord Roaming")]);
    }

    #[test]
    #[cfg_attr(not(windows), ignore = "etapa 4 (docs/linux.md)")]
    fn the_same_folder_is_added_once_and_names_are_cleaned() {
        let mut list = Vec::new();
        for p in [r"C:\a\Uno", r"c:\A\uno", r"C:\a\Dos"] {
            add(&mut list, Path::new(p));
        }
        assert_eq!(list.len(), 2);
        assert_eq!(clean_name("a\\b:c*?\n d"), "abc d");
    }

    fn make(tmp: &TempDir, name: &str) -> PathBuf {
        let dir = tmp.path().join(name);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("dato.txt"), name).unwrap();
        dir
    }

    fn blocks(plan: &Plan) -> String {
        plan.checks.iter().filter(|c| c.level == preflight::Level::Block).map(|c| c.msg.as_str()).collect()
    }

    #[test]
    #[cfg_attr(not(windows), ignore = "etapa 4 (docs/linux.md)")]
    fn folders_that_get_in_each_others_way_are_refused() {
        let tmp = TempDir::new();
        let (a, inner, b) = (make(&tmp, "a"), make(&tmp, r"a\dentro"), make(&tmp, "b"));
        let to = |source: &Path, dest: &str| Trip { source: source.to_path_buf(), dest: tmp.path().join(dest), master: false };
        let check = |trips: &[Trip]| check(trips, &[], LinkKind::Junction, Options::default(), &AtomicU64::new(0), &AtomicBool::new(false));
        let plans = check(&[to(&a, "x"), to(&inner, "y"), to(&b, "z")]);
        assert!(blocks(&plans[0]).contains("Contiene a") && blocks(&plans[1]).contains("Está dentro"));
        assert!(plans[2].can_execute() && plans[2].spec.is_some() && plans[0].spec.is_none());
        let plans = check(&[to(&a, "x"), to(&b, "X")]);
        assert!(plans[0].can_execute() && blocks(&plans[1]).contains("mismo nombre"), "la primera tiene el sitio");
        let plans = check(&[to(&a, "x"), to(&b, r"x\b")]);
        assert!(!blocks(&plans[1]).is_empty(), "una dentro de la otra no se puede deshacer por separado");
    }

    /// Una falla en medio: vuelve a su sitio, las demás se mueven y lo pendiente se olvida.
    #[test]
    #[cfg_attr(not(windows), ignore = "etapa 4 (docs/linux.md)")]
    fn one_failure_does_not_stop_the_others() {
        let tmp = TempDir::new();
        let sources = ["uno", "dos", "tres"].map(|n| make(&tmp, n));
        let trips: Vec<Trip> = sources.iter().map(|s| Trip { source: s.clone(), dest: tmp.path().join("sitio").join(s.file_name().unwrap()), master: false }).collect();
        let journal = Mutex::new(Journal::open(tmp.path().join("journal.json")).unwrap());
        let pending = tmp.path().join(PENDING);
        let seen = RefCell::new(Vec::new());
        // Alguien ocupa el sitio de la segunda justo antes de que le toque.
        let trips: Vec<Trip> = trips.into_iter().map(|t| Trip { master: true, ..t }).collect();
        let event = |e| match e {
            Event::Start(n) => {
                assert_eq!(read_pending(&pending), trips[n..], "si se va la luz ahora, faltan estas");
                if n == 1 {
                    fs::create_dir_all(&trips[1].dest).unwrap();
                }
            }
            Event::Done(n, r) => seen.borrow_mut().push((n, r.is_ok())),
        };
        run(&trips, &[], LinkKind::Junction, Options::default(), &journal, &Watch::default(), Some(&pending), &|_| {}, &event);
        assert_eq!(*seen.borrow(), [(0, true), (1, false), (2, true)]);
        assert!(safe_fs::is_link(&sources[0]).unwrap() && safe_fs::is_link(&sources[2]).unwrap());
        assert!(!safe_fs::is_link(&sources[1]).unwrap() && sources[1].join("dato.txt").exists());
        assert_eq!(journal.lock().unwrap().ops().len(), 2, "cada una se deshace por separado");
        assert!(journal.lock().unwrap().ops().iter().all(|o| o.master() == Some(&tmp.path().join("sitio"))));
        assert!(take_pending(&pending).is_none());
    }

    fn read_pending(path: &Path) -> Vec<Trip> {
        serde_json::from_slice::<Pending>(&fs::read(path).unwrap()).unwrap().trips
    }

    #[test]
    #[cfg_attr(not(windows), ignore = "etapa 4 (docs/linux.md)")]
    fn stopping_leaves_the_rest_untouched() {
        let tmp = TempDir::new();
        let trips = ["uno", "dos"].map(|n| Trip { source: make(&tmp, n), dest: tmp.path().join("sitio").join(n), master: false });
        let journal = Mutex::new(Journal::open(tmp.path().join("journal.json")).unwrap());
        let watch = Watch::default();
        let event = |e| if matches!(e, Event::Start(_)) { watch.stop.store(true, Ordering::Relaxed) };
        run(&trips, &[], LinkKind::Junction, Options::default(), &journal, &watch, None, &|_| {}, &event);
        assert!(safe_fs::is_link(&trips[0].source).unwrap() && !safe_fs::is_link(&trips[1].source).unwrap());
    }

    #[test]
    #[cfg_attr(not(windows), ignore = "etapa 4 (docs/linux.md)")]
    fn cancelling_one_leaves_it_and_the_rest_in_place() {
        let tmp = TempDir::new();
        let trips = ["uno", "dos", "tres"].map(|n| Trip { source: make(&tmp, n), dest: tmp.path().join("sitio").join(n), master: false });
        let (journal, file) = (Mutex::new(Journal::open(tmp.path().join("journal.json")).unwrap()), tmp.path().join(PENDING));
        let (watch, at, ends) = (Watch::default(), std::cell::Cell::new(0), std::cell::RefCell::new(Vec::new()));
        let event = |e| match e {
            Event::Start(n) => at.set(n),
            Event::Done(n, end) => ends.borrow_mut().push((n, matches!(end, Err(MoveError::Cancelled)))),
        };
        // Están en el mismo disco, donde no se copia: se pide al empezar.
        let step = |s: Option<Stage>| if at.get() == 1 && s == Some(Stage::CreatingParent) { assert!(watch.cancel.ask()) };
        run(&trips, &[], LinkKind::Junction, Options::default(), &journal, &watch, Some(&file), &step, &event);
        assert_eq!(ends.into_inner(), [(0, false), (1, true)]);
        assert_eq!(trips.each_ref().map(|t| safe_fs::is_link(&t.source).unwrap()), [true, false, false]);
        assert!(take_pending(&file).is_none(), "no se quedó a medias: se quiso así");
    }

    #[test]
    fn what_was_left_is_offered_once() {
        let tmp = TempDir::new();
        let path = tmp.path().join(PENDING);
        assert!(take_pending(&path).is_none());
        let (moved, left) = (tmp.path().join("movida"), make(&tmp, "falta"));
        crate::core::safe_fs::test_util::link(&left, &moved).unwrap();
        let trips = [moved, left.clone()].map(|source| Trip { source, dest: r"Q:\x".into(), master: false });
        save_pending(&path, LinkKind::Junction, &trips).unwrap();
        let again = take_pending(&path).unwrap();
        assert_eq!((again.kind, again.trips.len(), &again.trips[0].source, again.handed), (LinkKind::Junction, 1, &left, false));
        assert!(take_pending(&path).is_none());
        // Pasada a otra ventana; y si al final no se abrió, no queda nada.
        hand_over(&path, LinkKind::Junction, &trips).unwrap();
        assert!(take_pending(&path).unwrap().handed);
        hand_over(&path, LinkKind::Junction, &trips).unwrap();
        hand_over(&path, LinkKind::Junction, &[]).unwrap();
        assert!(take_pending(&path).is_none());
    }
}
