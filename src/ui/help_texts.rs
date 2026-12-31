//! Lo que dice la Ayuda: preguntas y errores, en español e inglés.
//!
//! Cada error se reconoce por un trozo de su texto (`marks`), en los dos idiomas, o por su causa. Gana el
//! primero que coincide: primero las causas y al final los mensajes que las envuelven. Un test
//! lee el código y falla si aparece un error que no está aquí. Los errores, en `faults`.
//!
//! `os!` es lo que se dice distinto en Windows y en Linux.

mod faults;

use crate::core::cause::Cause;
use crate::core::i18n::os;

pub use faults::FAULTS;

/// Español e inglés.
pub type Two = (&'static str, &'static str);

pub struct Question {
    pub ask: Two,
    pub answer: Two,
}

pub struct Fault {
    pub title: Two,
    pub what: Two,
    pub data: Two,
    pub todo: Two,
    /// Lo que se reconoce en el mensaje.
    pub marks: &'static [&'static str],
    /// Y la causa que dice su número, si es una de las que se distinguen.
    pub cause: Option<Cause>,
}

impl Fault {
    /// Puede pasar en este sistema: si no, la Ayuda no lo enseña.
    pub fn is_here(&self) -> bool {
        !self.title.0.is_empty()
    }
}

const fn q(ask: Two, answer: Two) -> Question {
    Question { ask, answer }
}

pub const BASICS: &[Question] = &[
    q(
        ("¿Qué hace PathShift?", "What does PathShift do?"),
        (
            "Lleva una carpeta pesada a otro disco y deja un enlace donde estaba. Tus programas siguen usando la ruta de siempre y no notan el cambio.",
            "It takes a heavy folder to another drive and leaves a link where it was. Your programs keep using the same path and do not notice the change.",
        ),
    ),
    q(
        ("¿Qué es un enlace?", "What is a link?"),
        (
            "Es una carpeta que en realidad apunta a otra. Al abrirla ves lo que hay en el otro sitio. Ocupa casi nada, y borrar archivos dentro del enlace borra los de verdad.",
            "It is a folder that really points to another one. Opening it shows what is in the other place. It takes almost no room, and deleting files inside the link deletes the real ones.",
        ),
    ),
    q(
        os!(("¿Qué tipo de enlace elijo?", "Which type of link should I choose?"), ("¿Qué tipo de enlace hace?", "Which type of link does it make?")),
        os!(
            (
                "Junction: sirve para casi todas las carpetas y no pide permisos. Symlink es más flexible, pero necesita el Modo de desarrollador o abrir PathShift como administrador. Hardlink solo vale para archivos sueltos del mismo disco.",
                "Junction: it works for almost every folder and asks for no permission. Symlink is more flexible, but needs Developer Mode or running PathShift as administrator. Hardlink only works for single files on the same drive.",
            ),
            (
                "Un enlace simbólico (symlink), el de siempre en Linux. Sirve entre discos distintos y no pide ningún permiso.",
                "A symbolic link (symlink), the usual one on Linux. It works between different drives and asks for no permission.",
            ),
        ),
    ),
    q(
        ("¿Puedo perder mis datos?", "Can I lose my data?"),
        (
            "PathShift copia, comprueba la copia y solo entonces aparta el original. Si algo falla, lo devuelve todo a su sitio. El original queda de respaldo hasta que tú lo liberas, salvo que hayas apagado los respaldos en el modo experto.",
            "PathShift copies, checks the copy and only then sets the original aside. If something fails, it puts everything back. The original stays as a backup until you free it, unless you turned backups off in expert mode.",
        ),
    ),
    q(
        ("¿Y si desinstalo o borro PathShift?", "What if I remove PathShift?"),
        os!(
            (
                "Los enlaces son de Windows y siguen funcionando sin PathShift. Solo pierdes la vigilancia, «Reparar» y «Deshacer».",
                "Links belong to Windows and keep working without PathShift. You only lose the monitoring, «Repair» and «Undo».",
            ),
            (
                "Los enlaces son de Linux y siguen funcionando sin PathShift. Solo pierdes la vigilancia, «Reparar» y «Deshacer».",
                "Links belong to Linux and keep working without PathShift. You only lose the monitoring, «Repair» and «Undo».",
            ),
        ),
    ),
    q(
        ("¿Se conecta a internet?", "Does it connect to the internet?"),
        (
            "Solo si pulsas el botón de buscar una versión nueva, en Configuración, General. Esta Ayuda funciona sin conexión.",
            "Only if you press the button to look for a new version, in Settings, General. This Help works offline.",
        ),
    ),
    q(
        ("¿Cómo quito o cambio las animaciones?", "How do I turn off or change the animations?"),
        os!(
            (
                "En Configuración, Efectos: elige un estilo o ajusta cada efecto. Si Windows las tiene apagadas (Accesibilidad, Efectos visuales), PathShift tampoco las usa.",
                "In Settings, Effects: choose a style or adjust each effect. If Windows has them turned off (Accessibility, Visual effects), PathShift does not use them either.",
            ),
            (
                "En Configuración, Efectos: elige un estilo o ajusta cada efecto. Si tu escritorio las tiene apagadas, PathShift tampoco las usa.",
                "In Settings, Effects: choose a style or adjust each effect. If your desktop has them turned off, PathShift does not use them either.",
            ),
        ),
    ),
];

