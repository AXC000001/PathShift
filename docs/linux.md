# PathShift en Linux

El plan por etapas y el catálogo de lo que cambia. Meta: la 0.4.0 en Windows y Linux, con un solo código y un solo
Release (`.exe`, AppImage y `.tar.gz`).

**La ventana no se ha usado todavía en un Linux de verdad**: lo hecho se prueba en las máquinas de GitHub, sin escritorio ni
discos externos; ahí solo se comprueba que abre y dibuja, en una pantalla de mentira. Los otros discos de esas pruebas son archivos que Linux conecta como si lo fueran (ext4, btrfs y FAT32).
Lo marcado «por probar» sale de cómo funciona Linux, no de una prueba.

## Etapas

Cada una termina con clippy y pruebas sin avisos, y se enseña antes de seguir. Windows no cambia en ninguna.

| Etapa | Qué | Estado |
|---|---|---|
| 1. Separar | Lo de Windows, en `core/sys`, `core/safe_fs/` y `ui/sys`; los errores, por causa; `windows-sys` y `junction`, solo en Windows | Hecha |
| 2. Vigilante | GitHub compila, pasa clippy y prueba en los dos sistemas (`ci.yml`) | Hecha |
| 3. Base | Rutas, discos, carpetas prohibidas, bloqueo, guardado seguro y números de error de Linux | Hecha |
| 4. Motor | Copiar, comprobar, ver qué está en uso, apartar, enlazar, deshacer y Papelera. La más delicada | Hecha; falta probarla en una PC |
| 5. Interfaz | Barra, discos, atajos, textos y Ayuda | Hecha; falta probarla en una PC |
| 6. Entrega | Revisión final, AppImage y `.tar.gz` | Pendiente |

Mover y deshacer con la ventana se prueba en un Linux de verdad (CachyOS) y con carpetas de prueba, antes de la 6.

## Cómo está organizado

```
src/core/sys.rs             elige el sistema al compilar
src/core/sys/windows/       lo que se le pregunta o pide a Windows, un archivo por tema
src/core/safe_fs/windows.rs cómo borra Windows; solo lo puede llamar safe_fs, que decide qué se borra
src/core/cause.rs           por qué falló algo, igual en todos los sistemas
src/ui/sys/windows/         ventana, ventanita de listas, bandeja, barra de tareas y Explorador
```

Al lado, con las mismas piezas y los mismos nombres, `sys/linux/` y `safe_fs/linux.rs`. Quien las usa no sabe en qué sistema
está. Si falta una, no compila: `cargo clippy --all-targets --target x86_64-unknown-linux-gnu` lo dice desde Windows.

| Pieza de `core/sys` | Qué contesta o hace |
|---|---|
| `paths` | Raíz, etiqueta y forma de comparar rutas; `same_disk` |
| `disks` | Qué discos hay, cuáles son, cuánto les cabe y qué admiten |
| `places` | Carpetas prohibidas, de programas y de la nube; dónde van los datos; atajos de fábrica |
| `files` | Que llegue al disco, abrir sin compartir, tamaño y fecha, de quién es, solo en la nube |
| `copy`, `links` | Copiar una carpeta (`Copying`); crear, distinguir y copiar enlaces |
| `in_use`, `processes` | Quién tiene algo abierto; cómo se llama, si se puede cerrar y cómo |
| `causes` | Qué quiere decir cada número de error |
| `desktop` | Idioma, claro u oscuro, animaciones, rueda, permisos y versión |
| `awake`, `power`, `tools` | No suspender, batería y apagar; programas del sistema |
| `alert`, `clipboard` | Mensaje sin ventana; archivos copiados |
| `taste` (solo Linux) | Colores, animaciones y rueda elegidos en el escritorio; lo usa `desktop` |
| `app_menu`, `shell_menu` | PathShift en el menú de aplicaciones (o en Inicio); clic derecho |
| `elevate` | Abrir como administrador |

## Cómo se decide en Linux

