//! Lo que dice la Ayuda: preguntas y errores, en español e inglés.
//!
//! Cada error se reconoce por un trozo de su texto (`marks`), en los dos idiomas, o por su causa. Gana el
//! primero que coincide: primero las causas y al final los mensajes que las envuelven. Un test
//! lee el código y falla si aparece un error que no está aquí.

use crate::core::cause::Cause;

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
        ("¿Qué tipo de enlace elijo?", "Which type of link should I choose?"),
        (
            "Junction: sirve para casi todas las carpetas y no pide permisos. Symlink es más flexible, pero necesita el Modo de desarrollador o abrir PathShift como administrador. Hardlink solo vale para archivos sueltos del mismo disco.",
            "Junction: it works for almost every folder and asks for no permission. Symlink is more flexible, but needs Developer Mode or running PathShift as administrator. Hardlink only works for single files on the same drive.",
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
        (
            "Los enlaces son de Windows y siguen funcionando sin PathShift. Solo pierdes la vigilancia, «Reparar» y «Deshacer».",
            "Links belong to Windows and keep working without PathShift. You only lose the monitoring, «Repair» and «Undo».",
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
        (
            "En Configuración, Efectos: elige un estilo o ajusta cada efecto. Si Windows las tiene apagadas (Accesibilidad, Efectos visuales), PathShift tampoco las usa.",
            "In Settings, Effects: choose a style or adjust each effect. If Windows has them turned off (Accessibility, Visual effects), PathShift does not use them either.",
        ),
    ),
];

