# PathShift

App de escritorio para Windows 11 y Linux (en camino: `docs/linux.md`) en Rust (eframe/egui 0.29) para gestionar
symlinks, junctions y hardlinks. Caso principal: mover carpetas pesadas de
`%APPDATA%` / `%LOCALAPPDATA%` a otro disco y dejar un enlace en su lugar.

## Cómo trabajar

- **Iterativo**: una tarea pequeña por vez, mostrar el resultado y esperar
  confirmación del usuario antes de avanzar.
- Nada se da por terminado si `cargo build`, `cargo clippy --all-targets` o
  `cargo test` tienen errores **o warnings**.
- Al final de cada paso: qué se hizo, qué archivos cambiaron y qué sigue.
- Toolchain: rustup + MSVC (VS 2022 Build Tools). Si `cargo` no está en el
  PATH de la shell: `$env:Path += ";$env:USERPROFILE\.cargo\bin"`.
- Si la app está abierta, el `.exe` está bloqueado y el build falla con
  "Acceso denegado": hay que pedir al usuario que la cierre.
- Idioma del proyecto: español (mensajes y notas). La UI es bilingüe: TODO texto
  visible va en pareja `t("es", "en")` / `tr!("es {x}", "en {x}")`
  (`core/i18n.rs`); el idioma sigue al de Windows o al elegido en Configuración.
  Lo que se dice distinto en cada sistema: `{SYSTEM}` (Windows, Linux), `{BIN}` (la Papelera, en inglés) o
  `os!(t(la de Windows), t(la de Linux))`. Un test falla si en Linux se fuera a leer algo de Windows (`ui/help.rs`).
  Los tests corren en español (por defecto): no cambiar el idioma global en tests.
- GitHub Actions: `ci.yml` (clippy -D warnings + tests en Windows y Linux, en push
  a main o linux y en PRs; en Linux, además, con otros discos) y `release.yml` (al publicar un Release adjunta pathshift.exe).
- El código NO está formateado con rustfmt: no correr `cargo fmt` (diff enorme).

## Dónde está cada cosa

- `src/core/`: el motor. No sabe nada de la interfaz (ni `egui` ni `crate::ui`), y así tiene que seguir.
  `preflight` revisa, `mover` ejecuta, `batch` junta varias, `journal` lo apunta, `safe_fs` borra, `health` vigila y repara.
- `src/ui/`: lo que se ve. `theme` (aspecto) y `motion` (movimiento) son las piezas; `manager` es «Mis enlaces»,
  `move_link` es «Mover carpeta», `create_link` es «Solo enlazar».
- Las páginas y piezas grandes van en una carpeta por tema: `theme/` (`palette`, `rows`, `slide`, `unfold`, `page`,
  `pieces`), `manager/` (`list`, `rows`, `totals`, `confirm`, `job`) y `move_link/` (`page`, `check`, `now`, `plan`,
  `run`, `notes`), `motion/` (`clock`, `follow`, `press`, `page`, `floating`, `swap`, `lines`, `wheel`, `drawn`, `whole`),
  `settings/` (un archivo por sección), `dock/` (`menu`, `card`, `room`, `attention`) y, en el motor, `core/preflight/`
  (`source`, `target`, `places`, `paths`) y `core/mover/` (`undo`, `rollback`, `release`, `aside`). El archivo de arriba guarda el estado; lo demás se sigue pidiendo como `theme::row`.
  Las pruebas, en su `tests.rs`.
- **Lo que depende del sistema va en `sys`** y en ningún otro sitio: `core/sys/windows/` (rutas, discos, archivos, enlaces,
  procesos, escritorio…), `ui/sys/windows/` (ventana, ventanita, bandeja, barra de tareas) y `core/safe_fs/windows.rs` (cómo
  se borra). `windows-sys`, `std::os::windows` y `junction` solo se usan ahí. Fuera se decide qué hacer; dentro, solo cómo.
  Al lado, `linux/` y `safe_fs/linux.rs`, con los mismos nombres: un cambio en una pieza va en las dos. El plan, qué falta y
  cómo se decide en Linux, en `docs/linux.md`. Antes de dar algo por hecho, también
  `cargo clippy --all-targets --target x86_64-unknown-linux-gnu -- -D warnings`; las pruebas de Linux las pasa GitHub.
- Los errores se preguntan por su causa (`core/cause.rs`: `Cause::Denied`, `InUse`, `Full`…), nunca por su número. Qué
  número es cada una, en el `causes.rs` de cada sistema; la Ayuda también las usa (`Fault::cause`).
- Lo que un sistema no tiene no se dibuja, y lo dice su pieza: `links::KINDS` y `ASKS_PERMISSION`, `tray::OFFERED`,
  `shell_menu::OFFERED`, `elevate::possible`, `window::takes_drops`. Fuera de `sys`, preguntar eso y no qué sistema es.
- Un disco es su `Disk::label` (la letra o la carpeta donde está conectado) para comparar, y `drive_name` para enseñarlo.
- Las pruebas corren en los dos sistemas: rutas con `test_util::full`, `other` (otro disco) y `native`, y enlaces con
  `links::USUAL`, nunca `C:\` ni Junction a secas.
- Cada archivo empieza con `//!` diciendo para qué es. Si pasa de unas 700 líneas o una función de 100, partirlo.

## Reglas de seguridad (invariantes, no negociables)

