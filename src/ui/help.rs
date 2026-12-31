//! La Ayuda (Configuración, Ayuda) y el «¿Por qué?» de cada error. Lo que dicen, en `help_texts`.

use eframe::egui;
use egui_phosphor::regular as icon;

use super::help_texts::{Fault, Question, Two, BASICS, FAULTS, KEYS, LINKS, MOVING};
use super::theme;
use crate::tr;
use crate::core::cause::{codes_in, Cause};
use crate::core::i18n::{is_en, t, SYSTEM};
use crate::core::report;

#[derive(Default)]
pub struct HelpState {
    search: String,
    /// El grupo abierto, y dentro de él lo que se está leyendo.
    group: Option<usize>,
    item: Option<(usize, usize)>,
}

fn say(text: Two) -> &'static str {
    if is_en() { text.1 } else { text.0 }
}

/// Lo que explica un mensaje, si se reconoce.
fn about(msg: &str) -> Option<&'static Fault> {
    let causes: Vec<Cause> = codes_in(msg).filter_map(Cause::of_code).collect();
    FAULTS.iter().find(|f| f.marks.iter().any(|m| msg.contains(m)) || f.cause.is_some_and(|c| causes.contains(&c)))
}

/// «¿Por qué?» debajo de un error: se abre ahí mismo, sin cambiar de página.
pub fn why(ui: &mut egui::Ui, msg: &str) {
    if let Some(fault) = about(msg) {
        unfolding(ui, fault, t("¿Por qué?", "Why?"), &[msg]);
    }
}

/// Un mensaje que sale abriéndose y se va plegándose, con su «¿Por qué?» si `now` lo pide (el `true`).
/// Hay que llamarlo siempre, también con `None`. `gap`: el aire de antes y de después.
pub fn notice(ui: &mut egui::Ui, id: impl std::hash::Hash, now: Option<(egui::Color32, &str, bool)>, gap: (f32, f32)) {
    #[derive(Clone, Default, PartialEq)]
    struct Said {
        color: egui::Color32,
        text: String,
        why: bool,
    }
    let id = ui.id().with(("notice", id));
    let pass = ui.ctx().cumulative_pass_nr();
    let (mut turn, seen, old) = ui.data(|d| d.get_temp::<(u32, u64, Said)>(id)).unwrap_or_default();
    let new = now.map(|(color, text, why)| Said { color, text: text.to_owned(), why });
    if pass > seen + 1 {
        // Hacía rato que no se dibujaba (otra página, una operación): lo de entonces no se cierra ahora,
        // y lo que ya se había leído no vuelve a salir.
        turn += 1;
        if new.as_ref() != Some(&old) {
            theme::ease(ui, ui.id().with(("unfold", (id, turn))), false, theme::OPENING);
        }
    }
    let open = new.is_some();
    let said = new.unwrap_or(old);
    theme::unfold_still(ui, (id, turn), open, |ui| {
        ui.add_space(gap.0);
        theme::status(ui, said.color, &said.text);
        if said.why {
            why(ui, &said.text);
        }
        ui.add_space(gap.1);
    });
    ui.data_mut(|d| d.insert_temp(id, (turn, pass, said)));
}

