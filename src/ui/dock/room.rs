//! Cuentas de sitio: qué cabe, dónde queda la tarjeta y cuánto le toca a cada zona.

use eframe::egui::Rect;

use crate::core::interface::{Interface, PanelView, Zones};
use crate::ui::theme;
use super::{CARD_SHUT, GAP, MENU_OPEN, MENU_SHUT, PAD};

/// Lo que la página necesita: si no queda, lo que está siempre abierto se encoge.
const PAGE_MIN: f32 = 644.0;

/// Lo que cabe en una ventana de este ancho.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Fit {
    /// Ancho reservado al menú de pie y a la tarjeta (0 si no llevan sitio propio).
    pub(super) menu: f32,
    pub(super) card: f32,
    pub(super) names: bool,
    pub(super) card_open: bool,
}

pub(super) fn fit(i: &Interface, width: f32, card_away: bool) -> Fit {
    let has_card = i.panel != PanelView::Hidden && !card_away;
    let shut = if has_card { PAD + CARD_SHUT } else { 0.0 };
    let beside = i.menu.beside();
    // Acostado, el sitio de los nombres se mira al dibujarlo.
    let names = i.names && (!beside || width - MENU_OPEN - shut >= PAGE_MIN);
    let menu = match (beside, names) {
        (false, _) => 0.0,
        (true, false) => MENU_SHUT,
        (true, true) => MENU_OPEN,
    };
    let card_open = has_card && i.panel == PanelView::Always && width - menu - PAD - i.panel_width >= PAGE_MIN;
    Fit { menu, card: if card_open { PAD + i.panel_width } else { shut }, names, card_open }
}

/// Dónde se suelta la tarjeta: a qué lado y a qué altura (parte del sitio libre).
pub(super) fn docked(card: Rect, body: Rect) -> (bool, f32) {
    let room = body.height() - card.height() - 2.0 * PAD;
    let y = if room > 0.0 { ((card.top() - body.top() - PAD) / room).clamp(0.0, 1.0) } else { 0.0 };
    (card.center().x > body.center().x, y)
}

/// Dónde empiezan las pestañas acostadas. `anchor`: la que se señaló y su sitio, que no
/// se mueve al abrirse las demás.
pub(super) fn tabs_start(widths: &[f32], anchor: Option<(usize, f32)>, center: f32, limits: (f32, f32)) -> f32 {
    let total = widths.iter().sum::<f32>() + GAP * (widths.len().max(1) - 1) as f32;
    let start = match anchor {
        Some((i, x)) => x - widths[..i].iter().sum::<f32>() - GAP * i as f32,
        None => center - total / 2.0,
    };
    start.min(limits.1 - total).max(limits.0)
}

/// «Desde», «Hacia» o «Discos», con lo que mide.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Part {
    /// Su puesto en `Zones`.
    pub(super) index: usize,
    /// Alto de todo su contenido y de una sola fila (su mínimo).
    pub(super) content: f32,
    pub(super) row: f32,
    /// Lo que se ve sin desplazar.
    pub(super) shown: f32,
}

pub(super) const TITLE_H: f32 = theme::ROW_H;

/// Línea entre dos zonas: se arrastra para cambiar el alto de la de arriba.
pub(super) const LINE_H: f32 = 16.0;

/// Alto que ocupan las zonas, con sus títulos y líneas.
pub(super) fn total(parts: &[Part]) -> f32 {
    parts.iter().map(|p| TITLE_H + p.shown).sum::<f32>() + LINE_H * parts.len().saturating_sub(1) as f32
}

/// Reparte `room` entre las zonas: todas enseñan al menos una fila, luego mandan las que
/// tienen un alto elegido, y el resto se reparte a partes iguales entre las demás.
pub(super) fn share(parts: &mut [Part], set: &Zones, room: f32) {
    let fixed = TITLE_H * parts.len() as f32 + LINE_H * parts.len().saturating_sub(1) as f32;
    let least: f32 = parts.iter().map(|p| p.row.min(p.content)).sum();
    let mut left = (room - fixed - least).max(0.0);
    let squeeze = ((room - fixed) / least.max(1.0)).clamp(0.0, 1.0);
    for p in parts.iter_mut() {
        p.shown = p.row.min(p.content) * squeeze;
        if let Some(h) = set[p.index] {
            let more = (h.min(p.content) - p.shown).clamp(0.0, left);
            p.shown += more;
            left -= more;
        }
    }
    let mut free: Vec<&mut Part> = parts.iter_mut().filter(|p| set[p.index].is_none()).collect();
    free.sort_by(|a, b| (a.content - a.shown).total_cmp(&(b.content - b.shown)));
    let count = free.len();
    for (n, p) in free.into_iter().enumerate() {
        let more = (p.content - p.shown).clamp(0.0, left / (count - n) as f32);
        p.shown += more;
        left -= more;
    }
}

/// Columna de `width` pegada a un lado de `body`, a `off` del borde.
pub(super) fn beside(body: Rect, right: bool, off: f32, width: f32) -> Rect {
    let left = if right { body.right() - off - width } else { body.left() + off };
    Rect::from_x_y_ranges(left..=left + width, body.y_range())
}