1. **Solo `core/safe_fs.rs` puede borrar.** `remove_dir_all`, `remove_dir` y
   `remove_file` están prohibidos en el resto del código vía `clippy.toml`
   (`disallowed-methods`). No usar `fs_extra` para borrar.
   - `remove_link(p)`: se niega si `p` no es un reparse point; borra solo el enlace.
   - `remove_menu_file(p)`: solo lo que PathShift pone en el menú de aplicaciones o en Inicio, por su nombre.
   - `remove_staging(p)`: solo borra carpetas con sufijo `.pathshift-partial`
     y nunca entra en enlaces internos (los quita sin seguirlos).
2. **Ningún recorrido sigue enlaces** (`walkdir` con `follow_links(false)`).
3. **Nunca borrar datos del usuario hasta haber verificado**, y siempre con
   confirmación explícita (doble para borrado definitivo). Preferir Papelera.
4. **Lista negra de rutas**: raíz de disco, `C:\Windows`, `Program Files*`,
   raíz del perfil, `AppData\Local\Packages` (apps de la Store), la carpeta
   de la propia app.
5. **Revisar = mismo código**: el preflight produce un `Plan`; la revisión (automática,
   no hay botón «Simular») lo muestra y la ejecución lo ejecuta.

## Flujo "Mover y enlazar" (máquina de estados con journal)

El estado se escribe en `%LOCALAPPDATA%\PathShift\journal.json` **antes** de
cada paso, para poder retomar o revertir si la app se cae.

| Paso | Acción | Rollback si falla aquí |
|---|---|---|
| 0 Preflight | Solo lectura: rutas válidas, origen no es enlace, destino no existe, no anidadas, espacio >= tamaño + 10 %, permisos de symlink, nada abierto dentro (`busy`). Si algo ya bloquea, NO se recorre la carpeta | nada |
| 1 Copiar | origen -> `destino.pathshift-partial` | borrar copia parcial |
| 2 Verificar copia | nº de archivos + bytes, y que el original no haya cambiado | borrar copia |
| 3 Renombrar copia | `...-partial` -> destino | borrar copia |
| 4 Apartar original | origen -> `origen.pathshift-bak` (rename atómico) y mirar otra vez si cambió | devolver el original y borrar copia |
| 5 Crear enlace | en ruta de origen -> destino | renombrar `.bak` de vuelta |
| 6 Verificar enlace | es reparse point, apunta a destino, se puede leer | `remove_link` + restaurar `.bak` |
| 7 Commit | estado = Enlazado | - |

El `.bak` **no** se borra solo: "Liberar espacio" es una acción aparte con
doble confirmación (idealmente a la Papelera).

**Deshacer**: verificar que origen es enlace al destino registrado -> copiar
destino a `origen.pathshift-restore` y verificar -> `remove_link(origen)` ->
renombrar `-restore` a origen. Los datos en destino se conservan hasta que el
usuario confirme.

## Motor

- Sin `fs_extra`: copiador propio (control de enlaces internos, progreso, verificación).
- Detectar qué programa usa la carpeta: `core/busy.rs` (cómo se pregunta, en `sys/windows/in_use.rs`; pedido por el usuario tras
  un fallo real en «apartar original»). Windows no deja renombrar una carpeta con
  algo abierto dentro (archivo, subcarpeta o carpeta de trabajo de un programa).
  Dos fases: abrir cada elemento sin compartir (rápido) y, solo de lo ocupado, pedir
  los procesos con `NtQueryInformationFile` (~9 ms cada uno). El preflight BLOQUEA
  y nombra el programa; si se abre durante la copia, lo nombra el error. Un .exe de
  dentro en marcha, sin nada abierto, solo avisa. Restart Manager se probó antes y
  se descartó (~20 s y error con 15 000 archivos).
- Permisos: la simulación BLOQUEA si Windows no deja leer algún archivo (`busy::access`, en la
  misma apertura que mira si está abierto), renombrar el origen (`busy::may_rename`) o crear en el
  destino. Nació de un fallo real a media copia. No se cambian permisos ni dueños de archivos ajenos.
- Hardlinks solo funcionan en el mismo volumen: no sirven para mover a otro disco.
- "Enlace" = `FileType::is_symlink()` (symlinks y junctions). Otros reparse points
  (archivos de OneDrive solo en la nube) son datos del usuario, no enlaces.
- Ojo: `Metadata::is_dir()` es `false` para symlinks/junctions de carpeta; para
  saber si un enlace es de carpeta mirar `FILE_ATTRIBUTE_DIRECTORY` (0x10).
- Los enlaces internos de una carpeta a mover se copian como enlaces, sin su contenido.
- El rollback mira el estado REAL del disco (no solo la etapa del journal), así
  sirve tanto tras un fallo como tras un apagón. Recuperación = solo revertir
  (no "retomar hacia delante").
