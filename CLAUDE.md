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
5. **Modo simulación = mismo código**: el preflight produce un `Plan`; la
   simulación lo muestra y la ejecución lo ejecuta.

## Flujo "Mover y enlazar" (máquina de estados con journal)

El estado se escribe en `%LOCALAPPDATA%\PathShift\journal.json` **antes** de
cada paso, para poder retomar o revertir si la app se cae.

| Paso | Acción | Rollback si falla aquí |
|---|---|---|
| 0 Preflight | Solo lectura: rutas válidas, origen no es enlace, destino no existe, no anidadas, espacio >= tamaño + 10 %, permisos de symlink; aviso de cerrar la app. Si algo ya bloquea, NO se recorre la carpeta | nada |
| 1 Copiar | origen -> `destino.pathshift-partial` | borrar copia parcial |
| 2 Verificar copia | nº de archivos + bytes (estricto: hash) | borrar copia |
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
- Detectar qué programa usa la carpeta: DESCARTADO (decisión del usuario). Se probó
  Restart Manager (`RmGetList`): ~20 s en una carpeta real de AppData y error con
  15 000 archivos. Queda solo el aviso «cierra la aplicación»; si algo está
  bloqueado, «apartar original» falla y el rollback deja todo como estaba.
- Hardlinks solo funcionan en el mismo volumen: no sirven para mover a otro disco.
- "Enlace" = `FileType::is_symlink()` (symlinks y junctions). Otros reparse points
  (archivos de OneDrive solo en la nube) son datos del usuario, no enlaces.
- Ojo: `Metadata::is_dir()` es `false` para symlinks/junctions de carpeta; para
  saber si un enlace es de carpeta mirar `FILE_ATTRIBUTE_DIRECTORY` (0x10).
- Los enlaces internos de una carpeta a mover se copian como enlaces, sin su contenido.
- El rollback mira el estado REAL del disco (no solo la etapa del journal), así
  sirve tanto tras un fallo como tras un apagón. Recuperación = solo revertir
  (no "retomar hacia delante").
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
7. Configuración (`core/settings.rs` -> `%LOCALAPPDATA%\PathShift\settings.json`)
   - 7a hecho y probado: «Despedir a la niñera» = modo experto. Quita SOLO las
     ventanas de confirmación (mover, liberar, deshacer, sobrantes, reparar).
     NUNCA quita: rutas prohibidas, simulación obligatoria, journal/rollback,
     Papelera en vez de borrado definitivo. Activarlo pide confirmación una vez.
   - 7b hecho y probado: opciones peligrosas (solo con modo experto, cada una con
     su advertencia; al volver la niñera se apagan): «Mover en un clic» (el motor
     repite el preflight igual), «Borrar respaldos para siempre»
     (`safe_fs::delete_owned`, mismas restricciones que la Papelera), «Carpetas de
     programas» (`preflight::Options`; nunca las raíces ni `windows_component`).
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
     «X (2)») con botón «Usar» que vuelve a simular.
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
     (piezas `primary`, `secondary`, `danger`, `tab`, `segmented`, `card`,
     `header`, `help`, `status`, `progress`). Un solo botón `primary` por pantalla.
     Tamaño de interfaz = `zoom_factor`: 80 / 90 (por defecto) / 100 % + ajuste fino
     70-160 %, Ctrl + / − / 0 propios (`zoom_with_keyboard` apagado), se guarda en
     `Settings.ui_scale`.
   - Releases: subir SOLO el .exe que compila GitHub Actions (`release.yml`). El
     .exe compilado en local lleva rutas absolutas del PC (p. ej. `C:\Users\<usuario>\.cargo\…`).
   - egui: en ventanas modales usar `ui.set_width`, no `set_max_width` (tiembla).
   - egui: la fuente no tiene «→» (sale □): en textos de UI usar «>» o «->».

Descartado por decisión del usuario: pestaña «Analizar» (ranking de tamaños);
para eso existen WizTree/WinDirStat.