- **Disco:** la carpeta más honda de `/proc/self/mountinfo` que contiene la ruta (`mounts`). Un disco btrfs suele estar en
  varias (`/`, `/home`…): se enseña una vez, y pasar algo de una a otra es copiar, pero sin ganar espacio (se avisa).
- **Mismo disco:** misma carpeta de conexión y mismo número de disco, preguntado. Ante la duda se copia.
- **Quién es un disco:** su UUID, resumido en el número que en Windows es la serie, y dónde estaba conectado. Al
  desconectarlo su carpeta puede seguir ahí, vacía: por eso se comprueba (`is_here`).
- **Prohibido:** lo del sistema, también si se llega por un enlace (`holds` compara la carpeta en sí, no el nombre); la casa,
  `.config`, `.local/share` y `.cache` enteras, aunque sí lo de dentro; llaves, Papelera, Flatpak y Snap, con todo.
- **NTFS, exFAT y FAT32:** como origen se bloquean y como destino avisan, porque no guardan los permisos de Linux.
- **Discos que abre el gestor de archivos:** aviso propio (`Plug::ByHand`), porque tras reiniciar no están.
- **Guardar:** además del archivo se lleva al disco su carpeta; las carpetas se renombran con `RENAME_NOREPLACE`.
- **Una sola ventana:** `flock`. Solo vale entre dos PathShift.
- **Copiar:** contenido, huecos, permisos, fechas, etiquetas y archivos con dos nombres. Lo que el destino no sabe guardar se
  deja pasar; un fallo al escribir, nunca. Las carpetas se cierran al final: una de solo lectura no dejaría llenarla.
- **Dueño:** sin ser administrador la copia sería siempre nuestra. Lo de `root` avisa; lo de otro usuario (contenedores) bloquea
  si hay que copiar.
- **Nombres:** FAT32 y exFAT quitan el punto final. Se comprueba que la copia tenga los mismos nombres; si no, se revierte.
- **Enlaces de dentro:** se copian tal cual. Los que buscan algo de fuera contando desde su sitio (`../..`) avisan.
- **En uso:** `/proc` (archivos abiertos, carpeta de trabajo y archivos editados como memoria), discos guardados en un archivo y
  memoria en disco. Se mira entero dos veces. Con algo abierto se bloquea y se dice quién, pero PathShift no cierra
  programas en Linux.
- **Apartar:** Linux deja, aunque esté en uso. Se mira justo antes y justo después; si algo cambió, se revierte. Lo mismo al deshacer.
- **Respaldo:** al apartarlo se apunta cómo quedó (`Operation.backup_mark`), y también lo que sobra tras deshacer
  (`spare_mark`). Si después cambió, no se quita. Igual en Windows.
- **Revertir tras un apagón** (`mover/rollback.rs`, igual en Windows): con el enlace ya puesto, el movimiento terminó y no se toca
  nada. Del destino solo se quita la copia de PathShift sin cambios; si el disco no está, se dice que allí puede quedar una.
- **Parecía el mismo disco y no lo era** (`EXDEV`): se copia, si cabe.
- **Otro disco conectado dentro:** ni se copia ni se borra nada (`place::drive_inside`).
- **Papelera:** la del usuario si es su mismo disco y, si no, la del disco (`.Trash-1000`). Nunca copia ni borra: si no puede, el
  respaldo se queda.
- **No suspender:** `systemd-inhibit`. **Apagar:** `systemctl poweroff`, sin forzar.

### La interfaz

- **Es la misma.** Cambia lo que depende del sistema, y cada pieza dice si aquí existe: `links::KINDS` (los tipos de enlace),
  `ASKS_PERMISSION` (el permiso de los symlinks), `OFFERED` (bandeja y clic derecho), `elevate::possible`, `window::takes_drops`.
  Lo que no existe no sale; con un solo tipo de enlace tampoco sale su selector.
- **Barra de arriba:** la nuestra (`ui/sys/linux/window_bar`). Mover, estirar y el menú de la ventana se le piden al escritorio. Con
  `PATHSHIFT_SYSTEM_BAR=1` queda la del escritorio, por si en alguno falla.
