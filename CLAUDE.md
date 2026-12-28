# PathShift

App de escritorio para Windows 11 en Rust (eframe/egui 0.29) para gestionar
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
  Los tests corren en español (por defecto): no cambiar el idioma global en tests.
- GitHub Actions: `ci.yml` (clippy -D warnings + tests en windows-latest, en push
  a main y en PRs) y `release.yml` (al publicar un Release adjunta pathshift.exe).
- El código NO está formateado con rustfmt: no correr `cargo fmt` (diff enorme).

## Reglas de seguridad (invariantes, no negociables)

1. **Solo `core/safe_fs.rs` puede borrar.** `remove_dir_all`, `remove_dir` y
   `remove_file` están prohibidos en el resto del código vía `clippy.toml`
   (`disallowed-methods`). No usar `fs_extra` para borrar.
   - `remove_link(p)`: se niega si `p` no es un reparse point; borra solo el enlace.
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
| 4 Apartar original | origen -> `origen.pathshift-bak` (rename atómico) | borrar copia; original intacto |
| 5 Crear enlace | en ruta de origen -> destino | renombrar `.bak` de vuelta |
| 6 Verificar enlace | es reparse point, apunta a destino, se puede leer | `remove_link` + restaurar `.bak` |
| 7 Commit | estado = Enlazado | - |

El `.bak` **no** se borra solo: "Liberar espacio" es una acción aparte con
doble confirmación (idealmente a la Papelera).

**Deshacer**: verificar que origen es enlace al destino registrado -> copiar
destino a `origen.pathshift-restore` y verificar -> `remove_link(origen)` ->
renombrar `-restore` a origen. Los datos en destino se conservan hasta que el
usuario confirme.

## Decisiones de stack