pub const MOVING: &[Question] = &[
    q(
        ("¿Qué carpetas conviene mover?", "Which folders are worth moving?"),
        os!(
            (
                "Las pesadas de juegos y programas que están en AppData, y tus propias carpetas. Mejor no muevas navegadores ni juegos con antitrampas: PathShift te avisa si encuentra uno.",
                "Heavy ones from games and programs inside AppData, and your own folders. Better not to move browsers or games with anti-cheat: PathShift warns you when it finds one.",
            ),
            (
                "Las pesadas de juegos y programas que están en .local/share, .cache o .config, y tus propias carpetas. Mejor no muevas navegadores ni juegos con antitrampas: PathShift te avisa si encuentra uno.",
                "Heavy ones from games and programs inside .local/share, .cache or .config, and your own folders. Better not to move browsers or games with anti-cheat: PathShift warns you when it finds one.",
            ),
        ),
    ),
    q(
        ("¿Por qué no se liberó espacio?", "Why was no space freed?"),
        os!(
            (
                "Porque el original sigue ahí como respaldo. Prueba tu programa y, si va bien, pulsa «Liberar». Va a la Papelera, así que el espacio vuelve al vaciarla. Mover dentro del mismo disco no libera nada.",
                "Because the original is still there as a backup. Try your program and, if it works, press «Free». It goes to the Recycle Bin, so the space comes back once you empty it. Moving within the same drive frees nothing.",
            ),
            (
                "Porque el original sigue ahí como respaldo. Prueba tu programa y, si va bien, pulsa «Liberar». Va a la Papelera, así que el espacio vuelve al vaciarla. Mover dentro del mismo disco no libera nada.",
                "Because the original is still there as a backup. Try your program and, if it works, press «Free». It goes to the trash, so the space comes back once you empty it. Moving within the same drive frees nothing.",
            ),
        ),
    ),
    q(
        ("¿Puedo mover varias carpetas a la vez?", "Can I move several folders at once?"),
        os!(
            (
                "Sí. Arrástralas juntas, usa «Agregar» o cópialas en el Explorador y pulsa Ctrl + V. Se mueven una por una, y cada una puede ir a un sitio distinto.",
                "Yes. Drag them together, use «Add» or copy them in File Explorer and press Ctrl + V. They are moved one by one, and each one can go to a different place.",
            ),
            (
                "Sí. Usa «Agregar» o cópialas en el gestor de archivos y pulsa Ctrl + V. Se mueven una por una, y cada una puede ir a un sitio distinto.",
                "Yes. Use «Add» or copy them in the file manager and press Ctrl + V. They are moved one by one, and each one can go to a different place.",
            ),
        ),
    ),
    q(
        ("¿Qué es una carpeta maestra?", "What is a master folder?"),
        (
            "Una carpeta que guarda juntas varias que se llaman igual, para que no se confundan. Solo se usa si tú la eliges.",
            "A folder that keeps together several ones with the same name, so they are not confused. It is only used if you choose it.",
        ),
    ),
    q(
        ("¿Puedo cancelar mientras copia?", "Can I cancel while it is copying?"),
        (
            "Sí, con «Cancelar»: se borra la copia a medias y tu carpeta sigue en su sitio. Cuando la copia ya está comprobada no hace falta: termina en un momento o se deshace solo. Si se apaga la PC, al abrirlo de nuevo te ofrece «Revertir».",
            "Yes, with «Cancel»: the unfinished copy is deleted and your folder stays in its place. Once the copy has been checked there is no need: it finishes in a moment or undoes itself. If the computer turns off, it offers «Revert» when you open it again.",
        ),
    ),
    q(
        ("No puedo arrastrar carpetas a la ventana", "I cannot drag folders to the window"),
        os!(
            (
                "Pasa cuando PathShift está abierto como administrador: Windows no deja arrastrar desde el Explorador. Usa «Agregar» o Ctrl + V.",
                "It happens when PathShift runs as administrator: Windows does not allow dragging from File Explorer. Use «Add» or Ctrl + V.",
            ),
            (
                "Pasa cuando tu escritorio usa Wayland, que es lo normal hoy: PathShift todavía no recibe lo que se arrastra desde otra ventana. Usa «Agregar», o cópialas y pulsa Ctrl + V.",
                "It happens when your desktop uses Wayland, which is the usual today: PathShift does not receive yet what is dragged from another window. Use «Add», or copy them and press Ctrl + V.",
            ),
        ),
    ),
];

