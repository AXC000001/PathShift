//! Efectos de movimiento de la interfaz: cuáles, cuánto y a qué velocidad. Se eligen en
//! Configuración, Efectos. Si Windows tiene las animaciones apagadas no se usa ninguno, pero
//! lo elegido se conserva (`ui/motion.rs`).

use serde::{Deserialize, Serialize};

/// Uno de los efectos.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fx {
    /// Deslizar, desplegar y aparecer.
    Base,
    /// La rueda del ratón desliza la página. Su intensidad es cuánto avanza cada giro.
    Scroll,
    /// Luz tenue que sigue al ratón en los recuadros.
    Light,
    /// Onda desde donde se pulsa.
    Wave,
    /// Lo que se pulsa se hunde y vuelve pasándose un poco.
    Bounce,
    /// Las ventanas crecen al abrirse.
    Window,
    /// Las páginas se acercan al cambiar.
    Page,
    /// La interfaz cambia de tamaño poco a poco.
    Zoom,
}

impl Fx {
    pub const ALL: [Fx; 8] = [Fx::Base, Fx::Scroll, Fx::Light, Fx::Wave, Fx::Bounce, Fx::Window, Fx::Page, Fx::Zoom];
}

/// Límites de los deslizadores, en %.
pub const STRENGTH: (u16, u16) = (25, 200);
pub const SPEED: (u16, u16) = (50, 200);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Effect {
    pub on: bool,
    /// Cuánto se nota, en %.
    pub strength: u16,
    /// En %: más es más rápido.
    pub speed: u16,
}

impl Default for Effect {
    fn default() -> Self {
        Self { on: true, strength: 100, speed: 100 }
    }
}

const OFF: Effect = Effect { on: false, strength: 100, speed: 100 };

const fn on(strength: u16, speed: u16) -> Effect {
    Effect { on: true, strength, speed }
}

/// Todos. De fábrica, «Equilibrado».
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Effects {
    pub base: Effect,
    pub scroll: Effect,
    pub light: Effect,
    pub wave: Effect,
    pub bounce: Effect,
    pub window: Effect,
    pub page: Effect,
    pub zoom: Effect,
}

/// Estilos ya hechos.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Preset {
    Off,
    Calm,
    Balanced,
    Lively,
}

impl Preset {
    pub const ALL: [Preset; 4] = [Preset::Off, Preset::Calm, Preset::Balanced, Preset::Lively];

    pub fn effects(self) -> Effects {
        match self {
            Preset::Off => Effects { base: OFF, scroll: OFF, light: OFF, wave: OFF, bounce: OFF, window: OFF, page: OFF, zoom: OFF },
            Preset::Calm => Effects { base: on(70, 120), scroll: on(100, 130), light: OFF, wave: OFF, bounce: OFF, window: on(50, 120), page: on(50, 120), zoom: on(100, 120) },
            Preset::Balanced => Effects::default(),
            Preset::Lively => Effects {
                base: on(130, 90),
                scroll: on(120, 80),
                light: on(170, 100),
                wave: on(160, 90),
                bounce: on(180, 90),
                window: on(150, 90),
                page: on(150, 90),
                zoom: on(100, 90),
            },
        }
    }
}

impl Effects {
    pub fn get(&self, fx: Fx) -> Effect {
        let mut all = *self;
        *all.get_mut(fx)
    }

    pub fn get_mut(&mut self, fx: Fx) -> &mut Effect {
        match fx {
            Fx::Base => &mut self.base,
            Fx::Scroll => &mut self.scroll,
            Fx::Light => &mut self.light,
            Fx::Wave => &mut self.wave,
            Fx::Bounce => &mut self.bounce,
            Fx::Window => &mut self.window,
            Fx::Page => &mut self.page,
            Fx::Zoom => &mut self.zoom,
        }
    }

    /// El estilo que es, o `None` si se ajustó a mano.
    pub fn preset(&self) -> Option<Preset> {
        Preset::ALL.into_iter().find(|p| p.effects() == *self)
    }

    /// Dentro de los límites, por si el archivo se tocó a mano.
    pub fn sane(mut self) -> Self {
        for fx in Fx::ALL {
            let e = self.get_mut(fx);
            e.strength = e.strength.clamp(STRENGTH.0, STRENGTH.1);
            e.speed = e.speed.clamp(SPEED.0, SPEED.1);
        }
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_style_is_recognized_and_within_limits() {
        for p in Preset::ALL {
            assert_eq!(p.effects().preset(), Some(p));
            assert_eq!(p.effects().sane(), p.effects());
        }
        assert_eq!(Effects::default().preset(), Some(Preset::Balanced));
        let mut own = Effects::default();
        own.wave.strength = 105;
        assert_eq!(own.preset(), None);
    }

    #[test]
    fn a_partial_or_odd_file_is_read() {
        let e: Effects = serde_json::from_str(r#"{"light":{"on":false},"wave":{"strength":9000,"speed":1}}"#).unwrap();
        let e = e.sane();
        assert!(!e.light.on && e.base.on);
        assert_eq!((e.wave.strength, e.wave.speed), (200, 50));
    }
}