/// Lo mismo para varios errores: uno por causa, con su nombre si hay más de una.
pub fn why_all<'a>(ui: &mut egui::Ui, msgs: impl Iterator<Item = &'a str>) {
    let mut faults: Vec<(&'static Fault, Vec<&str>)> = Vec::new();
    for msg in msgs {
        let Some(fault) = about(msg) else { continue };
        match faults.iter_mut().find(|(f, _)| f.title == fault.title) {
            Some((_, all)) => all.push(msg),
            None => faults.push((fault, vec![msg])),
        }
    }
    for (fault, msgs) in &faults {
        unfolding(ui, fault, if faults.len() == 1 { t("¿Por qué?", "Why?") } else { say(fault.title) }, msgs);
    }
}

fn unfolding(ui: &mut egui::Ui, fault: &'static Fault, name: &str, msgs: &[&str]) {
    let id = ui.id().with(("why", fault.title.0));
    let open = ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
    // Debajo del texto del error, no de su icono.
    let left = theme::ICON + ui.spacing().item_spacing.x;
    egui::Frame::none().inner_margin(egui::Margin { left, ..Default::default() }).show(ui, |ui| ui.vertical(|ui| {
        let text = if open { t("Ocultar explicación", "Hide explanation") } else { name };
        if ui.add(theme::quiet(text)).clicked() {
            ui.data_mut(|d| d.insert_temp(id, !open));
        }
        theme::unfold(ui, id, open, |ui| {
            explain(ui, fault);
            copy_report(ui, id.with("report"), fault, msgs);
        });
    }));
}

/// «Copiar informe»: para pedir ayuda sin enseñar rutas ni nombres. Dice «Copiado» un momento.
fn copy_report(ui: &mut egui::Ui, id: egui::Id, fault: &Fault, msgs: &[&str]) {
    let now = ui.input(|i| i.time);
    let done = ui.data(|d| d.get_temp::<f64>(id)).is_some_and(|at| now - at < 2.0);
    let text = if done { t("Copiado", "Copied") } else { t("Copiar informe", "Copy report") };
    let hint = tr!("Para pedir ayuda: versión, {SYSTEM} y la causa. Sin rutas ni nombres.", "To ask for help: version, {SYSTEM} and the cause. No paths or names.");
    if ui.add(theme::quiet(text)).on_hover_text(hint).clicked() {
        let report = report::text(say(fault.title), msgs);
        ui.output_mut(|o| o.copied_text = report);
        ui.data_mut(|d| d.insert_temp(id, now));
        ui.ctx().request_repaint_after(std::time::Duration::from_secs(2));
    }
}

/// Qué pasó, tus datos y qué hacer.
fn explain(ui: &mut egui::Ui, fault: &Fault) {
    let parts = [
        (t("Qué pasó", "What happened"), fault.what),
        (t("Tus datos", "Your data"), fault.data),
        (t("Qué hacer", "What to do"), fault.todo),
    ];
    for (name, text) in parts {
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.label(egui::RichText::new(name).font(theme::strong_font(theme::SIZE_SMALL)).color(theme::colors().text));
            theme::help(ui, say(text));
        });
    }
}