pub const LINKS: &[Question] = &[
    q(
        ("¿Qué hace «Liberar»?", "What does «Free» do?"),
        (
            "Quita el respaldo del original, que es lo que sigue ocupando sitio. El enlace y tus datos en el otro disco no se tocan.",
            "It removes the backup of the original, which is what still takes room. The link and your data on the other drive are not touched.",
        ),
    ),
    q(
        ("¿Qué hace «Deshacer»?", "What does «Undo» do?"),
        (
            "Trae tus datos de vuelta a donde estaban, con los cambios que hayas hecho desde entonces, y quita el enlace. Necesita espacio libre en ese disco.",
            "It brings your data back to where it was, with any changes made since then, and removes the link. It needs free space on that drive.",
        ),
    ),
    q(
        ("¿Qué hace «Reparar»?", "What does «Repair» do?"),
        os!(
            (
                "Rehace el enlace cuando dejó de funcionar, por ejemplo si el disco cambió de letra. No copia ni borra tus datos.",
                "It remakes the link when it stopped working, for example if the drive letter changed. It does not copy or delete your data.",
            ),
            (
                "Rehace el enlace cuando dejó de funcionar, por ejemplo si el disco ahora se conecta en otra carpeta. No copia ni borra tus datos.",
                "It remakes the link when it stopped working, for example if the drive now connects at another folder. It does not copy or delete your data.",
            ),
        ),
    ),
    q(
        ("Desconecté el disco. ¿Y ahora?", "I unplugged the drive. Now what?"),
        (
            "El enlace no funciona mientras falte el disco, pero tus datos siguen en él. Conéctalo y pulsa «Revisar».",
            "The link does not work while the drive is missing, but your data is still on it. Plug it in and press «Check».",
        ),
    ),
    q(
        ("¿Puedo vigilar enlaces que no hizo PathShift?", "Can I monitor links PathShift did not make?"),
        (
            "Sí: encuéntralos en «Buscar enlaces» y regístralos. PathShift los revisa y los repara, pero nunca los deshace ni los libera.",
            "Yes: find them in «Find links» and register them. PathShift checks and repairs them, but never undoes or frees them.",
        ),
    ),
];

pub const KEYS: &[Question] = &[
    q(
        ("¿Dónde veo y cambio las teclas?", "Where do I see and change the keys?"),
        (
            "En Configuración, Teclado. Pulsa una y teclea la nueva. Si ya es de otra cosa, te dice de cuál y no la cambia.",
            "In Settings, Keyboard. Press one and type the new one. If it already belongs to something else, it tells you which and does not change it.",
        ),
    ),
    q(
        ("¿Qué pega Ctrl + V?", "What does Ctrl + V paste?"),
        os!(
            (
                "Las carpetas que copiaste en el Explorador con Ctrl + C, o las rutas que copiaste como texto. Si estás escribiendo en un campo, pega el texto ahí.",
                "The folders you copied in File Explorer with Ctrl + C, or the paths you copied as text. If you are typing in a field, it pastes the text there.",
            ),
            (
                "Las carpetas que copiaste en el gestor de archivos con Ctrl + C, o las rutas que copiaste como texto. Si estás escribiendo en un campo, pega el texto ahí.",
                "The folders you copied in the file manager with Ctrl + C, or the paths you copied as text. If you are typing in a field, it pastes the text there.",
            ),
        ),
    ),
];
