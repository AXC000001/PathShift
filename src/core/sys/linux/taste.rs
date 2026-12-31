//! Lo que el usuario eligió en su escritorio: claro u oscuro, animaciones y rueda.
//!
//! No hay un sitio común para todo: los colores los dice el portal, que es igual en todos los escritorios; lo demás, KDE en
//! su archivo y GNOME también por el portal. Se pregunta aparte, porque el portal puede tardar, y se guarda unos segundos.

use std::fs;
use std::sync::{mpsc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use zbus::blocking::Connection;
use zbus::zvariant::{OwnedValue, Value};

use super::places::config_dir;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Taste {
    pub light: bool,
    pub moves: bool,
    /// Líneas por giro de la rueda.
    pub lines: f32,
}

/// Si no se sabe: lo más común.
const USUAL: Taste = Taste { light: false, moves: true, lines: 3.0 };
/// Cada cuánto se vuelve a mirar, si alguien lo pide.
const EVERY: Duration = Duration::from_secs(3);
/// Lo que se espera la primera vez, para no abrir con unos colores y cambiar a otros.
const FIRST: Duration = Duration::from_millis(400);

struct Known {
    taste: Taste,
    since: Instant,
    asking: Option<mpsc::Receiver<Taste>>,
}

/// Lo elegido, como estaba hace unos segundos. Se puede llamar en cada fotograma.
pub fn taste() -> Taste {
    static KNOWN: Mutex<Option<Known>> = Mutex::new(None);
    let mut known = KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
    let known = known.get_or_insert_with(|| {
        let asking = ask();
        let first = asking.recv_timeout(FIRST).ok();
        Known { taste: first.unwrap_or(USUAL), since: Instant::now(), asking: first.is_none().then_some(asking) }
    });
    match known.asking.as_ref().map(mpsc::Receiver::try_recv) {
        Some(Ok(taste)) => (known.taste, known.since, known.asking) = (taste, Instant::now(), None),
        Some(Err(mpsc::TryRecvError::Disconnected)) => (known.since, known.asking) = (Instant::now(), None),
        Some(Err(mpsc::TryRecvError::Empty)) => {}
        None if known.since.elapsed() > EVERY => known.asking = Some(ask()),
        None => {}
    }
    known.taste
}

fn ask() -> mpsc::Receiver<Taste> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(read());
    });
    rx
}

fn read() -> Taste {
    let portal = Connection::session().ok();
    let ask = |space, key| setting(portal.as_ref()?, space, key);
    let kde = is_kde().then(|| fs::read_to_string(config_dir()?.join("kdeglobals")).ok()).flatten().unwrap_or_default();
    // 1 es oscuro, 2 es claro y 0 «sin preferencia», que es como GNOME dice claro.
    let light = ask("org.freedesktop.appearance", "color-scheme").and_then(|v| u32::try_from(v).ok()).is_some_and(|v| v != 1);
    let gnome = || ask("org.gnome.desktop.interface", "enable-animations").and_then(|v| bool::try_from(v).ok());
    Taste { light, moves: kde_moves(&kde).or_else(gnome).unwrap_or(USUAL.moves), lines: kde_lines(&kde).unwrap_or(USUAL.lines) }
}

pub fn is_kde() -> bool {
    std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|d| d.split(':').any(|d| d.eq_ignore_ascii_case("KDE")))
}

/// Un ajuste del escritorio, preguntado al portal.
fn setting(bus: &Connection, space: &str, key: &str) -> Option<OwnedValue> {
    let (name, path, settings) = ("org.freedesktop.portal.Desktop", "/org/freedesktop/portal/desktop", "org.freedesktop.portal.Settings");
    let answer = bus.call_method(Some(name), path, Some(settings), "Read", &(space, key)).ok()?;
    unwrapped(answer.body().deserialize::<Value>().ok()?)
}

/// El portal lo manda dentro de uno o dos sobres, según la versión.
fn unwrapped(mut value: Value) -> Option<OwnedValue> {
    while let Value::Value(inside) = value {
        value = *inside;
    }
    value.try_into().ok()
}

/// Un ajuste de KDE: `nombre=valor` dentro de `[KDE]`.
fn kde_setting<'a>(file: &'a str, name: &str) -> Option<&'a str> {
    let inside = file.lines().map(str::trim).skip_while(|l| *l != "[KDE]").skip(1).take_while(|l| !l.starts_with('['));
    inside.filter_map(|l| l.split_once('=')).find(|(n, _)| n.trim() == name).map(|(_, v)| v.trim())
}

/// La velocidad de las animaciones: 0 es «sin animaciones». Si no se tocó, no está.
fn kde_moves(file: &str) -> Option<bool> {
    kde_setting(file, "AnimationDurationFactor")?.parse::<f32>().ok().map(|f| f > 0.0)
}

fn kde_lines(file: &str) -> Option<f32> {
    kde_setting(file, "WheelScrollLines")?.parse::<f32>().ok().filter(|n| *n >= 1.0).map(|n| n.min(100.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kde_says_if_things_move_and_how_far() {
        let file = "[General]\nAnimationDurationFactor=1\n\n[KDE]\nAnimationDurationFactor=0\nWheelScrollLines=5\n[Otro]\nWheelScrollLines=9\n";
        assert_eq!((kde_moves(file), kde_lines(file)), (Some(false), Some(5.0)));
        let file = "[KDE]\r\nAnimationDurationFactor = 0.5\r\nWheelScrollLines=0\r\n";
        assert_eq!((kde_moves(file), kde_lines(file)), (Some(true), None));
        assert_eq!((kde_moves("[KDE]\n"), kde_lines("")), (None, None));
    }

    #[test]
    fn the_answer_comes_out_of_its_envelopes() {
        let wrapped = Value::Value(Box::new(Value::Value(Box::new(Value::U32(2)))));
        assert_eq!(unwrapped(wrapped).and_then(|v| u32::try_from(v).ok()), Some(2));
        assert_eq!(unwrapped(Value::Bool(false)).and_then(|v| bool::try_from(v).ok()), Some(false));
        assert_eq!(unwrapped(Value::from("claro")).and_then(|v| u32::try_from(v).ok()), None);
    }

    /// Sin escritorio (las máquinas de GitHub) contesta igual, y pronto.
    #[test]
    fn it_always_answers() {
        let start = Instant::now();
        let first = taste();
        assert!(first.lines >= 1.0 && start.elapsed() < FIRST * 3, "{first:?}");
    }
}