- Al recorrer una carpeta, la raíz va con `preflight::verbatim` (`\\?\`): sin eso Windows quita el punto o espacio final
  de los nombres («a.» abriría «a»). Al enseñar la ruta, `strip_verbatim`.
- Tras copiar (al mover y al deshacer) `copier::Seen::changed` mira si un programa guardó algo mientras tanto: si sí, se
  revierte. Antes quedaba activa la versión vieja y la nueva solo en el respaldo. Al mover se mira otra vez con el original
  ya apartado (`mover::check_aside`), y cómo quedó se guarda en `Operation.backup_mark` (`spare_mark`, lo que sobra tras
  deshacer): si después cambió, no se quita (`mover/release.rs`).
- Si un programa crea su carpeta donde va el original o el enlace, NO es la de verdad: se sabe por el número que le da el disco
  (`Operation.home`, `files::id`). Al revertir se aparta como `*.pathshift-new` y se dice dónde quedó. «Deshacer» solo se da
  por terminado tras un apagón si la carpeta del origen es la apuntada; si no, se vuelve al enlace.
- «Revertir» tras un apagón (`mover/rollback.rs`): si el enlace ya está puesto, el movimiento TERMINÓ y solo se apunta: volver
  al respaldo perdería lo guardado desde entonces. Del destino solo se quita la copia que hizo PathShift y tal como la dejó
  (`spare_mark`); lo que no se quita (otra carpeta, copia cambiada, disco desconectado) se dice con `mover::Kept`.
- Un borrado que falla a medias lo dice (`mover::was_halfway`): «No se borró nada» solo se añade cuando es verdad.
- Para buscar lo abierto, `busy::walk` (cada carpeta DESPUÉS de lo de dentro): mientras se recorre la tenemos abierta
  nosotros, y con 24 subcarpetas tapaba al programa de verdad.
- La Papelera no admite nombres acabados en punto o espacio: se dice antes de intentarlo (`safe_fs`).
- `mover::execute` repite el preflight antes de tocar nada.
- La copia no conserva ACLs (los archivos heredan permisos del destino); sí
  atributos y fecha de modificación (CopyFileEx).
- Las dependencias se añaden en el paso que las usa (cargo avisa de las no usadas).
- Deshacer copia desde el DESTINO (datos más recientes), nunca restaura el `.bak`.
- Todo borrado de respaldos va a la Papelera (`safe_fs::recycle_owned`, solo
  `*.pathshift-bak` / `*.pathshift-old`).
Una operación deshecha no reclama los respaldos de otra posterior
(`mover::superseded`).
- «Buscar enlaces» (`core/scan.rs`, `ui/find_links.rs`): solo enlaces de carpeta; ignora los ocultos+sistema de
  Windows. Registrados = `Operation.registered`: se vigilan y reparan, nunca se deshacen ni liberan; «Dejar de
  vigilar» solo los quita del journal. Las letras de `subst` son por sesión: una app abierta como administrador no
  ve las creadas en una shell normal (y al revés).
- Reparar: al mover se guarda el nº de serie del volumen destino; si cambia la letra (D: -> X:), se encuentra por la
  serie y se rehace SOLO el enlace. Si el disco no está conectado: avisar y no tocar nada.
  Idea sin hacer: enlazar a `\\?\Volume{GUID}\...` en vez de a la letra; antes, probar que las apps lo aceptan.
- Avisos del sitio (`core/place.rs`, los pone `preflight::check_drives/check_cloud/check_copy`): BLOQUEAN un origen sin enlaces (no NTFS),
  un archivo de 4 GB o más hacia FAT32, enlaces dentro hacia un disco que no los guarda y Junction hacia la red. Solo AVISAN: disco
  externo (se pregunta el bus, un disco duro USB dice ser fijo), formato no NTFS, OneDrive, archivos solo en la nube y batería < 50 %.
- Sin ventana no hay dónde avisar: `core/alert.rs` usa un mensaje de Windows si no se pudo crear (falta el driver de video) y si PathShift
  falla (`on_crash`, en `main`). Ajustes dañados: `Settings::rescue` guarda `settings.json.bad` y sale una franja arriba.
- Destino ocupado: el plan propone un nombre libre (`preflight::free_dest`,
  «X (carpeta de origen)», p. ej. «Google (x86)», o «X (2)») con botón «Usar»; se
  vuelve a revisar solo. Decidido: NO fusionar con la carpeta existente (se mezclarían
  los archivos y no se podría deshacer).
- Nueva ubicación que ya existe = dónde guardar: se le añade el nombre de la
  carpeta a mover (`preflight::dest_in_folder`, la UI enseña el resultado sin cambiar lo escrito). Las rutas pegadas entre comillas se limpian (`clean_path`).
- «Quitar del historial» / «Limpiar historial» en Gestionar
  (`mover::can_forget` / `forget`): solo operaciones deshechas o revertidas
  SIN copias en disco; solo borra la entrada del journal, nunca archivos.
- Avisos (no bloqueos) de riesgos conocidos al recorrer el origen
  (`preflight::risk_of`): navegadores (sesiones atadas a la ruta del .exe:
  probado de verdad, mover `Program Files\Google` cerró las sesiones de
  Chrome) y antitrampas (EasyAntiCheat, BattlEye, Vanguard).
- Reparar un enlace pisado (`health::relink_replaced`): renombra la carpeta nueva a
  `*.pathshift-new` (`-2`, `-3`…) y rehace el enlace; si falla, la devuelve. Ese
  sufijo NO es borrable por `safe_fs`: son datos del usuario.
- Una sola ventana (`core/instance.rs`): `pathshift.lock` abierto sin compartir; la
  segunda deja su carpeta en `open-request.json` y se cierra. Dos a la vez pisarían
  el journal.
- Varias carpetas (pedido por el usuario para la 0.4.0; cambió su «no» a la cola de carpetas).
  `core/batch.rs`: nombres (`targets`: las que se llaman igual llevan detrás de dónde vienen, «Google PF»,
  «Google x86»), choques entre ellas y espacio sumado por disco (`check`), moverlas una por una (`run`)
  y lo pendiente en `pending.json`. Cada una es su propia operación del journal. Con UNA carpeta la
- Carpeta maestra (idea del usuario): `batch::Master` en cada `Item`; ofrece juntar SOLO las que se
  llaman igual, o meterlas en una maestra que ya exista, y nunca lo hace sola. Lo que ya hay en
  disco puede ser de otro programa: la maestra busca un nombre libre («Carpetas de X») salvo que se
  escriba ese (`fixed`), y nada se guarda dentro de los datos de otro enlace (`Known.data`). En el
  journal, `Operation.in_master`: su maestra es la carpeta que contiene a `dest`. Renombrarla
  (`health::rename_master`, desde «Mis enlaces») rehace los enlaces o deja todo como estaba; si se
  renombró a mano, `renamed_master` la encuentra para «Reparar». Soltar encima de una maestra: la
  posición se pide a Windows (`sys::window::mouse`), porque al arrastrar no llegan sucesos del ratón.
- Lo que estorba (`core/program.rs`, `ui/unblock.rs`): se pide cerrar con WM_CLOSE solo a los procesos
  que tienen algo abierto y a su «padre» del mismo .exe, no a todo lo que se llame igual (python,
  java…). Cada proceso se reconoce por número Y hora de arranque, y se comprueba justo antes. Forzar:
  siempre preguntando, y solo sin niñera o si el programa no tiene ninguna ventana (`may_force`). Nunca Windows, otra sesión, procesos vitales ni PathShift.
  Al cerrarse algo se revisa solo (`busy::Watcher`). No se cambian permisos ni dueños, ni se saltan
  archivos ilegibles.
- Comodidad: `core/sys/windows/awake.rs` (la PC no se suspende sola; se pide y se suelta en el MISMO hilo que
  copia). Ctrl + V (`App::paste`): si lo copiado son archivos, egui no avisa, así que la tecla se ve
  en `sys/windows/window_bar`; escribiendo en un campo, un texto se pega ahí. Clic derecho con varias: Windows
  abre un PathShift por carpeta; cada uno deja su línea en `open-request.json` (`core/instance.rs`,
  con el archivo bloqueado) y las de más de 30 s no valen. Atajos temporales (`Lists.temp`, los
  guarda `MoveState` y nunca van a los ajustes): sitios elegidos o usados, 4 como mucho.
- Administrador (`core/sys/windows/elevate.rs`): solo si es la misma cuenta (si no, serían otros datos). La lista
  pasa por `pending.json` (`batch::hand_over`) y la ventana nueva espera al candado (`--take-over`).
- «Cancelar» una copia (`copier::Cancel`, aprobado por el usuario): solo mientras se copia o se comprueba la
  copia, cuando el original no se ha tocado. `run_steps` lo cierra (`close`) antes de renombrar la copia: desde
  ahí se termina o se deshace solo. Cancelar = el rollback de siempre, y no cuenta como fallo
  (`MoveError::Cancelled`); con varias, las que faltan se quedan en su sitio. Se pregunta en el recuadro de la
  derecha y la copia sigue mientras tanto. Los archivos se copian con `CopyFileExW` para poder cortar uno grande.
- Motor, de la misma revisión (aprobado por el usuario). `core/durable.rs`: el registro, los ajustes y lo pendiente
  se guardan con `durable::save` (en el disco antes de seguir), nunca con `fs::write` suelto; antes de quitar un
  respaldo o un sobrante, `flush_tree` lleva la otra copia al disco, y si el disco falla no se quita nada. Las
  carpetas se renombran con `durable::rename`, que nunca pisa e insiste si algo las tiene un instante: `FRESH` (8 s) lo recién
  copiado, `SHORT` (2 s) lo del usuario, para decir pronto qué programa estorba.
- Tiempo restante (`ui/rate.rs`): según los últimos 20 s, no la media desde el principio.
- «Apagar la PC al terminar» (`core/sys/windows/power.rs`, `App::power_off`): solo a otro disco, vale para esa copia y no se
  guarda. Solo si TODO acabó bien; avisa 60 s en cualquier página y se para con «No apagar», Esc o empezando otra
  cosa. Sin forzar (`/t 0`: con espera, Windows cerraría todo a la fuerza). No probarlo de verdad en tests ni capturas.

## Configuración y modo experto

- 7a hecho y probado: «Despedir a la niñera» = modo experto. Quita SOLO las
  ventanas de confirmación (mover, liberar, deshacer, sobrantes, reparar).
  NUNCA quita: rutas prohibidas, revisión obligatoria, journal/rollback,
  Papelera en vez de borrado definitivo. Activarlo pide confirmación una vez.
- 7b hecho y probado: opciones peligrosas (solo con modo experto, cada una con
  su advertencia; al volver la niñera se apagan): «Mover en un clic» (el motor
  repite el preflight igual), «Borrar respaldos para siempre»
  (`safe_fs::delete_owned`, mismas restricciones que la Papelera), «Carpetas de
  programas» (`preflight::Options`; nunca las raíces ni `windows_component`),
  «No guardar respaldos» (`Settings.no_backups`: al terminar bien, el mismo
  `mover::release_space` de siempre; si falla, el respaldo se queda y se avisa).
  Se eligen en dos tarjetas (`theme::big_choice`) y los avisos salen dentro de la
  página, centrados, NO en ventanas.
- 7d: carpeta de datos a elección (`core/data_dir.rs`): `location.json` se queda en
  `%LOCALAPPDATA%\PathShift` y apunta a ella; el bloqueo de ventana única no se
  mueve. Si no está disponible: aviso y no se mueve nada, NUNCA historial vacío en
  silencio. Si el destino ya tiene datos, no se pisan: se pregunta.
  Rechazado a propósito: quitar el rollback, o permitir Windows / raíz / perfil / Store.
- 7c: estado de symlinks (Modo desarrollador / admin / prueba real, con
  «Volver a comprobar»), aviso al elegir Symlink sin permiso, carpeta destino
  y tipo por defecto (Junction de fábrica).
- Colores (`Settings.colors`): Según Windows (de fábrica, decidido por el usuario: claro u oscuro), Abismo,
  Profundo, Retro (los originales), Oscuro (casi negro) y Claro. El valor antiguo `PathShift` se lee como Abismo.
  Son paletas en `theme.rs`: pedir siempre `theme::colors().x` al dibujar, nunca
  guardar un color fijo; un test exige contraste >= 4.5 en todas.
- Menú Inicio o de aplicaciones (`core/sys/*/app_menu.rs`): un acceso directo o un `.desktop`, apagado hasta encenderlo en
  Configuración; al abrir se corrige si PathShift cambió de carpeta.
- Clic derecho (`core/sys/windows/shell_menu.rs`): `HKCU\Software\Classes\Directory\shell\PathShift`,
  apagado de fábrica; al abrir se pone al día la ruta del .exe. Solo rellena el origen.
- Actualizaciones (`core/update.rs`): única conexión a internet, SOLO al pulsar el
  botón, con el `curl.exe` de Windows. Nunca descargar ni instalar solo.
- Teclado (`core/keys.rs`): todas las teclas se cambian en Configuración, Teclado, menos Ctrl + V y Esc;
  dos cosas nunca comparten tecla (`Keys::set` dice de quién es). Se leen en `SettingsState::key_pressed`,
  antes que cualquier campo. `Interface::combo` solo existe para leer ajustes de la beta.
- Configuración en seis grupos: Interfaz, Efectos, General, Teclado, Avanzado y Ayuda, elegidos con el selector
  de flechas en el encabezado (pedido por el usuario). «Restaurar interfaz» solo
  toca `Settings.interface`.

## Páginas

- Menú (`ui/dock.rs`; orden: Mover carpeta, Solo enlazar, Mis enlaces, Buscar enlaces, Configuración; ninguna
  destaca sobre otra).
- «Mis enlaces» en filas: lo que necesita atención arriba; al pulsar la fila se abre debajo (`theme::fold_row`, una a
  la vez) con las rutas, deshacer o dejar de vigilar, dicho qué hace cada cosa (elegido por el usuario entre tres
  ejemplos, en vez del menú «···»). Lo deshecho o revertido sin nada pendiente, en «Historial» plegado. Una sola
  acción por fila. El aviso de enlaces rotos va abajo.
- «Mis enlaces» con muchos enlaces: las filas lejos de la vista solo dejan su hueco (`ui/unseen.rs`; medido con 200:
  de 4 ms a 0,6 por fotograma). El disco se mira en segundo plano y lo guarda `Seen`: cada 5 s o más
  (`Seen::rest`, según lo que tarde la PC) y solo con la ventana en uso.
- La app abre siempre en «Mover carpeta» (pedido por el usuario).
- Mover y Solo enlazar, disposición «C» (elegida por el usuario con una demo; pidió no
  salirse de ella): a la izquierda los recuadros Desde / flecha / Hacia y las tarjetas del tipo
  de enlace (`theme::choices`); a la derecha un recuadro que cambia con el momento y lleva los
  botones (`ui/guide.rs`; los momentos de Mover son `move_link::Phase`). En ventana estrecha
  ese recuadro es una franja abajo que se abre sola si hay algo que leer. Los botones están
  SIEMPRE a la vista (hay test). Solo cuenta lo que se sabe. Sin botones de disco en los recuadros: para eso están los atajos de
  «Hacia». TODAS las páginas van centradas, a lo ancho y a lo alto
  (`theme::centered` + `theme::middle`; pedido por el usuario). Lo que se desplaza en ellas,
  con `theme::page_scroll` (la barra va en el margen, sin tapar las filas; el usuario prefiere su
  grosor normal, no la delgada): si crece, crece hacia abajo y solo sube lo justo para caber.
- Con UNA carpeta la página de Mover es la de siempre; con dos o más, `MoveState.list` y `ui/folder_list.rs` (lo
  comparte «Solo enlazar»). Al pulsar una fila (entera, sin botón: pedido por el usuario; `theme::fold_row` +
  `theme::unfold`, LA MISMA que en Mis enlaces) se abre su destino, que sigue SOLO la opción lista/cuadrícula de los
  atajos (decidido).
- «Mis enlaces» en grupos (`ui/link_groups.rs`, aprobado con un boceto): SOLO los que se llaman
  exactamente igual o comparten maestra, nunca por parecido, y solo a la vista. Casillas
  (`theme::ticked_row`) únicamente en los que funcionan y tienen respaldo; un solo botón, «Liberar
  todo» o «Liberar seleccionados». Las acciones de varios van en un solo trabajo (`each`): si uno
  falla, los demás siguen. Los que ya no existen (`health::is_gone`; ante la duda, no) salen en un
  aviso y solo se quitan del registro, comprobándolo otra vez.
- Se revisa solo, un momento después de cada cambio (`keep_checked`); cambiar algo cancela lo que se
  estaba revisando. Tras un fallo NO se repite solo: se tiene que poder leer. La pregunta «¿Movemos…?»
  sale en el recuadro de la derecha, una vez para todas, no en una ventana.
- Menú y tarjeta de atajos y discos (`ui/dock.rs`, ajustes en `core/interface.rs`),
  aprobados por el usuario con ejemplos. El menú va en cualquiera de los cuatro lados
  (de fábrica arriba, para que quien venga de antes no se pierda, y la tarjeta a la derecha); de
  pie, iconos que se abren al pasar el ratón; acostado, pestañas centradas (arriba, dentro
  de la barra de la ventana). La tarjeta es aparte (decidido: NO juntarla con el menú),
  solo tan alta como su contenido (`share`), y se arrastra por el título a cualquier lado y altura.
  Cerrada y abierta mide lo mismo de alto: el atajo señalado no se mueve, y a la derecha
  las letras van a la derecha para que «Quitar» no caiga bajo el ratón. Cada zona (Desde, Hacia, Discos) tiene su desplazamiento y su alto, que se cambia
  arrastrando la línea de debajo (`taller`, `Interface::panel_zones`; doble
  clic: el de su contenido). Todo flota SOBRE la página, sin empujarla, y solo se abre una cosa a la vez
  (`Attention`). «Ver atajos y discos»: al pasar el ratón, siempre u oculto; la tecla (Ctrl + B, se
  puede cambiar) los enseña. Atajos y discos, cada uno en lista o cuadrícula (a elegir): en las
  dos se renombra, se quita, se desplaza y se cambia el alto. Cerrada, la cuadrícula apila cada
  fila de casillas en el mismo alto. Sin chinchetas
  (decidido): siempre a la vista o no, solo desde Configuración. Lo que está siempre a la
  vista se encoge si la página se queda sin sitio (`fit`).
- Ayuda (`ui/help.rs`; preguntas en `ui/help_texts.rs` y errores en `ui/help_texts/faults.rs`, con `NOT_HERE` si en ese
  sistema no pasa): cada error con Qué pasó / Tus datos / Qué hacer, y
  «¿Por qué?» (`help::why`) debajo de cada error, que se abre AHÍ, sin cambiar de página. Un test lee el
  código: un texto nuevo del motor falla hasta explicarlo o ponerlo en `NOT_ERRORS`.
- «Liberar» en «Listo» NO cambia de página (pedido por el usuario): `ManagerState::freeing`.
- «Ver detalles» se abre en el mismo recuadro (opción A de una demo): cifras, discos y pasos
  (`preflight::Step`). Nada de ventana aparte. Su cabecera se queda arriba al bajar (`theme::pinned`,
  pedido por el usuario), igual que la de los grupos de la Ayuda.
- Lo que flota (listas, ventanas de confirmar) se queda dentro de `theme::room`: nunca pegado al borde
  ni encima de la barra de la ventana.
- Sin repetir (pedido por el usuario): el espacio libre, solo en «Hacia» si es el mismo disco; el total, solo en
  «Desde»; en «Mis enlaces», un botón en la fila significa que hay algo pendiente (por eso no está «Abrir»).
  En los textos, siempre «mouse». Descartado: menú del botón derecho en las filas, avisos que se van solos,
  barras de disco que crecen y recortar rutas por el medio.
- «Copiar informe» (`core/report.rs`), dentro de «¿Por qué?»: versión, Windows, causa y códigos. NUNCA el mensaje
  tal cual: lleva rutas y nombres.
- En `FAULTS`, lo que lleva dentro el error de Windows va ANTES que la explicación de ese error (hay test).
- Pasos (`move_link::step_list`): los mismos en «Ver detalles» y mientras se mueve, con palomitas según
  `preflight::StepKind`; si falla, el que falló queda en rojo. Las palomitas salen siempre; apagar los efectos
  solo quita su movimiento. Nunca se frena el trabajo para que se vean.
- Discos (`ui/drives.rs`). Color de un
  disco: `theme::level` (70 % ámbar, 90 % rojo). Tras revisar enseñan el antes y después.
- Atajos (`ui/shortcuts.rs`): dos grupos, «Desde» y «Hacia». Se pulsan o se arrastran a
  los campos (`drop_on`) y entre grupos; el arrastre es interno, así que funciona también
  como administrador. Roaming y Local vienen de fábrica y se pueden quitar.
- Bandeja (`ui/sys/windows/tray.rs`, `App::closing`): apagada de fábrica (`close_to_tray`). Escondida queda MINIMIZADA y sin botón
  en la barra de tareas, no con `SW_HIDE` a secas: a una ventana oculta no le llega el dibujo y no se recogería lo que
  termina. Cerrar del todo desde el código, con `tray::quit`, no con `ViewportCommand::Close`.

## Aspecto

- v0.3.0 rediseño «Azul del icono»: TODO color y medida sale de `ui/theme.rs`
  (piezas `primary`, `suggested`, `quiet`, `danger`, `row`, `ui/stepper.rs` (selector con flechas y lista vertical), `card`,
  `header`, `help`, `status`, `progress`). Un solo botón `primary` por pantalla.
  Tamaño de interfaz: 50 a 200 % de 25 en 25 (100 por defecto) + ajuste fino, que se guarda como «Personalizado» (`custom_scale`). El
  100 % que se enseña es `zoom_factor` 0.9 (`theme::percent`); en disco va el real
  (menos si el monitor es pequeño: `theme::max_scale`; se suma a la
  escala de Windows, que egui ya obedece), Ctrl + / − / 0 propios (`zoom_with_keyboard` apagado), se guarda en
  `Settings.ui_scale`.
- Medidas: el usuario pidió fidelidad a los bocetos; salen de ellos (letra base 13 px -> 16 aquí): esquinas 8
  (controles) y 12 (recuadros), aire 4/8/16/24, altos 32 (filas de lista) y 40 (controles), letra 22/16/14. Sin iconos en los botones principales.
- Aire entre elementos: `theme::header` en TODAS las páginas, `theme::form` para filas
  de campos (14), `GAP` entre recuadros. «Buscar enlaces» sigue el orden de «Mover»:
  campos, recuadro de estado, botones a la derecha y filas de resultados.
- Campos de texto con `theme::field` (su borde se ve en todos los colores; hay test). Lo que se desplaza se
  desvanece en el borde si hay más (`theme::fade_edges`). Una fila que se quita se encoge, una nueva abre
- `theme::switch` en ámbar solo para lo peligroso; lo demás, turquesa.
- Todas las páginas con tope de ancho (`theme::centered`), también las listas. La ventana se puede estirar; su mínimo sigue al tamaño de la interfaz
  (`WindowBar::keep_min_size`). La letra NO crece al estirar.
- Texto que no cabe: `theme::slide` (se desliza bajo el ratón y enseña un recuadro con
  todo) y `theme::path_field`; `slide_quiet` si ya hay otro recuadro. No usar
  `Label::truncate`.
- RTSS no se engancha a la ventana gracias a `RTSSHooksCompatibility` (`main.rs`, exportada en `build.rs`): su límite de
  FPS frenaba las animaciones. Comprobado con `wglSwapBuffers` sin modificar en el proceso.
- Letra: Noto Sans (OFL, `assets/fonts`), dentro del `.exe` y al 96 % (`theme::fonts`) para medir como Segoe UI, que queda solo de
  respaldo para lo que Noto no tenga. Igual en Windows y Linux.
- Iconos: fuente Phosphor (`egui-phosphor`), escritos `\u{E…}` en los textos. No
  usar emojis: egui no los dibuja bien.

## Movimiento

- Efectos (aprobados por el usuario con demos): ocho, cada uno con encendido, intensidad y velocidad
  (`core/effects.rs`, estilos en `Preset`; de fábrica, Equilibrado). Todo lo que se mueve pasa por
  `ui/motion.rs` (`of`, `time`) o por `theme::ease`, `ease_in`, `unfold`, `appear`. Regla base: si Windows
  tiene las animaciones apagadas no se mueve NADA y lo elegido se conserva; se lee en cada fotograma.
  Límites acordados: lo pulsado cuenta al instante (solo se mueve el dibujo: `motion::bend`), solo se
  redibuja mientras algo se mueve, la luz va en recuadros grandes y no en filas, y sin rebote en errores ni
  barras de avance. Botones con `theme::button`, nunca `egui::Button` ni `ui.button`: si no, no llevan
  efectos. Recuadros con `theme::card` o `lit_frame`. Lo elegido en un grupo se marca con `motion::glide`.
  Zoom de la interfaz: el tamaño cambia de una vez y solo se anima el dibujo (`finish`), porque cada tamaño
  rehace las letras.
- Rueda del ratón (`motion::wheel`, desde `raw_input_hook`; pedido por el usuario): sustituye los saltos por
  un muelle que no se pasa, en píxeles enteros, para TODO lo que se desplaza. Obedece las líneas por giro
  de Windows; al pulsar algo se para. No mirar el disco al dibujar: en «Mis enlaces» lo guarda `Seen`.
- Una fila que se quita se encoge, una nueva abre su hueco y, con otro `epoch`, cada una va a su nuevo sitio
  (`motion::leaving`). En «Mis enlaces», otro filtro u otro orden (pedido por el usuario) cambia la lista entera como
  las secciones de Configuración (`theme::page_turn`): llega desde donde se eligió, sin que las filas viajen además.
- Movimiento que cambia de idea (aprobado por el usuario): lo que se interrumpe a medias conserva su velocidad
  y se desvía sin tirón (`motion::follow`, `glide` y `soft`, que es lo que hay detrás de `theme::ease`). Quieto,
  sale como siempre. Las barras de copia avanzan seguidas (`motion::flow`), siempre por detrás de lo copiado de
  verdad; la cifra es la real.
- Cada cosa se mueve según de dónde sale (pedido por el usuario para toda la UI): las ventanas, del botón que se
  pulsó (`motion::toward`); las páginas, del lado de su pestaña mientras la anterior se va por el otro (`motion::turn`; con las flechas de un selector, del lado de la flecha; elegida en su lista, desde arriba o abajo; según el menú vaya acostado o de
  pie); el nombre de un selector, del lado de la flecha; la franja de abajo, hacia arriba. Y se cierra por donde salió,
  con lo de dentro a la vista hasta el final (`theme::unfold`, `help::notice` para un mensaje, `theme::strip` para una franja, `motion::swap` para una cosa que se cambia por otra; nunca un `if` que lo quite de golpe). Lo nuevo, igual.
  El menú y la tarjeta, al cambiar de sitio, se mueven de verdad (`dock.rs`: `there`, `card_room`): el menú sale por su
  borde y entra por el nuevo; la tarjeta se hunde en el suyo y luego sale por el otro (no cruza: lo pidió el usuario),
  también al ocultarla; y la página se estira a la vez. Fundirlos enseñaba dos interfaces
  encimadas (al usuario no le gustó). Lo que cambia la ventana entera (colores, idioma) sí se funde con
  cómo se veía antes (`motion::finish` con `turns`; con los mismos colores, lo que no cambia no se toca, o se
  oscurecería a medias). Una página centrada que crece sube poco a poco (`theme::middle`).
  Al abrir algo, `theme::Trip` calcula al empezar
  dónde acabará la página y la lleva al mismo paso que lo abierto: si espera a que toque el borde, se queda
  quieta y arranca de golpe (en las listas con su propio desplazamiento, `keep_in_view`).
  `motion::turn` va por FUERA de `page_scroll`, o la
  barrita de desplazamiento no llega con la página.
  A la bandeja, la ventana se encoge hacia su icono y vuelve desde él: es una copia en vivo de Windows
  (`tray::fly`, miniatura de DWM) con la de verdad tapada; la ventana real no se mueve ni cambia su sitio guardado.

## Listas, ventana y trampas de egui

- Listas de los selectores (`ui/stepper.rs`): la elegida se abre SIEMPRE sobre el nombre y el orden no cambia
  nunca. Si así no cabe en `theme::room`, la lista sale en una ventanita propia que puede sobresalir de la app
  (`ui/popup.rs` y `ui/sys/windows/popup.rs`: con dueña, sin icono en la barra y sin quitar el foco; el teclado lo lleva la ventana
  principal). Si Windows no la abre, sale debajo, dentro. Nace fuera de la pantalla y se coloca ya dibujada,
  sin la animación con la que Windows abre las ventanas (salía torcida).
  Al elegir deja de estorbar en el acto (`Popup::let_go`): con el ratón moviéndose encima, Windows solo dibuja la ventanita y
  la principal no aplicaba lo elegido hasta que se paraba (medido: 660 ms; ahora, 16).
  Se expande hacia arriba y hacia abajo desde la elegida, y se recoge en ese mismo sitio, sobre el
  nombre, mientras la recién elegida se desliza hasta ahí (pedido por el usuario; antes, en la fila nueva): dentro,
  `motion::list`; en la ventanita, Windows enseña solo un trozo (`SetWindowRgn`, `Popup::unfold` y `going`). Mientras
  se recoge (`LEAVING`) no recibe el ratón ni se dibuja, por lo mismo de los turnos: volver a medir si se toca.
  Diferida y no inmediata: con `panic = "abort"`, un fallo al crear una inmediata cerraría la app.
- En una lista abierta, una letra o un número señala la siguiente opción que empieza así (`stepper::typed`).
- Barra de arriba propia (`ui/window_bar.rs`; lo que se le pide a Windows, en `ui/sys/windows/window_bar.rs`), a todo lo ancho: logo y nombre, el menú si
  va arriba, y los botones de la ventana. La ventana
  sigue siendo normal (NO usar `with_decorations(false)`); una subclase quita el hueco
  en `WM_NCCALCSIZE` y contesta `WM_NCHITTEST`, así Windows sigue moviendo, estirando,
  acomodando (`HTMAXBUTTON`) y poniendo sombra. Todo lo que se dibuje en esa franja
  arrastra la ventana, menos lo que `add` devuelve como zonas que se pulsan (`holes`). Si falla, queda la barra de Windows.
  En Linux sí va sin la del escritorio, y mover y estirar se le piden a él (`ui/sys/linux/window_bar.rs`).
- `ui/motion/`: dentro de `ctx.data_mut(|d| …)` no se puede volver a usar `ctx`: se queda bloqueado.
- egui: en ventanas modales usar `ui.set_width`, no `set_max_width` (tiembla).
- egui: `allocate_new_ui` puede mover el cursor hacia atrás; para dibujar en un hueco ya
  reservado, `theme::inside`.
- Barra de tareas (`ui/sys/windows/taskbar.rs`, ITaskbarList3) y ventana recordada
  (`Settings.window`, ignorada si ese monitor ya no está).

## Publicar

- La app es PÚBLICA: no suponer rutas ni discos del autor. Ejemplos en gris
  con `C:` / `D:` genéricos. Los «Examinar» (`create_link::pick_folder`) abren
  en: lo escrito en el campo → la última carpeta elegida EN ESTA SESIÓN (solo
  memoria, no se guarda) → lo que recuerde Windows (sin `set_directory`).
  NO usar la carpeta desde donde se lanzó la app (salía `target\debug`).
- Sin instalar nada: la librería de Visual C++ va dentro del .exe (`.cargo/config.toml`, `crt-static`). En un Windows
  limpio faltaba `VCRUNTIME140.dll` y no abría. `release.yml` no publica un .exe que la pida.
- Releases: subir SOLO el .exe que compila GitHub Actions (`release.yml`). El
  .exe compilado en local lleva rutas absolutas del PC (p. ej. `C:\Users\<usuario>\.cargo\…`).

## Descartado por el usuario

- Pestaña «Analizar» (ranking de tamaños): para eso existen WizTree/WinDirStat.
- Estadísticas y buscador en la lista.
- Arrastrar NO funciona con la app abierta como administrador (Windows bloquea
  arrastrar desde un Explorador normal). Decidido: solo avisarlo, no saltarse
  esa protección.
- Quitado con el usuario al pasar a la C: la vista «Sencilla» y la bandeja. Los ajustes guardados con eso se siguen leyendo (hay test).
- Vistos en el launcher de Suspect (GPL-3.0; se tomaron ideas, no código) y descartados por el usuario: fondo
  con resplandor. Tampoco: cristal borroso, logo en 3D ni animación al abrir.