- **Colores, animaciones y rueda:** los del escritorio, preguntados por el portal y, en KDE, leídos de sus ajustes (`taste`). Si no
  contesta: animaciones encendidas y tres líneas por giro.
- **Discos:** por el nombre de su carpeta (`volume::drive_name`; `/` es «Sistema»). Uno donde no se puede escribir sale en la tarjeta,
  pero no se ofrece como destino.
- **Menú de aplicaciones:** `~/.local/share/applications/pathshift.desktop` y su icono, solo si se enciende en Configuración. Con Wayland el
  icono de la ventana sale de ahí, porque el archivo se llama como la ventana (`app_id`): sin él puede verse uno genérico. Lleva una marca
  propia (`X-PathShift-Entry`): una entrada con ese nombre que no puso PathShift no se toca. **Por probar** en una PC.
- **«Ver»:** se le pide al gestor de archivos del escritorio, sea cual sea, que seleccione el enlace (`FileManager1`). Si no hay ninguno que
  sepa, `xdg-open` abre la carpeta donde está. **Por probar** en una PC.
- **Escribir o pegar una ruta:** también `~/…` y `file://…` (`preflight::spelled_out`).
- **Textos:** `{SYSTEM}`, `{BIN}` y `os!(Windows, Linux)`, en `core/i18n`. En la Ayuda, un error sin título (`NOT_HERE`) no pasa en ese
  sistema y no sale. Una prueba falla si en Linux se fuera a leer algo de Windows (`linux_never_talks_about_windows`).

### Lo que no se puede ver

- Los programas de otros usuarios, en `/proc`. Lo que cambien se nota al apartar y, después, al liberar.
- Un contenedor que ve la carpeta con otra ruta (`podman -v`): su nombre no coincide. Lo cubre la marca del respaldo.
- FAT32 guarda la hora de dos en dos segundos: al deshacer desde ahí, un cambio del mismo tamaño en ese rato no se notaría. Por eso
  también se mira qué está abierto.

## Pruebas que en Linux esperan

- `ignore = "comprueba cosas de Windows"`: se quedan. Lo parecido de Linux se prueba en `sys/linux/` y en `mover/tests/linux.rs`.
- `ignore = "necesita otros discos"`: las pasa GitHub, que los prepara en `ci.yml`.
- Para una ruta que no existe, `test_util::full("a/b")`: `C:\a\b` o `/a/b`. En otro disco, `other`. Solo cambiar las barras, `native`.
- La ventana, en GitHub: se abre con Xvfb, tiene que seguir viva y dibujar algo. La foto queda en el resultado (`ventana-linux`).
- El programa, para probarlo en una PC antes de la etapa 6: el Release `prueba-linux`, con su guía (`docs/prueba-linux.md`). Lo renueva GitHub
  cuando todo sale bien en la rama `linux`. Al publicar la 0.4.0 se quita, con su trabajo de `ci.yml`.

## Pendiente, por etapa

- **Antes de la 6, en una PC:** la barra y sus botones (con Wayland y con X11: `WAYLAND_DISPLAY= ./pathshift`), Ctrl + V con carpetas
  copiadas, colores y animaciones de KDE, abrir PathShift dos veces, mover y deshacer carpetas de prueba, un disco externo, que la PC
  no se suspenda al copiar y «Apagar al terminar».
- **6:** en una AppImage, los programas que abre PathShift (`curl`, gestor de archivos, `systemctl`) no deben heredar su `LD_LIBRARY_PATH`.

## Resumen del catálogo

Hecho antes de la etapa 1: los archivos se nombran como estaban entonces. Lo de Windows de cada uno está ahora en `sys`.

| Grupo | Archivos | Qué significa |
|---|---|---|
| A. Habla con Windows | 36 de 107 | Hace falta una versión para Linux de esa parte (no del archivo entero) |
| B. Da por hecho Windows | 38 de 107 | Letras de disco, textos, mayúsculas o rutas de prueba. Ajustes pequeños |
| C. No se toca | 33 de 107 | Sirve igual (como mucho, un comentario) |

