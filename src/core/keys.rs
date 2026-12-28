//! Las teclas de la app. Todas se pueden cambiar menos Ctrl + V y Esc, que son de Windows.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Lo que se puede hacer con una combinación.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Act {
    Move,
    LinkOnly,
    Links,
    Find,
    Settings,
    /// Enseñar o guardar los atajos y discos.
    Panel,
    Bigger,
    Smaller,
    /// Tamaño normal.
    Normal,
    Help,
}

impl Act {
    /// Las páginas, en el orden del menú.
    pub const PAGES: [Act; 5] = [Act::Move, Act::LinkOnly, Act::Links, Act::Find, Act::Settings];
    pub const VIEW: [Act; 5] = [Act::Panel, Act::Bigger, Act::Smaller, Act::Normal, Act::Help];

    pub fn all() -> impl Iterator<Item = Act> {
        Self::PAGES.into_iter().chain(Self::VIEW)
    }

    fn factory(self) -> Combo {
        let ctrl = |key: &str| Combo { ctrl: true, alt: false, shift: false, key: key.into() };
        match self {
            Act::Move => ctrl("1"),
            Act::LinkOnly => ctrl("2"),
            Act::Links => ctrl("3"),
            Act::Find => ctrl("4"),
            Act::Settings => ctrl("5"),
            Act::Panel => ctrl("B"),
            Act::Bigger => ctrl("Plus"),
            Act::Smaller => ctrl("Minus"),
            Act::Normal => ctrl("0"),
            Act::Help => Combo { ctrl: false, ..ctrl("F1") },
        }
    }
}

/// Combinación de teclas. `key`: el nombre que le da egui.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Combo {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub key: String,
}

/// Lo que ya usan los campos de texto.
const TAKEN: [&str; 10] = ["A", "C", "H", "K", "U", "V", "W", "X", "Y", "Z"];

impl Combo {
    /// Lo que se acaba de pulsar. El + y el − están en sitios distintos según el teclado, a
    /// veces con Mayús: cuentan igual.
    pub fn pressed(ctrl: bool, alt: bool, shift: bool, key: &str) -> Self {
        let key = if key == "Equals" { "Plus" } else { key };
        Self { ctrl, alt, shift: shift && !is_sign(key), key: key.to_owned() }
    }

    /// Si no estorba al escribir ni pisa lo de Windows. Ctrl + Alt es AltGr: escribe símbolos.
    pub fn is_free(&self) -> bool {
        let function = self.key.len() > 1 && self.key.starts_with('F') && self.key[1..].bytes().all(|b| b.is_ascii_digit());
        let letter = is_sign(&self.key) || self.key.len() == 1 && self.key.bytes().all(|b| b.is_ascii_alphanumeric());
        let taken = self.ctrl && TAKEN.contains(&self.key.as_str());
        let closes = self.alt && self.key == "F4";
        (function || letter && self.ctrl != self.alt) && !taken && !closes && !(self.ctrl && self.alt)
    }

    /// «Ctrl + Mayús + B». `shift`: cómo se llama esa tecla en el idioma actual.
    pub fn text(&self, shift: &str) -> String {
        let key = match self.key.as_str() {
            "Plus" => "+",
            "Minus" => "−",
            key => key,
        };
        let parts = [(self.ctrl, "Ctrl"), (self.alt, "Alt"), (self.shift, shift), (true, key)];
        parts.iter().filter(|p| p.0).map(|p| p.1).collect::<Vec<_>>().join(" + ")
    }
}

fn is_sign(key: &str) -> bool {
    matches!(key, "Plus" | "Minus")
}

/// Las teclas elegidas. Solo se guardan las que se cambiaron.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(transparent)]
pub struct Keys(BTreeMap<Act, Combo>);

impl Keys {
    pub fn get(&self, act: Act) -> Combo {
        self.0.get(&act).cloned().unwrap_or_else(|| act.factory())
    }

    /// Qué hace esa combinación.
    pub fn act(&self, combo: &Combo) -> Option<Act> {
        Act::all().find(|a| self.get(*a) == *combo)
    }

    /// Cambia una tecla. Si ya es de otra cosa, no se toca nada y dice de cuál.
    pub fn set(&mut self, act: Act, combo: Combo) -> Result<(), Act> {
        match self.act(&combo) {
            Some(other) if other != act => return Err(other),
            _ => {}
        }
        if combo == act.factory() {
            self.0.remove(&act);
        } else {
            self.0.insert(act, combo);
        }
        Ok(())
    }

    /// Por si el archivo se tocó a mano: ni teclas que estorben ni dos cosas con la misma.
    pub fn sane(mut self) -> Self {
        self.0.retain(|_, combo| combo.is_free());
        if Act::all().any(|a| self.act(&self.get(a)) != Some(a)) {
            self.0.clear();
        }
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn combo(ctrl: bool, alt: bool, shift: bool, key: &str) -> Combo {
        Combo::pressed(ctrl, alt, shift, key)
    }

    #[test]
    fn a_combo_cannot_get_in_the_way() {
        let free = |ctrl, alt, shift, key| combo(ctrl, alt, shift, key).is_free();
        assert!(Act::all().all(|a| Keys::default().get(a).is_free()));
        assert!(free(true, false, true, "B") && free(false, true, false, "D") && free(false, false, false, "F6"));
        assert!(!free(false, false, false, "B") && !free(false, false, true, "B"), "se dispararía al escribir");
        assert!(!free(false, false, false, "Plus"), "también es escribir");
        assert!(!free(true, false, false, "C") && !free(true, false, true, "Z"));
        assert!(!free(true, true, false, "Q"), "AltGr");
        assert!(!free(false, true, false, "F4") && !free(true, false, false, "Space") && !free(true, false, false, "Escape"));
        assert_eq!(combo(true, false, true, "B").text("Mayús"), "Ctrl + Mayús + B");
        assert_eq!(combo(true, false, true, "Equals"), Act::Bigger.factory(), "el + de un teclado inglés");
    }

    #[test]
    fn two_things_never_share_a_key() {
        let mut k = Keys::default();
        assert_eq!(k.set(Act::Panel, combo(true, false, false, "3")), Err(Act::Links));
        assert_eq!(k, Keys::default());
        let new = combo(true, false, false, "J");
        assert_eq!(k.set(Act::Panel, new.clone()), Ok(()));
        assert_eq!((k.act(&new), k.act(&Act::Panel.factory())), (Some(Act::Panel), None));
        // La que quedó libre se puede usar, y volver a la de fábrica no guarda nada.
        assert_eq!(k.set(Act::Find, Act::Panel.factory()), Ok(()));
        assert_eq!(k.clone().sane(), k);
        assert_eq!(k.set(Act::Find, Act::Find.factory()), Ok(()));
        assert_eq!(k.set(Act::Panel, Act::Panel.factory()), Ok(()));
        assert_eq!(k, Keys::default());
    }

    #[test]
    fn odd_files_are_brought_back() {
        let read = |s: &str| serde_json::from_str::<Keys>(s).unwrap().sane();
        let c = r#""ctrl":true,"alt":false,"shift":false"#;
        assert_eq!(read(&format!(r#"{{"Panel":{{{c},"key":"C"}}}}"#)), Keys::default(), "Ctrl + C es copiar");
        assert_eq!(read(&format!(r#"{{"Panel":{{{c},"key":"1"}}}}"#)), Keys::default(), "repetida");
        assert_eq!(read(&format!(r#"{{"Panel":{{{c},"key":"J"}}}}"#)).get(Act::Panel).key, "J");
    }
}