pub const MOVING: &[Question] = &[
    q(
        ("¿Qué carpetas conviene mover?", "Which folders are worth moving?"),
        (
            "Las pesadas de juegos y programas que están en AppData, y tus propias carpetas. Mejor no muevas navegadores ni juegos con antitrampas: PathShift te avisa si encuentra uno.",
            "Heavy ones from games and programs inside AppData, and your own folders. Better not to move browsers or games with anti-cheat: PathShift warns you when it finds one.",
        ),
    ),
    q(
        ("¿Por qué no se liberó espacio?", "Why was no space freed?"),
        (
            "Porque el original sigue ahí como respaldo. Prueba tu programa y, si va bien, pulsa «Liberar». Va a la Papelera, así que el espacio vuelve al vaciarla. Mover dentro del mismo disco no libera nada.",
            "Because the original is still there as a backup. Try your program and, if it works, press «Free». It goes to the Recycle Bin, so the space comes back once you empty it. Moving within the same drive frees nothing.",
        ),
    ),
    q(
        ("¿Puedo mover varias carpetas a la vez?", "Can I move several folders at once?"),
        (
            "Sí. Arrástralas juntas, usa «Agregar» o cópialas en el Explorador y pulsa Ctrl + V. Se mueven una por una, y cada una puede ir a un sitio distinto.",
            "Yes. Drag them together, use «Add» or copy them in File Explorer and press Ctrl + V. They are moved one by one, and each one can go to a different place.",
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
        (
            "Pasa cuando PathShift está abierto como administrador: Windows no deja arrastrar desde el Explorador. Usa «Agregar» o Ctrl + V.",
            "It happens when PathShift runs as administrator: Windows does not allow dragging from File Explorer. Use «Add» or Ctrl + V.",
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
        (
            "Rehace el enlace cuando dejó de funcionar, por ejemplo si el disco cambió de letra. No copia ni borra tus datos.",
            "It remakes the link when it stopped working, for example if the drive letter changed. It does not copy or delete your data.",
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
        (
            "Las carpetas que copiaste en el Explorador con Ctrl + C, o las rutas que copiaste como texto. Si estás escribiendo en un campo, pega el texto ahí.",
            "The folders you copied in File Explorer with Ctrl + C, or the paths you copied as text. If you are typing in a field, it pastes the text there.",
        ),
    ),
];

const UNTOUCHED: Two = ("No se tocó nada.", "Nothing was touched.");
const SAFE: Two = ("Están bien: PathShift no borró nada.", "They are fine: PathShift deleted nothing.");

pub const FAULTS: &[Fault] = &[
    // Los que llevan dentro el error de Windows van antes que los que explican ese error.
    Fault {
        title: ("La PC no se apagó", "The PC did not turn off"),
        what: ("PathShift le pidió a Windows que apagara la PC y Windows no lo hizo.", "PathShift asked Windows to turn off the PC and Windows did not do it."),
        data: ("Están bien: todo se movió antes de intentar apagar.", "They are fine: everything was moved before trying to turn it off."),
        todo: ("Apágala tú desde el menú Inicio.", "Turn it off yourself from the Start menu."),
        marks: &["No se pudo apagar la PC", "The PC could not be turned off"],
        cause: None,
    },
    Fault {
        title: ("El disco no terminó de guardar", "The drive did not finish saving"),
        what: ("Antes de quitar el respaldo, PathShift espera a que la otra copia esté en el disco y no solo en memoria. El disco contestó con un error.", "Before removing the backup, PathShift waits until the other copy is on the drive and not only in memory. The drive answered with an error."),
        data: ("El respaldo sigue en su sitio.", "The backup is still in its place."),
        todo: ("Mira que el disco siga bien conectado y repite. Si se repite, no borres el respaldo: el disco puede estar fallando.", "Check that the drive is still properly connected and try again. If it happens again, do not delete the backup: the drive may be failing."),
        marks: &["el disco no terminó de guardar", "the drive did not finish saving"],
        cause: None,
    },
    // Estos dos, primero: aunque se sepa la causa, lo que importa es que quedó algo a medias.
    Fault {
        title: ("Hay una operación a medias", "There is an unfinished operation"),
        what: ("PathShift se cerró, se apagó la PC o algo falló antes de terminar, y no se pudo devolver todo a su sitio.", "PathShift closed, the computer turned off or something failed before finishing, and not everything could be put back."),
        data: ("No se borró nada: el original está en su sitio o al lado, con otro nombre.", "Nothing was deleted: the original is in its place or next to it, under another name."),
        todo: ("Conecta los discos, cierra los programas que usen la carpeta y pulsa «Revertir» en el aviso de arriba.", "Plug in the drives, close the programs that use the folder and press «Revert» in the notice at the top."),
        marks: &[
            "La reversión automática no pudo terminar", "The automatic rollback could not finish", "Operación a medias", "Unfinished operation", "La reversión automática falló", "The automatic revert failed",
            "No se pudo revertir", "Could not revert", "Quedó a medias", "It was left unfinished", "Tampoco se pudo devolver el nombre", "The name could not be put back either",
        ],
        cause: None,
    },
    Fault {
        title: ("El borrado se quedó a medias", "The deletion was left halfway"),
        what: ("Se borró una parte, y luego Windows no dejó borrar un archivo. Casi siempre es un programa que lo tiene abierto.", "A part was deleted, and then Windows did not allow deleting a file. It is almost always a program that has it open."),
        data: ("Están completos. Lo que se borró a medias es la copia que ibas a quitar.", "It is complete. What was half deleted is the copy you were going to remove."),
        todo: ("Cierra los programas que puedan usar esa copia y vuelve a pulsar el mismo botón para quitar el resto.", "Close the programs that may be using that copy and press the same button again to remove the rest."),
        marks: &["solo se borró una parte", "only a part was deleted"],
        cause: None,
    },
    Fault {
        title: ("Falta espacio en el disco", "Not enough drive space"),
        what: ("Lo que quieres llevar no cabe en el disco elegido. PathShift deja además un 10 % de margen.", "What you want to take does not fit on the chosen drive. PathShift also keeps a 10% margin."),
        data: SAFE,
        todo: ("Libera sitio en ese disco, vacía la Papelera o elige otro.", "Free some room on that drive, empty the Recycle Bin or choose another one."),
        marks: &["Espacio insuficiente en destino", "Not enough space at destination", "No cabe en", "It does not fit on"],
        cause: Some(Cause::Full),
    },
    Fault {
        title: ("Un programa la está usando", "A program is using it"),
        what: ("Windows no deja mover ni renombrar una carpeta mientras un programa tiene algo abierto dentro.", "Windows does not allow moving or renaming a folder while a program has something open inside."),
        data: SAFE,
        todo: (
            "Cierra ese programa del todo, también junto al reloj. En Mover carpeta, PathShift puede pedirle que se cierre. Si no aparece cuál es, reinicia Windows y vuelve a intentarlo.",
            "Close that program completely, also next to the clock. In Move folder, PathShift can ask it to close. If it does not say which one it is, restart Windows and try again.",
        ),
        marks: &[
            "Un programa tiene abierta esta carpeta", "A program has this folder open", "La carpeta está en uso por", "The folder is in use by",
            "Cierra los programas que usen", "Close the programs that use", "Ciérralo del todo", "Close it completely", "un programa protegido", "a protected program",
            "Hay programas de esta carpeta en marcha", "Programs from this folder are running",
        ],
        cause: Some(Cause::InUse),
    },
    Fault {
        title: ("El programa no se cerró", "The program did not close"),
        what: ("PathShift le pidió que se cerrara y no pudo ser. Quizá está preguntando algo o tiene más permisos.", "PathShift asked it to close and it was not possible. It may be asking something or have more permissions."),
        data: UNTOUCHED,
        todo: ("Mira si el programa muestra una pregunta y ciérralo tú. Si no, reinicia Windows.", "See whether the program shows a question and close it yourself. Otherwise, restart Windows."),
        marks: &["No se pudo cerrar", " could not be closed:"],
        cause: None,
    },
    Fault {
        title: ("Windows no deja cambiar el nombre de la carpeta", "Windows does not let the folder be renamed"),
        what: ("Para poner el enlace, el original tiene que cambiar de nombre un momento, y esa carpeta no te lo permite.", "To put the link, the original has to change its name for a moment, and that folder does not allow you to."),
        data: UNTOUCHED,
        todo: ("Prueba a abrir PathShift como administrador. Si tampoco deja, es mejor no mover esa carpeta.", "Try opening PathShift as administrator. If it still refuses, it is better not to move that folder."),
        marks: &["no te deja cambiar el nombre", "does not let you rename"],
        cause: None,
    },
    Fault {
        title: ("Hay archivos que Windows no deja leer", "Some files cannot be read"),
        what: ("Dentro hay algo protegido. Sin poder leerlo todo, la copia quedaría incompleta, así que PathShift no sigue.", "There is something protected inside. Without reading everything the copy would be incomplete, so PathShift does not go on."),
        data: SAFE,
        todo: ("Abre PathShift como administrador. Si sigue igual, deja esa carpeta donde está: suele ser de Windows o de un programa protegido.", "Open PathShift as administrator. If nothing changes, leave that folder where it is: it usually belongs to Windows or to a protected program."),
        marks: &[
            "Windows no deja leer", "Windows does not allow reading", "Windows no dejó copiar", "Windows did not allow copying", "Ni siquiera como administrador", "Not even as administrator",
            "Suele ser de un programa instalado", "It usually belongs to a program installed", "sin permiso de lectura", "without read permission",
        ],
        cause: None,
    },
    Fault {
        title: ("No se puede guardar en ese lugar", "That place cannot be written to"),
        what: ("Windows no te deja crear carpetas en el destino elegido.", "Windows does not let you create folders in the chosen destination."),
        data: UNTOUCHED,
        todo: ("Elige otra carpeta, por ejemplo una tuya, o abre PathShift como administrador.", "Choose another folder, for example one of your own, or open PathShift as administrator."),
        marks: &["no te deja guardar en", "does not let you save in"],
        cause: None,
    },
    Fault {
        title: ("Es una carpeta protegida", "It is a protected folder"),
        what: ("Es de Windows, o es la raíz de un disco. Si se mueve, el equipo puede dejar de funcionar.", "It belongs to Windows, or it is the root of a drive. Moving it can break the computer."),
        data: UNTOUCHED,
        todo: ("Elige la carpeta concreta de un programa, no la que los contiene a todos.", "Choose the folder of one program, not the one that holds them all."),
        marks: &["la raíz de una unidad", "A drive root cannot", "carpeta protegida del sistema", "protected system folder", "es un componente de Windows", "is a Windows component"],
        cause: None,
    },
    Fault {
        title: ("Hay un disco dentro de esa carpeta", "There is a drive inside that folder"),
        what: ("En Linux un disco se conecta dentro de una carpeta. Mover esa carpeta se llevaría también lo del otro disco.", "On Linux a drive is connected inside a folder. Moving that folder would also take what is on the other drive."),
        data: UNTOUCHED,
        todo: ("Desconecta ese disco, o elige una carpeta más adentro que no lo tenga.", "Disconnect that drive, or choose a folder further inside that does not have it."),
        marks: &["Hay otro disco conectado en", "There is another drive connected at"],
        cause: None,
    },
    Fault {
        title: ("Aviso: ese disco no se conecta solo", "Warning: that drive does not connect by itself"),
        what: ("Se conecta cuando lo abres en el gestor de archivos. Hasta entonces el enlace no lleva a ningún sitio, y un programa podría empezar de cero.", "It connects when you open it in the file manager. Until then the link leads nowhere, and a program could start from scratch."),
        data: ("Siguen en ese disco.", "It is still on that drive."),
        todo: ("Ábrelo antes que tus programas, o haz que se conecte al iniciar desde la herramienta de discos de tu escritorio.", "Open it before your programs, or make it connect at startup from your desktop's disk tool."),
        marks: &["no se conecta solo: tras reiniciar", "does not connect by itself: after restarting"],
        cause: None,
    },
    Fault {
        title: ("El nombre de la carpeta está dañado", "The folder name is damaged"),
        what: ("Tiene signos que no son texto. PathShift apunta cada movimiento para poder deshacerlo, y ese nombre no lo puede apuntar.", "It has characters that are not text. PathShift writes down every move to be able to undo it, and it cannot write that name down."),
        data: UNTOUCHED,
        todo: ("Cámbiale el nombre en el gestor de archivos y vuelve a elegirla.", "Rename it in the file manager and choose it again."),
        marks: &["tiene signos dañados", "has damaged characters"],
        cause: None,
    },
    Fault {
        title: ("Las junctions son de Windows", "Junctions belong to Windows"),
        what: ("Linux solo tiene symlinks para las carpetas, y no piden ningún permiso.", "Linux only has symlinks for folders, and they need no permission."),
        data: UNTOUCHED,
        todo: ("Elige Symlink.", "Choose Symlink."),
        marks: &["Las junctions solo existen en Windows", "Junctions only exist on Windows"],
        cause: None,
    },
    Fault {
        title: ("Ese disco no admite enlaces", "That drive does not take links"),
        what: ("Los enlaces de Windows solo existen en discos con formato NTFS. Las memorias USB y tarjetas suelen venir en FAT32 o exFAT.", "Windows links only exist on drives formatted as NTFS. USB sticks and cards usually come as FAT32 or exFAT."),
        data: UNTOUCHED,
        todo: ("Si es el disco de destino, elige uno NTFS. Si es donde está la carpeta, muévela a mano: no se puede dejar un enlace ahí.", "If it is the destination drive, choose an NTFS one. If it is where the folder is, move it by hand: a link cannot be left there."),
        marks: &["no se pueden crear enlaces: su formato", "Links cannot be created on", "Dentro hay enlaces y", "There are links inside and"],
        cause: None,
    },
    Fault {
        title: ("Un archivo es demasiado grande para ese disco", "A file is too big for that drive"),
        what: ("Los discos con formato FAT32 no admiten archivos de 4 GB o más, aunque les sobre sitio.", "Drives formatted as FAT32 do not take files of 4 GB or more, even with room to spare."),
        data: UNTOUCHED,
        todo: ("Elige otro disco. Cambiarle el formato a NTFS lo arregla, pero borra todo lo que tenga: guarda antes lo que quieras conservar.", "Choose another drive. Changing its format to NTFS fixes it, but erases everything on it: save what you want to keep first."),
        marks: &["tiene formato FAT32 y no admite", "is formatted as FAT32 and does not take"],
        cause: None,
    },
    Fault {
        title: ("Aviso: el disco no es NTFS", "Warning: the drive is not NTFS"),
        what: ("FAT32 y exFAT no guardan los permisos de los archivos ni saben de enlaces.", "FAT32 and exFAT do not keep file permissions and know nothing about links."),
        data: ("Se copian enteros; lo que se pierde son los permisos.", "It is copied whole; what is lost are the permissions."),
        todo: ("Para fotos, videos o descargas no importa. Para programas y juegos, mejor un disco NTFS.", "For photos, videos or downloads it does not matter. For programs and games, an NTFS drive is better."),
        marks: &["no NTFS. No guarda los permisos", "not NTFS. It does not keep file permissions"],
        cause: None,
    },
    Fault {
        title: ("Aviso: el disco se puede desconectar", "Warning: the drive can be unplugged"),
        what: ("El enlace apunta a ese disco. Si no está enchufado, la carpeta parece vacía o desaparecida.", "The link points to that drive. If it is not plugged in, the folder looks empty or missing."),
        data: ("Siguen en el disco externo; vuelven al conectarlo.", "It is still on the external drive; it comes back when you plug it in."),
        todo: ("Úsalo para cosas que no necesites siempre. Quítalo con «Quitar hardware de forma segura» y con los programas cerrados.", "Use it for things you do not always need. Remove it with «Safely remove hardware» and with the programs closed."),
        marks: &["se puede desconectar. Mientras", "can be unplugged. While"],
        cause: None,
    },
    Fault {
        title: ("El destino es una unidad de red", "The destination is a network drive"),
        what: ("Una Junction solo puede apuntar a discos de esta PC. Con un Symlink se puede, pero todo depende de la conexión.", "A Junction can only point to drives of this computer. A Symlink can do it, but everything depends on the connection."),
        data: UNTOUCHED,
        todo: ("Elige un disco de esta PC. Si de verdad la quieres en la red, usa Symlink y prueba antes con una carpeta pequeña.", "Choose a drive of this computer. If you really want it on the network, use Symlink and try a small folder first."),
        marks: &["es una unidad de red", "is a network drive"],
        cause: None,
    },
    Fault {
        title: ("Aviso: OneDrive y los enlaces", "Warning: OneDrive and links"),
        what: ("OneDrive solo guarda lo que está de verdad dentro de su carpeta. Un enlace no lo cuenta.", "OneDrive only saves what is really inside its folder. A link does not count."),
        data: ("No corren peligro en esta PC; lo que cambia es la copia de la nube.", "It is not at risk on this computer; what changes is the copy in the cloud."),
        todo: ("Si la quieres en la nube, déjala donde está. Para ganar sitio, usa «Liberar espacio» de OneDrive en el Explorador.", "If you want it in the cloud, leave it where it is. To gain room, use OneDrive's «Free up space» in File Explorer."),
        marks: &["Esta carpeta está en OneDrive", "This folder is in OneDrive", "El destino está en OneDrive", "The destination is in OneDrive"],
        cause: None,
    },
    Fault {
        title: ("Aviso: hay archivos que solo están en la nube", "Warning: some files are only in the cloud"),
        what: ("El Explorador los muestra, pero su contenido no está en esta PC. Al copiarlos se descargan enteros.", "File Explorer shows them, but their content is not on this computer. Copying them downloads them whole."),
        data: ("Siguen en la nube.", "It is still in the cloud."),
        todo: ("Comprueba que tienes internet y sitio para la descarga, o deja esa carpeta donde está.", "Check that you have internet and room for the download, or leave that folder where it is."),
        marks: &["solo están en la nube: ", "are only in the cloud: "],
        cause: None,
    },
    Fault {
        title: ("Aviso: la PC va con batería", "Warning: the computer is on battery"),
        what: ("Copiar muchos archivos gasta batería y puede tardar más de lo que le queda.", "Copying many files uses battery and may take longer than what is left."),
        data: ("Un apagón no los daña: el original no se toca hasta comprobar la copia.", "A power cut does not harm it: the original is not touched until the copy is checked."),
        todo: ("Enchúfala y sigue. Si se apagó a medias, abre PathShift y pulsa «Revertir».", "Plug it in and go on. If it turned off halfway, open PathShift and press «Revert»."),
        marks: &["La PC no está enchufada", "The computer is not plugged in"],
        cause: None,
    },
    Fault {
        title: ("Los ajustes estaban dañados", "The settings were damaged"),
        what: ("El archivo donde PathShift guarda tus ajustes no se pudo leer. Suele pasar tras un apagón o si algo lo cambió.", "The file where PathShift keeps your settings could not be read. It usually happens after a power cut or if something changed it."),
        data: ("Tus carpetas y enlaces no dependen de ese archivo.", "Your folders and links do not depend on that file."),
        todo: ("Vuelve a poner tus ajustes en Configuración. El archivo dañado se guardó aparte, por si lo quieres mirar.", "Set your options again in Settings. The damaged file was kept aside, in case you want to look at it."),
        marks: &["No se pudieron leer tus ajustes", "Your settings could not be read"],
        cause: None,
    },
    Fault {
        title: ("Aviso: está en una carpeta de programas", "Warning: it is in a program folder"),
        what: ("Algunos programas, actualizaciones o antivirus no se llevan bien con un enlace ahí.", "Some programs, updates or antivirus software do not get along with a link there."),
        data: ("No corren peligro; lo que puede fallar es el programa.", "They are not at risk; what may fail is the program."),
        todo: ("Puedes seguir. Si algo deja de funcionar, usa «Deshacer» en Mis enlaces.", "You can go on. If something stops working, use «Undo» in My links."),
        marks: &["está en una carpeta de programas", "is in a program folder"],
        cause: None,
    },
    Fault {
        title: ("Aviso: aquí hay un navegador", "Warning: there is a browser here"),
        what: ("Los navegadores atan tus sesiones a la ubicación de su programa. Al moverlo se pueden cerrar todas.", "Browsers tie your sessions to where their program is. Moving it may sign you out everywhere."),
        data: ("Los archivos se conservan, pero quizá tengas que volver a iniciar sesión.", "Files are kept, but you may have to sign in again."),
        todo: ("Mejor no lo muevas. Si ya lo hiciste y algo va mal, usa «Deshacer» en Mis enlaces.", "Better not to move it. If you already did and something is wrong, use «Undo» in My links."),
        marks: &["Aquí hay un navegador", "There is a web browser here"],
        cause: None,
    },
    Fault {
        title: ("Hay archivos de otro usuario", "Some files belong to another user"),
        what: ("Dentro hay algo que no es tuyo, casi siempre de un contenedor. PathShift no puede darle a la copia el mismo dueño, y sin él deja de funcionar.", "There is something inside that is not yours, almost always from a container. PathShift cannot give the copy the same owner, and without it it stops working."),
        data: UNTOUCHED,
        todo: ("Deja esa carpeta donde está, o elige un destino en el mismo disco: ahí se mueve sin copiar.", "Leave that folder where it is, or choose a destination on the same drive: there it moves without copying."),
        marks: &["Hay archivos de otro usuario", "There are files of another user"],
        cause: None,
    },
    Fault {
        title: ("Aviso: hay archivos del administrador", "Warning: some files belong to the administrator"),
        what: ("Los suele dejar un programa que se abrió con permisos de administrador. En la copia pasan a ser tuyos.", "They are usually left by a program that was opened with administrator permissions. In the copy they become yours."),
        data: ("Se copian completos; solo cambia de quién son.", "They are copied in full; only their owner changes."),
        todo: ("Sigue sin problema. Si algún programa se queja, usa «Deshacer» en Mis enlaces.", "Go on without worry. If a program complains, use «Undo» in My links."),
        marks: &["Hay archivos del administrador", "There are files of the administrator"],
        cause: None,
    },
    Fault {
        title: ("Aviso: hay enlaces que dejarán de funcionar", "Warning: some links will stop working"),
        what: ("Buscan algo de fuera contando carpetas hacia arriba desde donde están. En otro sitio, esa cuenta lleva a otro lado.", "They look for something outside by counting folders up from where they are. In another place, that count leads somewhere else."),
        data: ("No corren peligro: lo que no se encuentra es a lo que apuntan.", "They are not at risk: what is not found is what they point to."),
        todo: ("Si un programa falla después de mover, usa «Deshacer» en Mis enlaces.", "If a program fails after moving, use «Undo» in My links."),
        marks: &["enlaces que buscan algo de fuera", "links look for something outside"],
        cause: None,
    },
    Fault {
        title: ("Aviso: aquí hay un antitrampas", "Warning: there is an anti-cheat here"),
        what: ("Algunos antitrampas no dejan abrir el juego si sus archivos están detrás de un enlace.", "Some anti-cheat systems refuse to start the game if its files are behind a link."),
        data: ("No corren peligro; lo que puede fallar es el juego.", "They are not at risk; what may fail is the game."),
        todo: ("Si el juego deja de abrir, usa «Deshacer» en Mis enlaces.", "If the game stops opening, use «Undo» in My links."),
        marks: &["sistema antitrampas (", "anti-cheat system here ("],
        cause: None,
    },
    Fault {
        title: ("Unas carpetas están dentro de otras", "Some folders are inside others"),
        what: ("No se puede mover una carpeta dentro de sí misma, ni a la vez una carpeta y otra que contiene.", "A folder cannot be moved inside itself, nor together with another one that it contains."),
        data: UNTOUCHED,
        todo: ("Elige otro destino o quita una de las dos de la lista.", "Choose another destination or remove one of them from the list."),
        marks: &[
            "Origen y destino no pueden ser la misma", "Source and destination cannot be the same", "que también está en la lista", "which is also on the list",
            "Su destino se cruza con", "Its destination overlaps with",
        ],
        cause: None,
    },
    Fault {
        title: ("Dos carpetas acabarían mezcladas", "Two folders would get mixed"),
        what: ("Tendrían el mismo nombre en el mismo sitio, o irían dentro de los datos de otra que ya moviste.", "They would have the same name in the same place, or go inside the data of another one you already moved."),
        data: UNTOUCHED,
        todo: ("Ponle otro nombre o elige otro lugar.", "Give it another name or choose another place."),
        marks: &["Quedaría con el mismo nombre", "It would have the same name", "son los datos de otra carpeta", "is the data of another folder"],
        cause: None,
    },
    Fault {
        title: ("Quedan restos de una vez anterior", "There are leftovers from before"),
        what: ("Junto a la carpeta hay una copia con un nombre de PathShift, de una operación que no se terminó de limpiar.", "Next to the folder there is a copy with a PathShift name, from an operation that was not fully cleaned up."),
        data: ("Esa copia puede ser la única buena: PathShift no la toca.", "That copy may be the only good one: PathShift does not touch it."),
        todo: ("Mira primero en Mis enlaces si puedes liberarla o deshacer. Si no sale ahí, ábrela y comprueba qué tiene antes de moverla a otro sitio.", "First look in My links in case you can free it or undo. If it is not there, open it and see what it holds before moving it elsewhere."),
        marks: &["de una operación anterior", "from a previous operation", "de una copia anterior", "from a previous copy", "hay demasiadas carpetas apartadas", "too many set-aside folders"],
        cause: None,
    },
    Fault {
        title: ("La carpeta ya es un enlace", "The folder is already a link"),
        what: ("Sus datos están en otro sitio. Seguramente ya se movió antes.", "Its data is somewhere else. It was probably moved before."),
        data: UNTOUCHED,
        todo: ("Búscala en Mis enlaces. Si no la movió PathShift, encuéntrala en Buscar enlaces.", "Look for it in My links. If PathShift did not move it, find it in Find links."),
        marks: &["ya es un enlace", "is already a link", "ya está registrado", "is already registered"],
        cause: None,
    },
    Fault {
        title: ("No se encuentra el disco", "The drive cannot be found"),
        what: ("El disco no está conectado, no está listo o cambió de letra.", "The drive is not connected, is not ready or changed its letter."),
        data: ("Lo que haya en ese disco sigue en él.", "Whatever is on that drive is still there."),
        todo: ("Conéctalo y espera a que salga en el Explorador. Después vuelve a intentarlo.", "Plug it in and wait for it to show in File Explorer. Then try again."),
        marks: &[
            "La unidad de destino no existe", "The destination drive does not exist", "no está disponible; conecta", "is not available; connect",
        ],
        cause: Some(Cause::NoDrive),
    },
    Fault {
        title: ("El enlace apunta a otro sitio", "The link points somewhere else"),
        what: ("Donde debía estar el enlace de PathShift hay otro, una carpeta normal o nada. Alguien o algún programa lo cambió.", "Where the PathShift link should be there is another one, a normal folder or nothing. Someone or some program changed it."),
        data: SAFE,
        todo: ("Pulsa «Revisar» en Mis enlaces: si se puede arreglar, te ofrecerá «Reparar».", "Press «Check» in My links: if it can be fixed, it offers «Repair»."),
        marks: &[
            "ya no es un enlace", "is no longer a link", "ya no apunta a", "no longer points to", "el enlace apunta a", "the link points to", "es un enlace que no apunta a", "is a link that does not point to",
            "El enlace ahora apunta a", "The link now points to", "cambió el enlace por una carpeta nueva", "replaced the link with a new folder",
            "hay una carpeta normal; no se toca", "there is a normal folder at", "no es un enlace", "is not a link",
        ],
        cause: None,
    },
    Fault {
        title: ("El enlace desapareció", "The link disappeared"),
        what: ("Alguien borró el enlace, pero la carpeta a la que apuntaba sigue ahí.", "Someone deleted the link, but the folder it pointed to is still there."),
        data: ("Siguen en el sitio que dice el mensaje.", "It is still in the place the message says."),
        todo: ("Pulsa «Reparar» en Mis enlaces para rehacerlo.", "Press «Repair» in My links to remake it."),
        marks: &["El enlace desapareció, pero", "The link disappeared, but"],
        cause: None,
    },
    Fault {
        title: ("No se encuentran tus datos", "Your data cannot be found"),
        what: ("La carpeta a la que apuntaba el enlace no está donde se guardó: se renombró, se movió o se borró.", "The folder the link pointed to is not where it was saved: it was renamed, moved or deleted."),
        data: ("PathShift no los borró. Pueden estar en otra carpeta, en la Papelera o en un disco desconectado.", "PathShift did not delete it. It may be in another folder, in the Recycle Bin or on a disconnected drive."),
        todo: ("Búscalos por su nombre y mira en la Papelera. Si vuelven a su sitio, pulsa «Revisar». No liberes el respaldo mientras tanto.", "Search for it by name and look in the Recycle Bin. Once it is back in its place, press «Check». Do not free the backup meanwhile."),
        marks: &[
            "No se encuentra ", " cannot be found: was it", "tampoco encuentro tus datos", "I cannot find your data", "no se encuentran tus datos", "your data cannot be found", "no es una carpeta con tus datos",
            "is not a folder with your data", "ya no existe", "no longer exist",
        ],
        cause: None,
    },
    Fault {
        title: ("Problema con el enlace", "Problem with the link"),
        what: ("Al revisarlo, Windows respondió con algo que no es lo habitual.", "When checking it, Windows answered something unusual."),
        data: SAFE,
        todo: ("Comprueba que el disco esté conectado y pulsa «Revisar».", "Check that the drive is connected and press «Check»."),
        marks: &["Problema con el enlace", "Problem with the link", " con problemas.", " with problems."],
        cause: None,
    },
    Fault {
        title: ("Ese disco cambia algunos nombres", "That drive changes some names"),
        what: ("Los discos con formato FAT32 o exFAT quitan el punto del final de los nombres. Un programa ya no encontraría sus archivos.", "Drives formatted as FAT32 or exFAT remove the dot at the end of names. A program would no longer find its files."),
        data: ("El original sigue en su sitio, con sus nombres.", "The original is still in its place, with its names."),
        todo: ("Elige otro disco, o quita el punto final a ese nombre si es una carpeta tuya.", "Choose another drive, or remove the final dot from that name if it is a folder of yours."),
        marks: &["no salió con los mismos nombres", "did not keep the same names"],
        cause: None,
    },
    Fault {
        title: ("La copia no salió igual", "The copy did not match"),
        what: ("Se copiaron menos o más archivos de los que había. Suele ser un programa escribiendo dentro mientras se copiaba.", "Fewer or more files were copied than there were. Usually a program was writing inside during the copy."),
        data: ("El original sigue siendo el bueno y está en su sitio.", "The original is still the good one and is in its place."),
        todo: ("Cierra los programas que usen esa carpeta y vuelve a intentarlo.", "Close the programs that use that folder and try again."),
        marks: &["la copia no coincide", "the copy does not match", "la copia de vuelta no coincide", "the copy back does not match"],
        cause: None,
    },
    Fault {
        title: ("No hay permiso para crear symlinks", "No permission to create symlinks"),
        what: ("Windows solo deja crear este tipo de enlace con el Modo de desarrollador o como administrador.", "Windows only allows this type of link with Developer Mode or as administrator."),
        data: UNTOUCHED,
        todo: ("Elige Junction, que no lo necesita y sirve igual para carpetas.", "Choose Junction, which does not need it and works just as well for folders."),
        marks: &["Sin permiso para crear symlinks", "No permission to create symlinks", "Se requiere Developer Mode", "needs Developer Mode (or", "NO se pueden crear symlinks", "symlinks CANNOT be created"],
        cause: Some(Cause::NoSymlinks),
    },
    Fault {
        title: ("Ese tipo de enlace no sirve aquí", "That type of link does not work here"),
        what: ("Los hardlinks solo valen para archivos sueltos del mismo disco, no para carpetas.", "Hardlinks only work for single files on the same drive, not for folders."),
        data: UNTOUCHED,
        todo: ("Elige Junction o Symlink.", "Choose Junction or Symlink."),
        marks: &["Hardlink solo sirve", "Hardlink only works", "un hardlink no sirve", "a hardlink does not work", "todavía no está implementado", "is not implemented yet"],
        cause: None,
    },
    Fault {
        title: ("No es una carpeta", "It is not a folder"),
        what: ("Elegiste un archivo o un enlace, y aquí solo valen carpetas de verdad.", "You chose a file or a link, and only real folders work here."),
        data: UNTOUCHED,
        todo: ("Elige la carpeta que lo contiene.", "Choose the folder that holds it."),
        marks: &["El origen es un archivo", "The source is a file", "no es una carpeta", "is not a folder", "is not a real folder", "es un enlace, no una carpeta", "it is a link, not a folder"],
        cause: Some(Cause::NotAFolder),
    },
    Fault {
        title: ("Ese nombre no sirve", "That name cannot be used"),
        what: ("Windows no admite algunos signos (\\ / : * ? \" < > |), ciertos nombres reservados ni las rutas demasiado largas.", "Windows does not accept some signs (\\ / : * ? \" < > |), certain reserved names or paths that are too long."),
        data: UNTOUCHED,
        todo: ("Escribe otro nombre, más corto y sin signos.", "Type another name, shorter and without signs."),
        marks: &["ese nombre no sirve", "that name cannot be used"],
        cause: Some(Cause::BadName),
    },
    Fault {
        title: ("Ya hay algo con ese nombre", "Something with that name already exists"),
        what: ("PathShift nunca escribe encima de una carpeta que ya existe: tus archivos se mezclarían con los suyos.", "PathShift never writes over a folder that already exists: your files would mix with the ones in it."),
        data: UNTOUCHED,
        todo: ("Usa el nombre libre que te propone o elige otro lugar. Al deshacer, aparta antes la carpeta que estorba.", "Use the free name it suggests or choose another place. When undoing, first set aside the folder in the way."),
        marks: &["ya existe", "Ya existe", "already exists"],
        cause: Some(Cause::Exists),
    },
    Fault {
        title: ("La carpeta no existe", "The folder does not exist"),
        what: ("No hay nada en esa ruta. Puede estar mal escrita, o la carpeta se movió o se borró.", "There is nothing at that path. It may be misspelled, or the folder was moved or deleted."),
        data: UNTOUCHED,
        todo: ("Comprueba la ruta o elige la carpeta con el botón, sin escribirla.", "Check the path or choose the folder with the button instead of typing it."),
        marks: &["no existe", "does not exist", "no se encuentra ", " cannot be found", "no se encontró ", " was not found"],
        cause: Some(Cause::Missing),
    },
    Fault {
        title: ("El respaldo cambió después de mover", "The backup changed after moving"),
        what: ("Un programa que ya estaba abierto pudo seguir guardando en la carpeta vieja, y eso no está en la nueva.", "A program that was already open may have kept saving in the old folder, and that is not in the new one."),
        data: ("Están los dos: los del enlace y el respaldo, sin tocar.", "Both are there: the ones of the link and the backup, untouched."),
        todo: ("Cierra el programa y compara el respaldo con tu carpeta. Copia lo que falte y luego manda tú el respaldo a la Papelera.", "Close the program and compare the backup with your folder. Copy what is missing and then send the backup to the Recycle Bin yourself."),
        marks: &["después de mover: puede que", "after moving: a program may"],
        cause: None,
    },
    Fault {
        title: ("Un programa creó otra carpeta en su lugar", "A program created another folder in its place"),
        what: ("Pasó justo mientras PathShift trabajaba con la carpeta. Quiso apartar la nueva con otro nombre, pero algo la está usando.", "It happened just while PathShift was working on the folder. It tried to set the new one aside under another name, but something is using it."),
        data: ("Están completos, donde dice el mensaje. No se borró nada.", "It is complete, where the message says. Nothing was deleted."),
        todo: ("Cierra ese programa y pulsa «Revertir» en el aviso de arriba: la nueva se aparta sin borrarla y vuelven tus datos.", "Close that program and press «Revert» in the notice at the top: the new one is set aside without deleting it and your data comes back."),
        marks: &["un programa creó otra carpeta en", "a program created another folder at"],
        cause: None,
    },
    Fault {
        title: ("El respaldo no está donde debía", "The backup is not where it should be"),
        what: ("No hay respaldo que quitar: ya se liberó, se borró a mano o esa operación nunca lo tuvo.", "There is no backup to remove: it was already freed, deleted by hand or that operation never had one."),
        data: SAFE,
        todo: ("Nada. Pulsa «Revisar» en Mis enlaces para poner la lista al día.", "Nothing. Press «Check» in My links to refresh the list."),
        marks: &["el original no está en", "the original is not at", "no tiene respaldo que liberar", "has no backup to free", "esto ya no hace falta", "this is no longer needed"],
        cause: None,
    },
    Fault {
        title: ("Eso no se puede hacer con este enlace", "That cannot be done with this link"),
        what: ("La operación está en otro momento: no se terminó, ya se deshizo, el enlace no es de PathShift o hay otra más nueva sobre la misma carpeta.", "The operation is at another point: it did not finish, it was already undone, the link is not from PathShift or there is a newer one on the same folder."),
        data: UNTOUCHED,
        todo: ("Pulsa «Revisar» y usa los botones que salen en la fila: son los que valen ahora.", "Press «Check» and use the buttons shown in the row: those are the ones that work now."),
        marks: &[
            "solo se reparan operaciones completadas", "only completed operations can be repaired", "solo se puede deshacer una operación completada", "only a completed operation can be undone",
            "este enlace no lo creó PathShift", "PathShift did not create this link", "solo se pueden descartar sobrantes", "leftovers can only be discarded", "una operación más reciente usa", "a newer operation uses",
            "solo se puede dejar de vigilar", "only a registered link can be unwatched", "todavía tiene algo que gestionar", "still has something to manage", "operación no encontrada", "operation not found",
            "hay una operación a medias en esa carpeta", "there is an unfinished operation in that folder", "dentro hay un enlace", "there is a link inside",
        ],
        cause: None,
    },
    Fault {
        title: ("PathShift se negó a borrar", "PathShift refused to delete"),
        what: ("Solo borra enlaces y copias que hizo él. Esto no lo parecía, así que lo dejó como estaba.", "It only deletes links and copies it made. This did not look like one, so it left it alone."),
        data: ("Siguen ahí, sin tocar.", "It is still there, untouched."),
        todo: ("Abre la carpeta y mira qué es. Si no la necesitas, bórrala tú.", "Open the folder and see what it is. If you do not need it, delete it yourself."),
        marks: &["no es una copia temporal de PathShift", "is not a PathShift temporary copy"],
        cause: None,
    },
    Fault {
        title: ("Un nombre que la Papelera no admite", "A name the Recycle Bin does not take"),
        what: ("Dentro del respaldo hay algo cuyo nombre acaba en punto o en espacio, y Windows no sabe mandarlo a la Papelera.", "Inside the backup there is something whose name ends in a dot or a space, and Windows cannot send it to the Recycle Bin."),
        data: ("El respaldo sigue en su sitio, y la carpeta movida funciona igual.", "The backup is still in its place, and the moved folder works as usual."),
        todo: ("En el modo experto, activa «Borrar para siempre» y vuelve a pulsar «Liberar espacio». Así no pasa por la Papelera y no se puede recuperar.", "In expert mode, turn on «Delete forever» and press «Free space» again. That way it skips the Recycle Bin and cannot be recovered."),
        marks: &["la Papelera no admite nombres", "the Recycle Bin does not take names"],
        cause: None,
    },
    Fault {
        title: ("La Papelera no lo aceptó", "The Recycle Bin did not take it"),
        what: ("Se canceló la pregunta de Windows, o es demasiado grande para la Papelera de ese disco.", "The Windows question was cancelled, or it is too big for that drive's Recycle Bin."),
        data: ("El respaldo sigue en su sitio.", "The backup is still in its place."),
        todo: ("Vuelve a intentarlo y acepta la pregunta. Si es por tamaño, haz más grande la Papelera en sus Propiedades.", "Try again and accept the question. If it is the size, make the Recycle Bin bigger in its Properties."),
        marks: &["no se envió a la Papelera", "it was not sent to the Recycle Bin", "la Papelera rechazó", "the Recycle Bin refused", "No se pudo quitar el original", "The original could not be removed"],
        cause: None,
    },
    Fault {
        title: ("Se canceló", "It was cancelled"),
        what: ("Se respondió que no a una pregunta de Windows, por ejemplo la de permiso de administrador.", "A Windows question was answered with no, for example the one about administrator permission."),
        data: UNTOUCHED,
        todo: ("Si fue sin querer, vuelve a intentarlo y acepta.", "If it was by accident, try again and accept."),
        marks: &["operación cancelada", "operation cancelled"],
        cause: Some(Cause::Declined),
    },
    Fault {
        title: ("El disco está protegido o falla", "The drive is protected or failing"),
        what: ("El disco no deja escribir, o Windows encontró datos que no puede leer. Puede estar dañado.", "The drive cannot be written to, or Windows found data it cannot read. It may be damaged."),
        data: ("PathShift no los cambió, pero el disco puede estar fallando.", "PathShift did not change it, but the drive may be failing."),
        todo: ("Guarda en otro sitio lo importante y revisa el disco: en el Explorador, Propiedades, Herramientas, Comprobar.", "Save anything important elsewhere and check the drive: in File Explorer, Properties, Tools, Check."),
        marks: &[],
        cause: Some(Cause::BadDrive),
    },
    Fault {
        title: ("Windows negó el permiso", "Windows denied access"),
        what: ("El archivo o la carpeta es de otro usuario, de Windows o de un programa protegido. A veces es solo un antivirus mirándolo.", "The file or folder belongs to another user, to Windows or to a protected program. Sometimes it is just an antivirus looking at it."),
        data: SAFE,
        todo: ("Espera un momento y repite. Si sigue igual, abre PathShift como administrador.", "Wait a moment and try again. If nothing changes, open PathShift as administrator."),
        marks: &[],
        cause: Some(Cause::Denied),
    },
    Fault {
        title: ("El enlace no funcionó al probarlo", "The link did not work when tested"),
        what: ("Se creó, pero no se podían leer tus archivos a través de él, así que PathShift lo quitó.", "It was created, but your files could not be read through it, so PathShift removed it."),
        data: SAFE,
        todo: ("Prueba con otro tipo de enlace o con otro disco. Los de red y algunos USB no los admiten.", "Try another type of link or another drive. Network drives and some USB ones do not support them."),
        marks: &["el enlace se creó pero no se pudo leer", "the link was created but could not be read"],
        cause: None,
    },
    Fault {
        title: ("No se sabe cuánto espacio hay", "The free space is unknown"),
        what: ("Windows no dijo cuánto sitio libre queda en el destino. Pasa con algunos discos de red.", "Windows did not say how much free space is left at the destination. It happens with some network drives."),
        data: UNTOUCHED,
        todo: ("Mira tú en el Explorador si cabe, o elige otro disco.", "Check in File Explorer whether it fits, or choose another drive."),
        marks: &["No se pudo comprobar el espacio libre", "Could not check the destination's free space"],
        cause: None,
    },
    Fault {
        title: ("Los datos de PathShift están dañados", "PathShift's data is damaged"),
        what: ("No se puede leer el registro de lo que se ha movido. Sin él no se mueve nada, por seguridad.", "The record of what was moved cannot be read. Without it nothing is moved, for safety."),
        data: ("Tus carpetas y enlaces siguen funcionando: solo falla la lista.", "Your folders and links keep working: only the list fails."),
        todo: ("Mira en Configuración, Avanzado, dónde están los datos. Si la carpeta está en un disco externo, conéctalo. No borres nada de esa carpeta.", "See in Settings, Advanced, where the data is. If the folder is on an external drive, plug it in. Do not delete anything from that folder."),
        marks: &[
            "está dañado:", "is damaged:", "No se pudo abrir el registro", "Could not open the operations log", "The operations log could not be opened", "no se pudo abrir el registro", "the operations log could not be opened",
            "No se pueden leer los datos", "The data cannot be read", "%LOCALAPPDATA%",
        ],
        cause: None,
    },
    Fault {
        title: ("No se pudo escribir el registro", "The record could not be written"),
        what: ("Antes de cada paso PathShift apunta lo que va a hacer. Si no puede apuntarlo, no lo hace.", "Before each step PathShift writes down what it is about to do. If it cannot, it does not do it."),
        data: UNTOUCHED,
        todo: ("Comprueba que haya espacio en el disco donde PathShift guarda sus datos (Configuración, Avanzado).", "Check that there is room on the drive where PathShift keeps its data (Settings, Advanced)."),
        marks: &["No se pudo escribir el registro", "Could not write the operations log"],
        cause: None,
    },
    Fault {
        title: ("No se guardó el ajuste", "The setting was not saved"),
        what: ("Windows no dejó escribir el archivo de ajustes o el menú del Explorador.", "Windows did not allow writing the settings file or the File Explorer menu."),
        data: UNTOUCHED,
        todo: ("Comprueba que la carpeta de datos esté disponible y con espacio, y repite el cambio.", "Check that the data folder is available and has room, and make the change again."),
        marks: &[
            "No se pudo guardar el ajuste", "The setting could not be saved", "No se pudo cambiar la carpeta", "The folder could not be changed", "No se pudo cambiar el menú", "The Explorer menu could not be changed",
            "No se pudo guardar la lista", "The list could not be saved",
        ],
        cause: None,
    },
    Fault {
        title: ("No se abrió la ventana de Windows", "The Windows window did not open"),
        what: ("PathShift pidió abrir la configuración de Windows, o abrirse como administrador, y Windows no lo hizo.", "PathShift asked to open Windows settings, or to run as administrator, and Windows did not do it."),
        data: UNTOUCHED,
        todo: ("Ábrelo tú: clic derecho en PathShift, «Ejecutar como administrador».", "Open it yourself: right-click PathShift, «Run as administrator»."),
        marks: &["No se pudo abrir la configuración", "Settings could not be opened", "No se pudo abrir como administrador", "It could not be opened as administrator"],
        cause: None,
    },
    Fault {
        title: ("No se pudo buscar una versión nueva", "The check for a new version failed"),
        what: ("PathShift no pudo hablar con GitHub, donde se publica.", "PathShift could not reach GitHub, where it is published."),
        data: UNTOUCHED,
        todo: ("Revisa tu conexión y prueba más tarde. Todo lo demás funciona sin internet.", "Check your connection and try later. Everything else works offline."),
        marks: &["no se pudo consultar GitHub", "GitHub could not be reached", "No se pudo buscar", "The check failed"],
        cause: None,
    },
    Fault {
        title: ("Todavía está trabajando", "It is still working"),
        what: ("Cerrar PathShift ahora dejaría una operación a medias.", "Closing PathShift now would leave an operation unfinished."),
        data: ("Están bien mientras termina.", "They are fine while it finishes."),
        todo: ("Espera a que acabe. La barra de tareas enseña cuánto falta.", "Wait for it to finish. The taskbar shows how much is left."),
        marks: &["Hay una operación en curso", "An operation is in progress"],
        cause: None,
    },
    Fault {
        title: ("No se pudo copiar un archivo", "A file could not be copied"),
        what: ("La copia se paró en el archivo que dice el mensaje.", "The copy stopped at the file named in the message."),
        data: ("El original sigue completo en su sitio.", "The original is still complete in its place."),
        todo: ("Mira si ese archivo se abre bien y si el otro disco sigue conectado. Después repite.", "See whether that file opens and whether the other drive is still connected. Then try again."),
        marks: &["no se pudo copiar", "could not be copied"],
        cause: None,
    },
    Fault {
        title: ("Se detuvo de golpe", "It stopped suddenly"),
        what: ("Algo inesperado cortó el trabajo. Es un fallo de PathShift, no tuyo.", "Something unexpected cut the work short. It is a PathShift bug, not your fault."),
        data: ("No se borró nada. Si quedó algo a medias, saldrá un aviso con «Revertir».", "Nothing was deleted. If something was left halfway, a notice with «Revert» shows up."),
        todo: ("Cierra y abre PathShift. Si se repite, cuéntalo en la página del proyecto en GitHub, sin poner rutas personales.", "Close and open PathShift. If it happens again, report it on the project's GitHub page, without personal paths."),
        marks: &["inesperadamente", "unexpectedly"],
        cause: None,
    },
    Fault {
        title: ("No se hizo el cambio", "The change was not made"),
        what: ("Uno de los pasos falló. El propio mensaje dice cuál.", "One of the steps failed. The message itself says which one."),
        data: ("Están como al principio: PathShift deshizo lo que llevaba hecho.", "It is as it was: PathShift undid what it had done."),
        todo: ("Lee la causa en el mensaje, arréglala y vuelve a intentarlo.", "Read the cause in the message, fix it and try again."),
        marks: &[
            "Se revirtió todo", "Everything was rolled back", "No se hizo nada. Problemas", "Nothing was done. Problems", "no se pudo deshacer", "could not undo", "No se pudo mover", "It could not be moved", "No se pudo con",
            "It was not possible with", "con problemas: ", "with problems: ",
        ],
        cause: None,
    },
    Fault {
        title: ("Otro error de Windows", "Another Windows error"),
        what: ("Windows respondió con un error poco común. El número del mensaje dice cuál.", "Windows answered with an uncommon error. The number in the message says which one."),
        data: SAFE,
        todo: ("Repite la operación. Si sigue igual, busca en internet «error» y ese número.", "Try again. If nothing changes, search the web for «Windows error» and that number."),
        marks: &["os error "],
        cause: None,
    },
];
