//! Qué se abre al pasar el ratón y cuándo: una sola cosa a la vez.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Zone {
    Menu,
    Card,
}

/// Qué está abierto por tener el ratón (o el teclado) encima.
#[derive(Default)]
pub(super) struct Attention {
    pub(super) open: Option<Zone>,
    /// A qué se quiere cambiar y cuándo.
    wish: Option<(Option<Zone>, f64)>,
    /// Se cerró a propósito con el ratón encima: no se abre hasta que salga.
    dismissed: Option<Zone>,
}

impl Attention {
    pub(super) fn dismiss(&mut self, zone: Zone) {
        *self = Self { dismissed: Some(zone), ..Self::default() };
    }

    /// `hold`: hay algo a medias (se está arrastrando un borde), no cambies nada.
    /// Devuelve los segundos que faltan para el próximo cambio.
    pub(super) fn step(&mut self, now: f64, under: Option<Zone>, hold: bool) -> Option<f64> {
        let under = if under.is_some() && under == self.dismissed {
            None
        } else {
            self.dismissed = None;
            under
        };
        if hold || under == self.open {
            self.wish = None;
            return None;
        }
        // Cruzar el menú de paso no lo abre, y salirse un píxel no lo cierra.
        let wait = match under {
            Some(Zone::Card) => 0.15,
            Some(_) => 0.22,
            None => 0.38,
        };
        let due = match self.wish {
            Some((zone, due)) if zone == under => due,
            _ => now + wait,
        };
        if now >= due {
            self.open = under;
            self.wish = None;
            return None;
        }
        self.wish = Some((under, due));
        Some(due - now)
    }
}