- Las librerías que usa PathShift ya compilan para Linux. Se añadió `rustix`, que ya venía dentro de otras.
- Muchas pruebas usan `C:\`, `cmd.exe` o `icacls` y necesitan su equivalente. Las que solo querían un enlace ya usan `test_util::link`.

## Lo que el compilador NO avisa (lo más importante)

1. **«¿Es el mismo disco?»** se decide por la letra (`volume`, en `core/sys/windows/paths`). En Linux todas las rutas empiezan por `/`: diría
   siempre que sí. Hay que preguntar por el disco real, y si aun así Linux se niega a mover al instante, copiar.
2. **Renombrar puede pisar.** En Linux, renombrar una carpeta encima de otra vacía la sustituye sin avisar. Hay que usar la
   variante que se niega si ya existe algo (`renameat2` con `RENAME_NOREPLACE`).
3. **Los números de error cambian.** El 5 es «acceso denegado» en Windows y «error de lectura del disco» en Linux; el 39 es
   «disco lleno» en uno y «carpeta no vacía» en el otro. La Ayuda daría una explicación equivocada, y
   `sync` daría por buenos errores que no lo son (1 y 50). Por eso el programa pregunta por la causa (`core/cause`), no por el número.
4. **Carpeta en uso.** Windows impide apartarla; Linux no. Un programa seguiría escribiendo en el respaldo sin que nadie lo note.
5. **Mayúsculas.** Para Linux «Datos» y «datos» son dos carpetas; hoy se tratan como la misma (`key`, en `core/sys/windows/paths`, y `batch`).
6. **Discos montados dentro de una carpeta.** El borrado y la copia no deben entrar nunca en otro disco. Si hay uno dentro, se bloquea.
7. **Nombres raros.** Linux admite nombres que no son texto válido; el registro (JSON) no puede guardarlos. Se bloquea antes, con un mensaje claro.

## A. Partes que necesitan versión para Linux (36)

### Motor
| Archivo | Hoy en Windows | En Linux | Riesgo |
|---|---|---|---|
| `core/safe_fs` | Papelera de Windows, atributos | Papelera estándar de Linux; quitar enlaces sin seguirlos; no cruzar a otro disco | **Alto** |
| `core/copier` | `CopyFileEx`, Junction | Copia propia que se puede cancelar, con permisos, fechas, atributos extendidos, huecos y enlaces duros internos; comprobación más completa | **Alto** |
| `core/mover` | Crear enlace; códigos 5, 32 y 33 | Symlink; mirar si está en uso justo antes y después de apartar, y revertir si cambió algo | **Alto** |
| `core/busy` | Abrir sin compartir y preguntar quién | Leer `/proc` (archivos abiertos, carpeta de trabajo, archivos en memoria) | **Alto** |
| `core/preflight/{paths,places,source,target}` | Letras, `\\?\`, carpetas prohibidas | Rutas con `/`, lista de prohibidas de Linux, dueño, discos montados dentro, Flatpak y Snap | **Alto** |
| `core/durable` | Vaciar memoria al disco | `fsync` del archivo **y de su carpeta**; renombrar sin pisar | **Alto** |
| `core/volume` | Letra y número de serie | Puntos de montaje e identificador del disco (UUID) | Medio |
| `core/place` | NTFS, USB, OneDrive, batería | Formato, USB, red, batería; **si el disco se conecta solo al iniciar** | Medio |
| `core/program` | Cerrar ventanas o procesos | 0.4.0: solo decir cuál es | Medio |
| `core/instance` | Archivo sin compartir | Bloqueo de archivo de Linux; carpeta de datos `~/.local/share/PathShift` | Medio |
| `core/scan`, `core/symlink`, `core/mod` | Junction y symlink | Solo symlink para carpetas | Bajo |
| `core/detector`, `core/i18n` | Registro e idioma de Windows | Claro u oscuro e idioma del escritorio | Bajo |
| `core/awake`, `core/power` | No suspender; `shutdown.exe` | `systemd-inhibit`; `systemctl poweroff`. Si no existe, se dice | Bajo |
| `core/alert`, `core/report`, `core/update` | Mensaje, versión, `curl.exe` | Mensaje en terminal o diálogo; distribución y versión; `curl` del sistema | Bajo |
| `core/clipboard` | Archivos copiados | Lista de archivos de Linux | Bajo |
| `core/elevate`, `core/shell_menu` | Administrador, clic derecho | No existen en la 0.4.0: sus botones se ocultan | Bajo |

### Ventana
| Archivo | En Linux |
|---|---|
| `ui/window_bar` | Misma barra. Mover y estirar se le piden al sistema (la librería lo permite). Reserva: la barra del sistema. **Por probar** |
| `ui/popup` | Sin ventanita aparte: la lista se abre dentro. Ese camino **ya existe** en el código |
| `ui/tray` | No en la 0.4.0. Cerrar la ventana cierra PathShift |
| `ui/taskbar` | Sin avance en el icono. La app ya funciona sin él |
| `ui/create_link` | «Examinar» usa el diálogo del escritorio (la librería ya lo trae) |
| `ui/motion`, `ui/motion/wheel` | Leer si las animaciones están apagadas en el escritorio y las líneas de la rueda |
| `ui/mod` | «Ver» abre el gestor de archivos |
| `app` | Soltar carpetas desde fuera |
| `main` | Aviso de segunda ventana y monitor recordado |

## B. Ajustes pequeños (38)

- **Discos con nombre en vez de letra:** `core/batch`, `core/health`, `core/journal`, `ui/drives`, `ui/folder_list`, `ui/shortcuts`,
  `ui/move_visual`, `ui/move_link/{page,plan,now,check}`, `ui/manager/{rows,list,totals}`, `ui/link_groups`.
- **Valores de fábrica:** `core/settings` (atajos Datos, Caché y Ajustes; enlace Symlink), `core/data_dir`.
- **Textos:** `ui/help_texts` es el que más tiene; también `core/preflight` (el archivo de arriba), `ui/settings/{effects,expert,general,look,symlinks}`, `ui/help`, `ui/unblock`, `ui/find_links`,
  `ui/move_link/notes`, `ui/manager/{confirm,job}`, `ui/theme/palette`.
- **Letra de reserva:** `ui/theme` busca Segoe UI; en Linux no la encuentra y sigue con Noto Sans. No hay que tocar `fonts()`.
- **Pruebas:** `core/preflight/tests`, `ui/dock/tests`, `ui/settings/tests`, `ui/move_link/tests`, `ui/manager/tests`, `ui/theme/tests`.

## C. Sin cambios (33)

`core/effects`, `core/interface`, `core/keys`, `ui/guide`, `ui/manager`, `ui/move_link`, `ui/move_link/run`, `ui/rate`, `ui/stepper`,
`ui/theme/{page,pieces,rows,slide,unfold}`, `ui/unseen`, `ui/dock` y `ui/dock/{attention,card,menu,room}`, `ui/settings` y
`ui/settings/{data,keyboard}`, y `ui/motion/{clock,drawn,floating,follow,lines,page,press,swap,tests,whole}`.

Aquí están el menú, la tarjeta de atajos, el teclado, los efectos y casi todas las piezas de la interfaz.

## Límites en Linux moderno (Wayland)

Vistos en el código de `winit` 0.30.13, la librería de ventanas:

- No se puede saber ni elegir la posición de la ventana: se recordará el tamaño, no el sitio.
- No llegan los archivos arrastrados desde fuera. En X11, el sistema de ventanas anterior, sí. Por eso ahí no se ofrece
  (`window::takes_drops`) y la Ayuda explica cómo hacerlo: «Agregar» o copiar y Ctrl + V.
- Una ventana minimizada no se puede restaurar desde el código. Por eso, abrir PathShift otra vez quizá no la ponga delante.

Ctrl + V con carpetas copiadas no necesita nada especial: el gestor de archivos las deja también como texto (rutas o `file://…`) y
`core/clipboard` lo entiende. **Por probar** en una PC.