/// Una entrada de la Ayuda.
#[derive(Clone, Copy)]
enum Entry {
    Ask(&'static Question),
    Fault(&'static Fault),
}

impl Entry {
    fn title(self) -> &'static str {
        match self {
            Entry::Ask(q) => say(q.ask),
            Entry::Fault(f) => say(f.title),
        }
    }

    /// Todo lo que se busca en ella: también los propios mensajes de error.
    fn words(self) -> String {
        let mut out = match self {
            Entry::Ask(q) => [say(q.ask), say(q.answer)].join(" "),
            Entry::Fault(f) => [say(f.title), say(f.what), say(f.data), say(f.todo)].join(" "),
        };
        if let Entry::Fault(f) = self {
            for mark in f.marks {
                out.push(' ');
                out.push_str(mark);
            }
            for code in f.cause.into_iter().flat_map(Cause::codes) {
                out.push_str(&format!(" os error {code})"));
            }
        }
        plain(&out)
    }

    fn show(self, ui: &mut egui::Ui) {
        match self {
            Entry::Ask(q) => theme::help(ui, say(q.answer)),
            Entry::Fault(f) => explain(ui, f),
        }
    }
}

/// Sin mayúsculas ni acentos, para buscar.
pub fn plain(text: &str) -> String {
    text.to_lowercase()
        .chars()
        .map(|c| match c {
            'á' => 'a',
            'é' => 'e',
            'í' => 'i',
            'ó' => 'o',
            'ú' | 'ü' => 'u',
            c => c,
        })
        .collect()
}

fn groups() -> [(&'static str, &'static str, Vec<Entry>); 5] {
    let ask = |list: &'static [Question]| list.iter().map(Entry::Ask).collect();
    [
        (icon::QUESTION, t("Lo básico", "The basics"), ask(BASICS)),
        (icon::ARROW_RIGHT, t("Mover", "Moving"), ask(MOVING)),
        (icon::LINK, t("Mis enlaces", "My links"), ask(LINKS)),
        (icon::WARNING_CIRCLE, t("Errores", "Errors"), FAULTS.iter().filter(|f| f.is_here()).map(Entry::Fault).collect()),
        (icon::KEYBOARD, t("Teclado", "Keyboard"), ask(KEYS)),
    ]
}

/// Las que tienen todas las palabras, con su sitio (grupo y número).
fn found(search: &str) -> Vec<((usize, usize), Entry)> {
    let search = plain(search);
    let words: Vec<&str> = search.split_whitespace().collect();
    let all = groups().into_iter().enumerate().flat_map(|(g, (_, _, list))| list.into_iter().enumerate().map(move |(n, e)| ((g, n), e)));
    all.filter(|(_, e)| {
        let text = e.words();
        words.iter().all(|w| text.contains(w))
    })
    .collect()
}

pub fn show(ui: &mut egui::Ui, st: &mut HelpState) {
    theme::card(ui, None, |ui| {
        let hint = t("Busca una pregunta o pega aquí un error", "Search for a question or paste an error here");
        let field = egui::TextEdit::singleline(&mut st.search).hint_text(hint).vertical_align(egui::Align::Center).margin(egui::vec2(12.0, 0.0));
        theme::field(ui, egui::vec2(ui.available_width(), theme::CONTROL_H), field);
    });
    ui.add_space(theme::GAP);
    if !st.search.trim().is_empty() {
        // Un error pegado entero lleva rutas que aquí no están: se reconoce por su texto.
        let mut list = found(&st.search);
        if list.is_empty() {
            list.extend(about(&st.search).map(|f| ((usize::MAX, 0), Entry::Fault(f))));
        }
        theme::card(ui, None, |ui| {
            if list.is_empty() {
                theme::help(ui, t("Nada con esas palabras. Prueba con una sola.", "Nothing with those words. Try just one."));
            }
            entries(ui, &list, &mut st.item);
        });
        return;
    }
    for (g, (glyph, name, list)) in groups().into_iter().enumerate() {
        if g > 0 {
            ui.add_space(8.0);
        }
        theme::card(ui, None, |ui| {
            let open = st.group == Some(g);
            let many = list.len().to_string();
            let right = |ui: &mut egui::Ui| {
                ui.label(egui::RichText::new(many).color(theme::colors().text_weak));
            };
            let head = |ui: &mut egui::Ui| theme::fold_row(ui, ("group", g), Some(open), name, (theme::colors().accent_hover, glyph), right, |ui| _ = ui.label(name));
            let list: Vec<_> = list.into_iter().enumerate().map(|(n, e)| ((g, n), e)).collect();
            let pressed = theme::pinned(ui, ("group", g), open, 8.0, head, |ui| {
                ui.add_space(8.0);
                theme::divider(ui);
                entries(ui, &list, &mut st.item);
            });
            if pressed {
                st.group = (!open).then_some(g);
                st.item = None;
            }
        });
    }
}

/// Las entradas, una debajo de otra; solo se lee una a la vez.
fn entries(ui: &mut egui::Ui, list: &[((usize, usize), Entry)], reading: &mut Option<(usize, usize)>) {
    for (i, (at, entry)) in list.iter().enumerate() {
        if i > 0 {
            theme::divider(ui);
        }
        let open = *reading == Some(*at);
        let glyph = if matches!(entry, Entry::Ask(_)) { icon::QUESTION } else { icon::WARNING_CIRCLE };
        let pressed = theme::fold_row(ui, ("entry", at), Some(open), entry.title(), (theme::colors().text_weak, glyph), |_| {}, |ui| {
            theme::slide(ui, entry.title());
        });
        if pressed {
            *reading = (!open).then_some(*at);
        }
        theme::unfold(ui, ("entry", at), open, |ui| {
            egui::Frame::none().inner_margin(egui::Margin { left: 44.0, right: 12.0, top: 8.0, bottom: 8.0 }).show(ui, |ui| entry.show(ui));
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::i18n::os;
    use std::path::Path;

    /// Un fotograma con `now` encima de una lista larga: el alto de lo que ocupa el mensaje, y cuánto ha bajado la lista.
    fn with_notice(ctx: &egui::Context, time: f64, drawn: bool, now: Option<&str>) -> (f32, f32) {
        let mut got = (0.0, 0.0);
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(600.0, 400.0))),
            time: Some(time),
            ..Default::default()
        };
        let _ = ctx.run(input, |ctx| {
            egui::CentralPanel::default().frame(egui::Frame::none()).show(ctx, |ui| {
                if drawn {
                    notice(ui, "prueba", now.map(|m| (egui::Color32::RED, m, false)), (0.0, 8.0));
                }
                got.0 = ui.cursor().top();
                let area = egui::ScrollArea::vertical();
                let area = if time < 0.05 { area.vertical_scroll_offset(300.0) } else { area };
                let list = area.show(ui, |ui| ui.allocate_space(egui::vec2(100.0, 3000.0)));
                got.1 = list.state.offset.y;
            });
        });
        got
    }

    #[test]
    fn a_message_unfolds_and_folds_without_moving_the_page() {
        let ctx = egui::Context::default();
        let mut time = 0.0;
        let mut run = |frames: usize, drawn: bool, now: Option<&str>| -> Vec<(f32, f32)> {
            (0..frames).map(|_| { time += 0.03; with_notice(&ctx, time, drawn, now) }).collect()
        };
        run(3, true, None);
        let opening = run(20, true, Some("Hecho"));
        let open = opening[19].0;
        assert!(open > 15.0 && opening.iter().any(|h| h.0 > 1.0 && h.0 < open - 1.0), "{opening:?}");
        assert!(opening.iter().all(|h| h.1 == 300.0), "{opening:?}");
        let closing = run(20, true, None);
        assert!(closing.iter().any(|h| h.0 > 1.0 && h.0 < open - 1.0) && closing[19].0 == 0.0, "{closing:?}");
        assert!(closing.windows(2).all(|w| w[1].0 <= w[0].0 + 0.1), "{closing:?}");
        // Tras un rato en otra página: el mismo ya está abierto, uno que ya se quitó no vuelve y uno nuevo se abre.
        run(20, true, Some("Hecho"));
        run(3, false, None);
        assert_eq!(run(2, true, Some("Hecho"))[1].0, open);
        run(3, false, None);
        assert!(run(5, true, None).iter().all(|h| h.0 == 0.0));
        run(3, false, None);
        let new = run(20, true, Some("Otro"));
        assert!(new[1].0 < open - 1.0 && new[19].0 == open, "{new:?}");
    }

    /// Textos que no son un error: nombres, pasos, avisos de que todo va bien y envoltorios
    /// (`{e}`) cuya causa ya se explica. Uno nuevo del motor hay que ponerlo aquí o en la Ayuda.
    const NOT_ERRORS: &[&str] = &[
        "Carpeta maestra", "Carpetas de {name}", "{e} (la carpeta quedó en {})", "{before} | reversión: {e}",
        "planificada", "crear carpeta de destino", "copiar", "verificar copia", "renombrar copia", "mover", "apartar original", "crear enlace", "verificar enlace",
        "completada", "revertida", "reversión fallida", "deshacer", "deshecha",
        "Sistema", "Flexible; puede pedir permiso", "El de siempre en Linux", "La recomendada para carpetas", "Solo archivos del mismo disco", "Enlace simbólico: ", "Junction: ", "Hardlink: ",
        "archivo", "archivos", "elemento", "elementos", "enlace interno", "enlaces internos", "origen", "destino",
        "Origen y destino están en el mismo disco", "Origen y destino son partes del mismo disco", "Origen: {} es una carpeta real.", "Destino: {} está libre.", "Permiso para crear symlinks: sí.",
        "Se pudo leer todo", "Contiene {} (p. ej.", "Espacio libre en destino", "Crear la carpeta", "Mover la carpeta, sin copiar", "Copiar {} ({})", "Comprobar la copia", "Mismos archivos y mismo tamaño.",
        "Apartar el original", "Poner el enlace ({})", "Comprobar el enlace", "Si falla, todo vuelve a su lugar.", "Borrar el original", "Para siempre, sin Papelera.",
        "Mandar el original a la Papelera", "Al vaciarla recuperas el espacio.", "Dejar el original de respaldo", "Hasta que pulses «Liberar».", "Mover con PathShift", "español",
        // El consejo de siempre antes de copiar.
        "Cierra la aplicación que usa", "Cierra las aplicaciones que usan",
        // Lo que se pidió, no un fallo.
        "Cancelada. No se movió nada.", "cancelada",
        // Se añade a cómo acabó: nada falló por eso.
        "Mientras tanto un programa creó una carpeta nueva", "Lo que hay en {} no se borró", "El disco de {} no está conectado, y puede quedar",
        // Lo que dice el acceso directo del menú Inicio.
        "Mueve carpetas a otro disco y deja un enlace",
        // El informe que se copia, no un fallo.
        "PathShift {VERSION}", "sí",
        // Lo que lee Linux sobre por qué no puede suspender la PC.
        "Está moviendo una carpeta",
        // Se explican solos: salen cuando no hay ventana donde abrir la Ayuda.
        "PathShift no pudo abrir su ventana", "PathShift tuvo un error",
        "Instálalo desde Windows Update", "Instala el que recomiende", "pulsa Ctrl + C aquí", "copia este texto y pégalo",
        // Trozos de una frase o de un consejo: el error que llevan delante ya se explica.
        "la PC", "Elige un disco NTFS.", "Elige un disco de Linux", "Elige otro lugar", "de Linux (ext4, btrfs…)",
        // Interfaz: cuentas y un botón apagado.
        "Desactivado: no se pudo abrir", "{bad} con problemas", "1 con problemas",
    ];

    /// `es` y `en` de cada `t("…", "…")` y `tr!("…", "…")` de un archivo, sin sus tests.
    fn pairs(source: &str) -> Vec<(String, String)> {
        let source = source.replace("\r\n", "\n");
        let source = source.split("#[cfg(test)]\nmod tests").next().unwrap();
        let code: String = source.lines().filter(|l| !l.trim_start().starts_with("//")).map(|l| format!("{l}\n")).collect();
        let mut out = Vec::new();
        for (at, open) in code.match_indices("tr!(").chain(code.match_indices("t(")) {
            let before = code[..at].chars().next_back();
            if before.is_some_and(|c| c.is_alphanumeric() || c == '_') {
                continue;
            }
            let Some((es, rest)) = literal(&code[at + open.len()..]) else { continue };
            let Some(rest) = rest.trim_start().strip_prefix(',') else { continue };
            if let Some((en, _)) = literal(rest) {
                out.push((es, en));
            }
        }
        out
    }

    /// El código sin lo de cada `os!(…)`: ahí ya se dice lo de cada sistema.
    fn without_os(source: &str) -> String {
        let (mut out, mut rest) = (String::new(), source);
        while let Some((before, inside)) = rest.split_once("os!(") {
            out.push_str(before);
            let (mut depth, mut quoted, mut raw, mut prev) = (1, false, false, ' ');
            let end = inside.char_indices().find(|&(_, c)| {
                match c {
                    '"' if !quoted => (quoted, raw) = (true, prev == 'r'),
                    '"' if raw || prev != '\\' => quoted = false,
                    '(' if !quoted => depth += 1,
                    ')' if !quoted => depth -= 1,
                    _ => {}
                }
                // Dos barras seguidas son una sola letra: la segunda no protege a la comilla.
                prev = if c == '\\' && prev == '\\' { ' ' } else { c };
                depth == 0
            });
            rest = &inside[end.expect("un `os!(` sin cerrar").0 + 1..];
        }
        out + rest
    }

    /// Lo que en Linux no existe o se llama de otra forma.
    const WINDOWS_WORDS: [&str; 15] = [
        "Windows", "NTFS", "AppData", "APPDATA", "Explorador", "File Explorer", "Papelera de reciclaje", "Recycle Bin", "Program Files", "Modo de desarrollador",
        "Developer Mode", "clic derecho", "right click", "administrador", "administrator",
    ];

    /// Textos con esas palabras que están bien, por cómo empiezan.
    const FINE_IN_LINUX: &[&str] = &[
        // Solo salen en Windows. Sus secciones de Configuración (`OFFERED`, `ASKS_PERMISSION`):
        "No se pudo cambiar el menú del Explorador", "Explorador de Windows", "«Mover con PathShift» al hacer clic derecho", "En Windows 11 sale en", "Una copia en marcha sigue sola",
        "Modo de desarrollador: ", "PathShift está abierto como administrador", "PathShift no está abierto como administrador", "\u{FFFD} Abrir Modo de desarrollador",
        "Configuración de Windows >", "Sin Modo de desarrollador: ",
        // El permiso de los symlinks, que en Linux no hace falta:
        "Sin permiso para crear symlinks.", "\u{FFFD} Para usar Symlink activa",
        // Y abrirse como administrador (`elevate::possible`):
        "Abierto como administrador: Windows", "No se pudo abrir como administrador", "{name} se abrió como administrador", "Abrir como administrador", "Windows te pedirá permiso.",
        "Responde a la pregunta de Windows.",
        // En Linux también es verdad.
        "Hay archivos del administrador", "Las junctions solo existen en Windows",
        // «Windows» son las ventanas, en inglés.
        "Ventanas y listas",
    ];

    /// Un texto que nombra algo de Windows va en `os!`, usa `{SYSTEM}` o `{BIN}`, o es de algo que en Linux no sale.
    #[test]
    fn linux_never_talks_about_windows() {
        let says = |s: &str| WINDOWS_WORDS.iter().any(|w| s.contains(w));
        let (mut wrong, mut used) = (Vec::new(), Vec::new());
        let files = ["core", "ui", ""].into_iter().flat_map(sources);
        for (file, source) in files.filter(|(f, _)| !["windows", "help", "i18n"].iter().any(|own| f.contains(own))) {
            for (es, en) in pairs(&without_os(&source)).into_iter().filter(|(es, en)| says(es) || says(en)) {
                match FINE_IN_LINUX.iter().find(|w| es.starts_with(**w)) {
                    Some(known) => used.push(*known),
                    None => wrong.push(format!("{file}: «{es}» / «{en}»")),
                }
            }
        }
        assert!(wrong.is_empty(), "en Linux se leería esto:\n{}", wrong.join("\n"));
        let unused: Vec<_> = FINE_IN_LINUX.iter().filter(|w| !used.contains(w)).collect();
        assert!(unused.is_empty(), "ya no están: {unused:?}");
    }

    /// Lo mismo con lo que dice la Ayuda, tal como se lee aquí. En Linux sí se habla del formato de los discos de Windows, de
    /// las junctions (por qué no sirven) y del administrador.
    #[test]
    fn the_help_talks_about_this_system() {
        let words: &[&str] = os!(&["Linux", "Wayland", "ext4"], &WINDOWS_WORDS);
        let asks = [BASICS, MOVING, LINKS, KEYS].into_iter().flatten().map(|q| vec![q.ask, q.answer]);
        let fine = ["Las junctions son de Windows", "Ese disco no admite enlaces", "Aviso: hay archivos del administrador", "Ese nombre no sirve"];
        let faults = FAULTS.iter().filter(|f| f.is_here() && (cfg!(windows) || !fine.contains(&f.title.0))).map(|f| vec![f.title, f.what, f.data, f.todo]);
        let wrong: Vec<_> = asks.chain(faults).filter(|all| all.iter().any(|(es, en)| words.iter().any(|w| es.contains(w) || en.contains(w)))).collect();
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    /// El literal con el que empieza `s`, ya sin sus barras, y lo que sigue.
    fn literal(s: &str) -> Option<(String, &str)> {
        let body = s.trim_start().strip_prefix('"')?;
        let (mut out, mut chars) = (String::new(), body.char_indices());
        while let Some((i, c)) = chars.next() {
            match c {
                '"' => return Some((out, &body[i + 1..])),
                '\\' => match chars.next()?.1 {
                    'n' => out.push('\n'),
                    // Una línea partida: lo que sigue empieza en la primera letra.
                    '\n' => {
                        let rest = chars.as_str().trim_start();
                        chars = {
                            let skip = body.len() - rest.len();
                            let mut it = body.char_indices();
                            while it.clone().next().is_some_and(|(n, _)| n < skip) {
                                it.next();
                            }
                            it
                        };
                    }
                    'u' => {
                        // Un icono: `\u{E4F8}`.
                        out.push('\u{FFFD}');
                        chars.by_ref().find(|(_, c)| *c == '}');
                    }
                    other => out.push(other),
                },
                c => out.push(c),
            }
        }
        None
    }

    /// Los textos de `dir` y, si no es la raíz, también los de sus carpetas.
    fn sources(dir: &str) -> Vec<(String, String)> {
        let depth = if dir.is_empty() { 1 } else { usize::MAX };
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let files = walkdir::WalkDir::new(root.join(dir)).max_depth(depth).into_iter().map(|e| e.unwrap().into_path());
        let files = files.filter(|p| p.extension().is_some_and(|e| e == "rs") && p.file_name().is_some_and(|n| n != "tests.rs"));
        files.map(|p| (p.strip_prefix(&root).unwrap().display().to_string(), std::fs::read_to_string(p).unwrap())).collect()
    }

    /// Con el error de Windows dentro, se explica lo que pasó y no solo ese error.
    #[test]
    fn the_cause_wins_over_the_windows_error_inside() {
        for (msg, title) in [
            ("No se pudo apagar la PC: Acceso denegado. (os error 5)", "La PC no se apagó"),
            (r"el disco no terminó de guardar D:\X\a.txt: Acceso denegado. (os error 5)", "El disco no terminó de guardar"),
        ] {
            assert_eq!(about(msg).unwrap().title.0, title);
        }
    }

    #[test]
    fn every_error_is_explained_in_both_languages() {
        const LOOKS_BAD: [&str; 12] = [
            "El enlace ahora", "Un programa cambió", "Quedó a medias", "No se pudo", "No se encuentra", "NO se pueden", "inesperadamente", "Problema con", "falló:", "desapareció", "Operación a medias", "con problemas",
        ];
        let mut missing = Vec::new();
        let mut seen = 0;
        for (from, engine) in [("core", true), ("ui", false), ("", false)] {
            for (file, source) in sources(from) {
                if file.contains("help") || file.contains("i18n") {
                    continue;
                }
                for (es, en) in pairs(&source) {
                    let bad = engine || LOOKS_BAD.iter().any(|b| es.contains(b));
                    if !bad || NOT_ERRORS.iter().any(|n| es == *n || n.len() > 12 && es.starts_with(n) || n.ends_with(' ') && es.starts_with(n)) {
                        continue;
                    }
                    seen += 1;
                    match (about(&es), about(&en)) {
                        (Some(a), Some(b)) if a.title == b.title => {}
                        (a, b) => missing.push(format!("{file}: «{es}» -> {:?} / «{en}» -> {:?}", a.map(|f| f.title.0), b.map(|f| f.title.0))),
                    }
                }
            }
        }
        assert!(missing.is_empty(), "sin explicar en la Ayuda (o distinto en inglés):\n{}", missing.join("\n"));
        assert!(seen > 100, "el test ya no encuentra los mensajes: {seen}");
    }

    #[test]
    fn the_cause_wins_over_the_message_around_it() {
        let title = |msg: &str| about(msg).map(|f| f.title.0);
        let code = |c: Cause| format!("(os error {})", c.codes().next().unwrap());
        let (full, denied) = (code(Cause::Full), code(Cause::Denied));
        let refused = format!("{SYSTEM} negó el permiso");
        assert_eq!(title(&format!("Falló el paso «copiar»: no se pudo copiar a.bin: Espacio {full}. Se revirtió todo: tus datos están como al principio.")), Some("Falta espacio en el disco"));
        assert_eq!(title(&format!("Falló el paso «apartar original»: Acceso denegado. {denied}. Se revirtió todo")), Some(refused.as_str()));
        assert_eq!(title(&format!("Falló el paso «mover»: {denied}. La reversión automática no pudo terminar (x).")), Some("Hay una operación a medias"));
        assert_eq!(title(&format!("solo se borró una parte: queda C:\\x con 2 archivos (3 B). Falló por esto: Acceso denegado. {denied}")), Some("El borrado se quedó a medias"));
        assert_eq!(title("algo (os error 1234)"), Some(format!("Otro error de {SYSTEM}").as_str()));
        assert_eq!(title("Todo listo"), None);
    }

    #[test]
    fn the_search_forgives_accents_and_reads_the_errors() {
        let titles = |s: &str| found(s).iter().map(|(_, e)| e.title()).collect::<Vec<_>>();
        assert!(titles("ESPACIO liberó").contains(&"¿Por qué no se liberó espacio?"));
        assert!(titles(&format!("os error {})", Cause::Denied.codes().next().unwrap())).contains(&os!("Windows negó el permiso", "Linux negó el permiso")));
        assert!(titles("xyzw").is_empty());
        let asks = BASICS.len() + MOVING.len() + LINKS.len() + KEYS.len();
        assert!((15..=20).contains(&asks), "{asks}");
        assert_eq!(found(" ").len(), asks + FAULTS.iter().filter(|f| f.is_here()).count());
    }

    /// Se abre un grupo y, dentro, una respuesta.
    #[test]
    fn groups_open_one_at_a_time() {
        let ctx = egui::Context::default();
        theme::apply(&ctx);
        let mut st = HelpState { group: Some(3), item: Some((3, 0)), ..HelpState::default() };
        let mut texts = String::new();
        for _ in 0..40 {
            let out = ctx.run(egui::RawInput { predicted_dt: 0.1, ..Default::default() }, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| show(ui, &mut st));
            });
            texts = out.shapes.iter().filter_map(|s| if let egui::Shape::Text(t) = &s.shape { Some(t.galley.text().to_owned() + "\n") } else { None }).collect();
        }
        assert!(texts.contains("Qué hacer") && texts.contains(FAULTS[0].title.0));
        assert!(!texts.contains(BASICS[0].ask.0), "los demás grupos siguen cerrados");
    }
}