- Sin `fs_extra`: copiador propio (control de enlaces internos, progreso, verificación).
- Detectar qué programa usa la carpeta: `core/busy.rs` (pedido por el usuario tras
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
  revierte. Antes quedaba activa la versión vieja y la nueva solo en el respaldo.
- Para buscar lo abierto, `busy::walk` (cada carpeta DESPUÉS de lo de dentro): mientras se recorre la tenemos abierta
  nosotros, y con 24 subcarpetas tapaba al programa de verdad.
- La Papelera no admite nombres acabados en punto o espacio: se dice antes de intentarlo (`safe_fs`).
- `mover::execute` repite el preflight antes de tocar nada.
- La copia no conserva ACLs (los archivos heredan permisos del destino); sí
  atributos y fecha de modificación (CopyFileEx).
- Las dependencias se añaden en el paso que las usa (cargo avisa de las no usadas).

## Orden de tareas

1. Ventana + pestaña Crear enlace (symlink sobre carpeta existente) - hecho
2. `safe_fs` + tests - hecho
3. Preflight + modo simulación - hecho (`core/preflight.rs`, `ui/move_link.rs`)
4. Mover y enlazar con journal
   - 4a motor - hecho (`core/copier.rs`, `core/journal.rs`, `core/mover.rs`; tests
     con fallo inyectado en cada paso y "apagón" + recuperación)
   - 4b UI: confirmación, barra de progreso, aviso de operaciones pendientes al abrir
     - hecho; probado de verdad C: -> otro disco con 200 MB (hash idéntico)
5. Deshacer + «Liberar espacio» + pestaña Gestionar (lista, estado del enlace) - hecho;
   probado de verdad (liberar -> Papelera, deshacer de vuelta a C: con hash idéntico)
   - Deshacer copia desde el DESTINO (datos más recientes), nunca restaura el `.bak`.
   - Todo borrado de respaldos va a la Papelera (`safe_fs::recycle_owned`, solo
     `*.pathshift-bak` / `*.pathshift-old`).
6. Vigilar y reparar enlaces (prioridad del usuario):
   - 6a hecho (`core/volume.rs`, `core/health.rs`, Gestionar + aviso al abrir);
     probado de verdad simulando el cambio de letra con `subst` (P: -> Q: sobre la
     misma carpeta): detectó y reparó.
     Una operación deshecha no reclama los respaldos de otra posterior
     (`mover::superseded`).
   - 6b hecho y probado: «Buscar enlaces» en Gestionar (`core/scan.rs`,
     `ui/find_links.rs`). Solo enlaces de carpeta; ignora los ocultos+sistema de
     Windows. Registrados = `Operation.registered`: se vigilan y reparan, nunca
     se deshacen ni liberan; «Dejar de vigilar» solo los quita del journal.
     Ojo: las letras de `subst` son por sesión; una app abierta como admin no ve
     las creadas en una shell normal (y al revés).
   - Detectar: revisar al abrir los enlaces registrados (ok / roto / disco
     desconectado) y avisar; "Buscar enlaces" en carpetas para registrar los que
     no creó PathShift.
   - Reparar: guardar el nº de serie del volumen destino al mover; si cambia la
     letra (D: -> X:), encontrar el volumen por serie y rehacer SOLO el enlace.
     Si el disco no está conectado: avisar y no tocar nada.
   - Prevenir (paso aparte, opcional): enlace a `\\?\Volume{GUID}\...` en vez de
     a la letra; probar compatibilidad con apps antes de ofrecerlo.
7. Configuración (`core/settings.rs` -> `settings.json` en la carpeta de datos)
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
   - La app es PÚBLICA: no suponer rutas ni discos del autor. Ejemplos en gris
     con `C:` / `D:` genéricos. Los «Examinar» (`create_link::pick_folder`) abren
     en: lo escrito en el campo → la última carpeta elegida EN ESTA SESIÓN (solo
     memoria, no se guarda) → lo que recuerde Windows (sin `set_directory`).
     NO usar la carpeta desde donde se lanzó la app (salía `target\debug`).
8. Mejoras tras publicar (v0.1.0 en GitHub):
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
   - Calidad de vida: soltar una carpeta en la ventana -> origen de «Mover y
     enlazar» (`app::folder_drop`); «Ver origen / destino» en Gestionar
     (`ui::show_in_explorer`); velocidad y tiempo restante en las barras de copia
     (`ui::rate_text`); espacio de ambos discos en la simulación
     (`preflight::SpaceForecast`); total sacado por disco en Gestionar.
   - Arrastrar NO funciona con la app abierta como administrador (Windows bloquea
     arrastrar desde un Explorador normal). Decidido: solo avisarlo, no saltarse
     esa protección.
   - v0.3.0 rediseño «Azul del icono»: TODO color y medida sale de `ui/theme.rs`
     (piezas `primary`, `suggested`, `quiet`, `danger`, `row`, `ui/stepper.rs` (selector con flechas y lista vertical), `card`,
     `header`, `help`, `status`, `progress`). Un solo botón `primary` por pantalla.
     Tamaño de interfaz: 50 a 200 % de 25 en 25 (100 por defecto) + ajuste fino, que se guarda como «Personalizado» (`custom_scale`). El
     100 % que se enseña es `zoom_factor` 0.9 (`theme::percent`); en disco va el real
     (menos si el monitor es pequeño: `theme::max_scale`; se suma a la
     escala de Windows, que egui ya obedece), Ctrl + / − / 0 propios (`zoom_with_keyboard` apagado), se guarda en
     `Settings.ui_scale`.
   - Sin instalar nada: la librería de Visual C++ va dentro del .exe (`.cargo/config.toml`, `crt-static`). En un Windows
     limpio faltaba `VCRUNTIME140.dll` y no abría. `release.yml` no publica un .exe que la pida.
   - Releases: subir SOLO el .exe que compila GitHub Actions (`release.yml`). El
     .exe compilado en local lleva rutas absolutas del PC (p. ej. `C:\Users\<usuario>\.cargo\…`).
   - v0.4.0 (en curso, elegido con el usuario a partir de bocetos): menú
     (`ui/dock.rs`; orden: Mover carpeta, Solo enlazar,
     Mis enlaces, Buscar enlaces, Configuración; ninguna destaca sobre otra) - hecho. «Mis enlaces» en filas (`ui/manager.rs`): lo
     que necesita atención arriba y desplegado; lo demás, una línea con «Liberar
     espacio» si toca; al pulsar la fila se abre debajo (`theme::fold_row`, una a la vez) con las
     rutas, deshacer o dejar de vigilar, dicho qué hace cada cosa (elegido por el usuario entre tres
     ejemplos, en vez del menú «···»); lo
     deshecho o revertido sin nada pendiente, en «Historial» plegado - hecho.
     Medidas: el usuario pidió fidelidad a los bocetos; salen de ellos (letra base 13 px
     -> 16 aquí) y viven en `theme.rs`: esquinas 8 (controles) y 12 (recuadros), aire
     4/8/16/24, altos 32 (filas de lista) y 40 (controles), letra 22/16/14. Letra: Segoe UI leída de Windows al
     abrir (no se distribuye). Sin iconos en los botones principales; una sola acción por fila en «Mis
     enlaces»; «Buscar enlaces» es página propia. El aviso de enlaces rotos va abajo.
   - Colores (`Settings.colors`): Según Windows (de fábrica, decidido por el usuario: claro u oscuro), Abismo,
     Profundo, Retro (los originales), Oscuro (casi negro) y Claro. El valor antiguo `PathShift` se lee como Abismo.
     Son paletas en `theme.rs`: pedir siempre `theme::colors().x` al dibujar, nunca
     guardar un color fijo; un test exige contraste >= 4.5 en todas.
   - Reparar un enlace pisado (`health::relink_replaced`): renombra la carpeta nueva a
     `*.pathshift-new` (`-2`, `-3`…) y rehace el enlace; si falla, la devuelve. Ese
     sufijo NO es borrable por `safe_fs`: son datos del usuario.
   - Una sola ventana (`core/instance.rs`): `pathshift.lock` abierto sin compartir; la
     segunda deja su carpeta en `open-request.json` y se cierra. Dos a la vez pisarían
     el journal.
   - Clic derecho (`core/shell_menu.rs`): `HKCU\Software\Classes\Directory\shell\PathShift`,
     apagado de fábrica; al abrir se pone al día la ruta del .exe. Solo rellena el origen.
   - Actualizaciones (`core/update.rs`): única conexión a internet, SOLO al pulsar el
     botón, con el `curl.exe` de Windows. Nunca descargar ni instalar solo.
   - Barra de tareas (`ui/taskbar.rs`, ITaskbarList3) y ventana recordada
     (`Settings.window`, ignorada si ese monitor ya no está).
   - Decidido NO añadir: estadísticas, buscador en la lista, quedarse
     en segundo plano.
   - Aire entre elementos: `theme::header` en TODAS las páginas, `theme::form` para filas
     de campos (14), `GAP` entre recuadros. «Buscar enlaces» sigue el orden de «Mover»:
     campos, recuadro de estado, botones a la derecha y filas de resultados.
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
   - Varias carpetas (pedido por el usuario para la 0.4.0; cambió su «no» a la cola de carpetas).
     `core/batch.rs`: nombres (`targets`: las que se llaman igual llevan detrás de dónde vienen, «Google PF»,
     «Google x86»), choques entre ellas y espacio sumado por disco (`check`), moverlas una por una (`run`)
     y lo pendiente en `pending.json`. Cada una es su propia operación del journal. Con UNA carpeta la
     página es la de siempre; con dos o más, `MoveState.list` y `ui/folder_list.rs` (lo comparte «Solo
     enlazar»). Al pulsar una fila (entera, sin botón: pedido por el
     usuario; `theme::fold_row` + `theme::unfold`, LA MISMA que en Mis enlaces) se abre su destino, que sigue SOLO la opción lista/cuadrícula de los atajos (decidido).
     Lo animado pasa por `theme::ease`, que respecta si Windows tiene quitadas las animaciones.
   - Carpeta maestra (idea del usuario): `batch::Master` en cada `Item`; ofrece juntar SOLO las que se
     llaman igual, o meterlas en una maestra que ya exista, y nunca lo hace sola. Lo que ya hay en
     disco puede ser de otro programa: la maestra busca un nombre libre («Carpetas de X») salvo que se
     escriba ese (`fixed`), y nada se guarda dentro de los datos de otro enlace (`Known.data`). En el
     journal, `Operation.in_master`: su maestra es la carpeta que contiene a `dest`. Renombrarla
     (`health::rename_master`, desde «Mis enlaces») rehace los enlaces o deja todo como estaba; si se
     renombró a mano, `renamed_master` la encuentra para «Reparar». Soltar encima de una maestra: la
     posición se pide a Windows (`app::mouse_in`), porque al arrastrar no llegan sucesos del ratón.
   - Lo que estorba (`core/program.rs`, `ui/unblock.rs`): se pide cerrar con WM_CLOSE solo a los procesos
     que tienen algo abierto y a su «padre» del mismo .exe, no a todo lo que se llame igual (python,
     java…). Cada proceso se reconoce por número Y hora de arranque, y se comprueba justo antes. Forzar:
     siempre preguntando, y solo sin niñera o si el programa no tiene ninguna ventana (`may_force`). Nunca Windows, otra sesión, procesos vitales ni PathShift.
     Al cerrarse algo se revisa solo (`busy::Watcher`). No se cambian permisos ni dueños, ni se saltan
     archivos ilegibles.
   - «Mis enlaces» en grupos (`ui/link_groups.rs`, aprobado con un boceto): SOLO los que se llaman
     exactamente igual o comparten maestra, nunca por parecido, y solo a la vista. Casillas
     (`theme::ticked_row`) únicamente en los que funcionan y tienen respaldo; un solo botón, «Liberar
     todo» o «Liberar seleccionados». Las acciones de varios van en un solo trabajo (`each`): si uno
     falla, los demás siguen. Los que ya no existen (`health::is_gone`; ante la duda, no) salen en un
     aviso y solo se quitan del registro, comprobándolo otra vez.
   - Comodidad: `core/awake.rs` (la PC no se suspende sola; se pide y se suelta en el MISMO hilo que
     copia). Ctrl + V (`App::paste`): si lo copiado son archivos, egui no avisa, así que la tecla se ve
     en `window_bar`; escribiendo en un campo, un texto se pega ahí. Clic derecho con varias: Windows
     abre un PathShift por carpeta; cada uno deja su línea en `open-request.json` (`core/instance.rs`,
     con el archivo bloqueado) y las de más de 30 s no valen. Atajos temporales (`Lists.temp`, los
     guarda `MoveState` y nunca van a los ajustes): sitios elegidos o usados, 4 como mucho.
   - Administrador (`core/elevate.rs`): solo si es la misma cuenta (si no, serían otros datos). La lista
     pasa por `pending.json` (`batch::hand_over`) y la ventana nueva espera al candado (`--take-over`).
   - Se revisa solo, un momento después de cada cambio (`keep_checked`); cambiar algo cancela lo que se
     estaba revisando. Tras un fallo NO se repite solo: se tiene que poder leer. La pregunta «¿Movemos…?»
     sale en el recuadro de la derecha, una vez para todas, no en una ventana.
   - Quitado con el usuario al pasar a la C: la vista «Sencilla» y la bandeja. Los ajustes guardados con eso se siguen leyendo (hay test).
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
   - Teclado (`core/keys.rs`): todas las teclas se cambian en Configuración, Teclado, menos Ctrl + V y Esc;
     dos cosas nunca comparten tecla (`Keys::set` dice de quién es). Se leen en `SettingsState::key_pressed`,
     antes que cualquier campo. `Interface::combo` solo existe para leer ajustes de la beta.
   - Ayuda (`ui/help.rs`, textos en `ui/help_texts.rs`): cada error con Qué pasó / Tus datos / Qué hacer, y
     «¿Por qué?» (`help::why`) debajo de cada error, que se abre AHÍ, sin cambiar de página. Un test lee el
     código: un texto nuevo del motor falla hasta explicarlo o ponerlo en `NOT_ERRORS`.
   - «Liberar» en «Listo» NO cambia de página (pedido por el usuario): `ManagerState::freeing`.
   - «Ver detalles» se abre en el mismo recuadro (opción A de una demo): cifras, discos y pasos
     (`preflight::Step`). Nada de ventana aparte. Su cabecera se queda arriba al bajar (`theme::pinned`,
     pedido por el usuario), igual que la de los grupos de la Ayuda.
   - Lo que flota (listas, ventanas de confirmar) se queda dentro de `theme::room`: nunca pegado al borde
     ni encima de la barra de la ventana.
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
   - «Cancelar» una copia (`copier::Cancel`, aprobado por el usuario): solo mientras se copia o se comprueba la
     copia, cuando el original no se ha tocado. `run_steps` lo cierra (`close`) antes de renombrar la copia: desde
     ahí se termina o se deshace solo. Cancelar = el rollback de siempre, y no cuenta como fallo
     (`MoveError::Cancelled`); con varias, las que faltan se quedan en su sitio. Se pregunta en el recuadro de la
     derecha y la copia sigue mientras tanto. Los archivos se copian con `CopyFileExW` para poder cortar uno grande.
   - Rueda del ratón (`motion::wheel`, desde `raw_input_hook`; pedido por el usuario): sustituye los saltos por
     un muelle que no se pasa, en píxeles enteros, para TODO lo que se desplaza. Obedece las líneas por giro
     de Windows; al pulsar algo se para. No mirar el disco al dibujar: en «Mis enlaces» lo guarda `Seen`.
   - Listas de los selectores (`ui/stepper.rs`): la elegida se abre SIEMPRE sobre el nombre y el orden no cambia
     nunca. Si así no cabe en `theme::room`, la lista sale en una ventanita propia que puede sobresalir de la app
     (`ui/popup.rs`: con dueña, sin icono en la barra y sin quitar el foco; el teclado lo lleva la ventana
     principal). Si Windows no la abre, sale debajo, dentro. Nace fuera de la pantalla y se coloca ya dibujada,
     sin la animación con la que Windows abre las ventanas (salía torcida).
     Al elegir deja de estorbar en el acto (`Popup::let_go`): con el ratón moviéndose encima, Windows solo dibuja la ventanita y
     la principal no aplicaba lo elegido hasta que se paraba (medido: 660 ms; ahora, 16).
     Se expande hacia arriba y hacia abajo desde la elegida, y se recoge en ese mismo sitio, sobre el
     nombre, mientras la recién elegida se desliza hasta ahí (pedido por el usuario; antes, en la fila nueva): dentro,
     `motion::list`; en la ventanita, Windows enseña solo un trozo (`SetWindowRgn`, `Popup::unfold` y `going`). Mientras
     se recoge (`LEAVING`) no recibe el ratón ni se dibuja, por lo mismo de los turnos: volver a medir si se toca.
     Diferida y no inmediata: con `panic = "abort"`, un fallo al crear una inmediata cerraría la app.
   - Campos de texto con `theme::field` (su borde se ve en todos los colores; hay test). Lo que se desplaza se
     desvanece en el borde si hay más (`theme::fade_edges`). Una fila que se quita se encoge, una nueva abre
     su hueco y, con otro `epoch`, cada una va a su nuevo sitio (`motion::leaving`). En «Mis enlaces»,
     otro filtro u otro orden (pedido por el usuario) cambia la lista entera como las secciones de Configuración
     (`theme::page_turn`): llega desde donde se eligió, sin que las filas viajen además.
   - Sin repetir (pedido por el usuario): el espacio libre, solo en «Hacia» si es el mismo disco; el total, solo en
     «Desde»; en «Mis enlaces», un botón en la fila significa que hay algo pendiente (por eso no está «Abrir»).
     En los textos, siempre «mouse». Descartado: menú del botón derecho en las filas, avisos que se van solos,
     barras de disco que crecen y recortar rutas por el medio.
   - Movimiento que cambia de idea (aprobado por el usuario): lo que se interrumpe a medias conserva su velocidad
     y se desvía sin tirón (`motion::follow`, `glide` y `soft`, que es lo que hay detrás de `theme::ease`). Quieto,
     sale como siempre. Las barras de copia avanzan seguidas (`motion::flow`), siempre por detrás de lo copiado de
     verdad; la cifra es la real.
   - Cada cosa se mueve según de dónde sale (pedido por el usuario para toda la UI): las ventanas, del botón que se
     pulsó (`motion::toward`); las páginas, del lado de su pestaña mientras la anterior se va por el otro (`motion::turn`; con las flechas de un selector, del lado de la flecha; elegida en su lista, desde arriba o abajo; según el menú vaya acostado o de
     pie); el nombre de un selector, del lado de la flecha; la franja de abajo, hacia arriba. Y se cierra por donde salió,
     con lo de dentro a la vista hasta el final (`theme::unfold`, `help::notice` para un mensaje, `theme::strip` para una franja, `motion::swap` para una cosa que se cambia por otra; nunca un `if` que lo quite de golpe). Lo nuevo, igual.
     Lo que cambia la ventana entera (colores, idioma, sitio del menú o de la tarjeta: `App::places`) se funde con
     cómo se veía antes (`motion::finish` con `turns`; con los mismos colores, lo que no cambia no se toca, o se
     oscurecería a medias). Una página centrada que crece sube poco a poco (`theme::middle`).
     Al abrir algo, `theme::Trip` calcula al empezar
     dónde acabará la página y la lleva al mismo paso que lo abierto: si espera a que toque el borde, se queda
     quieta y arranca de golpe (en las listas con su propio desplazamiento, `keep_in_view`).
     `motion::turn` va por FUERA de `page_scroll`, o la
     barrita de desplazamiento no llega con la página.
     A la bandeja, la ventana se encoge hacia su icono y vuelve desde él: es una copia en vivo de Windows
     (`tray::fly`, miniatura de DWM) con la de verdad tapada; la ventana real no se mueve ni cambia su sitio guardado.
   - En una lista abierta, una letra o un número señala la siguiente opción que empieza así (`stepper::typed`).
   - Vistos en el launcher de Suspect (GPL-3.0; se tomaron ideas, no código) y descartados por el usuario: fondo
     con resplandor. Tampoco: cristal borroso, logo en 3D ni animación al abrir.
   - Motor, de la misma revisión (aprobado por el usuario). `core/durable.rs`: el registro, los ajustes y lo pendiente
     se guardan con `durable::save` (en el disco antes de seguir), nunca con `fs::write` suelto; antes de quitar un
     respaldo o un sobrante, `flush_tree` lleva la otra copia al disco, y si el disco falla no se quita nada. Las
     carpetas se renombran con `durable::rename`, que insiste si algo las tiene un instante: `FRESH` (8 s) lo recién
     copiado, `SHORT` (2 s) lo del usuario, para decir pronto qué programa estorba.
   - Tiempo restante (`ui/rate.rs`): según los últimos 20 s, no la media desde el principio.
   - «Copiar informe» (`core/report.rs`), dentro de «¿Por qué?»: versión, Windows, causa y códigos. NUNCA el mensaje
     tal cual: lleva rutas y nombres.
   - «Apagar la PC al terminar» (`core/power.rs`, `App::power_off`): solo a otro disco, vale para esa copia y no se
     guarda. Solo si TODO acabó bien; avisa 60 s en cualquier página y se para con «No apagar», Esc o empezando otra
     cosa. Sin forzar (`/t 0`: con espera, Windows cerraría todo a la fuerza). No probarlo de verdad en tests ni capturas.
   - En `FAULTS`, lo que lleva dentro el error de Windows va ANTES que la explicación de ese error (hay test).
   - `motion.rs`: dentro de `ctx.data_mut(|d| …)` no se puede volver a usar `ctx`: se queda bloqueado.
   - Pasos (`move_link::step_list`): los mismos en «Ver detalles» y mientras se mueve, con palomitas según
     `preflight::StepKind`; si falla, el que falló queda en rojo. Las palomitas salen siempre; apagar los efectos
     solo quita su movimiento. Nunca se frena el trabajo para que se vean.
   - `theme::switch` en ámbar solo para lo peligroso; lo demás, turquesa.
   - Configuración en seis grupos: Interfaz, Efectos, General, Teclado, Avanzado y Ayuda, elegidos con el selector
     de flechas en el encabezado (pedido por el usuario). «Restaurar interfaz» solo
     toca `Settings.interface`.
   - Discos (`ui/drives.rs`). Color de un
     disco: `theme::level` (70 % ámbar, 90 % rojo). Tras revisar enseñan el antes y después.
   - Atajos (`ui/shortcuts.rs`): dos grupos, «Desde» y «Hacia». Se pulsan o se arrastran a
     los campos (`drop_on`) y entre grupos; el arrastre es interno, así que funciona también
     como administrador. Roaming y Local vienen de fábrica y se pueden quitar.
   - Todas las páginas con tope de ancho (`theme::centered`), también las listas. La ventana se puede estirar; su mínimo sigue al tamaño de la interfaz
     (`WindowBar::keep_min_size`). La letra NO crece al estirar.
   - Texto que no cabe: `theme::slide` (se desliza bajo el ratón y enseña un recuadro con
     todo) y `theme::path_field`; `slide_quiet` si ya hay otro recuadro. No usar
     `Label::truncate`.
   - Bandeja (`ui/tray.rs`, `App::closing`): apagada de fábrica (`close_to_tray`). Escondida queda MINIMIZADA y sin botón
     en la barra de tareas, no con `SW_HIDE` a secas: a una ventana oculta no le llega el dibujo y no se recogería lo que
     termina. Cerrar del todo desde el código, con `tray::quit`, no con `ViewportCommand::Close`.
   - Barra de arriba propia (`ui/window_bar.rs`), a todo lo ancho: logo y nombre, el menú si
     va arriba, y los botones de la ventana. La ventana
     sigue siendo normal (NO usar `with_decorations(false)`); una subclase quita el hueco
     en `WM_NCCALCSIZE` y contesta `WM_NCHITTEST`, así Windows sigue moviendo, estirando,
     acomodando (`HTMAXBUTTON`) y poniendo sombra. Todo lo que se dibuje en esa franja
     arrastra la ventana, menos lo que `add` devuelve como zonas que se pulsan (`holes`). Si falla, queda la barra de Windows.
   - Iconos: fuente Phosphor (`egui-phosphor`), escritos `\u{E…}` en los textos. No
     usar emojis: egui no los dibuja bien.
   - egui: en ventanas modales usar `ui.set_width`, no `set_max_width` (tiembla).
   - egui: `allocate_new_ui` puede mover el cursor hacia atrás; para dibujar en un hueco ya
     reservado, `theme::inside`.

Descartado por decisión del usuario: pestaña «Analizar» (ranking de tamaños);
para eso existen WizTree/WinDirStat.
