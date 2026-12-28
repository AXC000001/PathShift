//! Velocidad y tiempo restante de una copia, según lo de los últimos segundos: con la media desde el
//! principio, un montón de archivos pequeños al empezar engaña hasta el final.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use crate::core::human_bytes;
use crate::tr;

/// Lo que se mira hacia atrás.
const WINDOW: Duration = Duration::from_secs(20);
/// Cada cuánto se apunta, y cada cuánto cambia el texto: más seguido no se puede leer.
const EVERY: Duration = Duration::from_secs(1);

pub struct Rate {
    seen: VecDeque<(Instant, u64)>,
    shown: Option<(Instant, String)>,
}

impl Default for Rate {
    fn default() -> Self {
        Self { seen: VecDeque::from([(Instant::now(), 0)]), shown: None }
    }
}

impl Rate {
    /// « · 85.3 MB/s · quedan ~2 min». Vacío durante los primeros segundos, cuando la velocidad
    /// todavía no es fiable, y si no avanza nada.
    pub fn text(&mut self, copied: u64, total: u64) -> String {
        self.text_at(Instant::now(), copied, total)
    }

    fn text_at(&mut self, now: Instant, copied: u64, total: u64) -> String {
        if let Some((_, text)) = self.shown.as_ref().filter(|(at, _)| now < *at + EVERY) {
            return text.clone();
        }
        self.seen.push_back((now, copied));
        // Queda uno de antes de la ventana, para medirla entera.
        while self.seen.get(1).is_some_and(|(at, _)| now.duration_since(*at) >= WINDOW) {
            self.seen.pop_front();
        }
        let (from, before) = self.seen[0];
        let (secs, bytes) = (now.duration_since(from).as_secs_f64(), copied.saturating_sub(before));
        if secs < 2.0 || bytes == 0 {
            if secs >= 2.0 {
                self.shown = Some((now, String::new()));
            }
            return String::new();
        }
        let speed = bytes as f64 / secs;
        let left = (total.saturating_sub(copied) as f64 / speed).ceil() as u64;
        let text = tr!(" · {}/s · quedan {}", " · {}/s · {} left", human_bytes(speed as u64), human_duration(left));
        self.shown = Some((now, text.clone()));
        text
    }
}

/// «~45 s», «~3 min», «~1 h 20 min» (redondeando hacia arriba).
fn human_duration(secs: u64) -> String {
    if secs < 60 {
        format!("~{} s", secs.max(1))
    } else if secs < 3600 {
        format!("~{} min", secs.div_ceil(60))
    } else {
        let mins = secs.div_ceil(60);
        format!("~{} h {} min", mins / 60, mins % 60)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MB: u64 = 1024 * 1024;

    fn rate() -> (Rate, impl Fn(u64) -> Instant) {
        let rate = Rate::default();
        let start = rate.seen[0].0;
        (rate, move |s| start + Duration::from_secs(s))
    }

    #[test]
    fn it_waits_a_moment_then_estimates_time_left() {
        let (mut r, at) = rate();
        assert_eq!(r.text_at(at(1), 500, 1000), "");
        assert_eq!(r.text_at(at(5), 0, 1000), "");
        // 100 MB en 10 s = 10 MB/s; quedan 900 MB = 90 s = ~2 min.
        assert_eq!(r.text_at(at(10), 100 * MB, 1000 * MB), " · 10.0 MB/s · quedan ~2 min");
        assert_eq!(human_duration(0), "~1 s");
        assert_eq!(human_duration(59), "~59 s");
        assert_eq!(human_duration(61), "~2 min");
        assert_eq!(human_duration(3600), "~1 h 0 min");
        assert_eq!(human_duration(4801), "~1 h 21 min");
    }

    #[test]
    fn a_slow_start_is_forgotten() {
        let (mut r, at) = rate();
        // Un minuto a 1 MB/s y luego a 100: con la media de siempre diría 21 MB/s.
        (1..=60).for_each(|s| drop(r.text_at(at(s), s * MB, 10_000 * MB)));
        let mut last = String::new();
        for s in 1..=25 {
            last = r.text_at(at(60 + s), (60 + s * 100) * MB, 10_000 * MB);
        }
        assert_eq!(last, " · 100.0 MB/s · quedan ~2 min");
        // El texto no baila: dentro del mismo segundo no cambia.
        assert_eq!(r.text_at(at(85) + Duration::from_millis(500), 9_000 * MB, 10_000 * MB), last);
        // Si se para del todo, no promete nada.
        (86..=110).for_each(|s| last = r.text_at(at(s), 2560 * MB, 10_000 * MB));
        assert_eq!(last, "");
    }
}
