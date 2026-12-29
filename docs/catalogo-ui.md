# Catálogo de UI

Dónde mirar antes de crear, limpiar o cambiar algo de la interfaz de PathShift, y qué
queda por mejorar. Revisado el 2026-12-28: licencias y actividad cambian, hay que volver
a mirarlas antes de copiar nada.

Contenido:
[1. Qué se puede copiar](#1-qué-se-puede-copiar) ·
[2. Buscar por necesidad](#2-buscar-por-necesidad) ·
[3. Proyectos](#3-proyectos) ·
[4. Material libre](#4-material-libre) ·
[5. Guías](#5-guías) ·
[6. Qué mejorar en PathShift](#6-qué-mejorar-en-pathshift) ·
[7. Antes de añadir algo](#7-antes-de-añadir-algo)

## 1. Qué se puede copiar

PathShift es GPL-3.0-or-later. Mirar una idea y programarla por nuestra cuenta se puede
siempre. Copiar o adaptar código depende de su licencia:

| Licencia | ¿Copiar código? | Qué hay que hacer |
|---|---|---|
| MIT, ISC, BSD, Apache-2.0 | Sí | Conservar su aviso de copyright y licencia |
| GPL-3.0-or-later | Sí | Conservar avisos y decir qué se cambió |
| GPL-3.0-only | Con cuidado | El programa dejaría de poder ofrecerse como «o posterior» |
| MPL-2.0, LGPL | Sí | Mirar las condiciones de cada archivo |
| OFL-1.1 (letras) | Sí, la letra | Incluir su licencia |
| CC0 | Sí | Nada obligatorio |
| Sin licencia, o con límites de uso | **No** | Solo mirar la idea |

GitHub solo dice «GPL-3.0», sin aclarar si es «only» o «or later»: mirarlo en los archivos.

Compatibilidades: [lista de la FSF](https://www.gnu.org/licenses/license-list.en.html).

## 2. Buscar por necesidad

| Quiero… | Mirar primero |
|---|---|
| Una lista que sobresalga de la ventana | Dear ImGui, Avalonia (`PopupImpl.cs`) |
| Menús, globos y ventanitas | `popup.rs` del egui nuevo, WinUI Gallery |
| Animar algo en egui | `src/ui/motion.rs` nuestro, luego `egui_animation` |
| Elegir curva o duración | easings.net, tiempos de Windows (sección 5) |
| Listas muy largas sin tirones | `egui_virtual_list` |
| Reordenar arrastrando | `egui_dnd` |
| Repartir botones en varias líneas | `egui_flex` |
| Avisos que aparecen y se van | `egui-notify` |
| Enseñar en qué se va el espacio | WinDirStat, Filelight |
| Una pantalla de ajustes clara | PowerToys, Files |
| Elegir colores que se lean bien | Radix Colors, Primer Primitives |
| Iconos | Phosphor (el que ya usamos) |
| Probar la UI con capturas automáticas | `egui_kittest` |

## 3. Proyectos

### 3.1 Para egui (código que encaja directamente)

| Proyecto | Licencia | Para qué nos sirve |
|---|---|---|
| [egui](https://github.com/emilk/egui) | MIT o Apache-2.0 | Lo que ya usamos. Usamos la 0.29; va por la 0.38 |
| [hello_egui](https://github.com/lucasmerlin/hello_egui) | MIT | [Animación](https://github.com/lucasmerlin/hello_egui/tree/main/crates/egui_animation), [arrastrar](https://github.com/lucasmerlin/hello_egui/tree/main/crates/egui_dnd), [reparto](https://github.com/lucasmerlin/hello_egui/tree/main/crates/egui_flex), [listas largas](https://github.com/lucasmerlin/hello_egui/tree/main/crates/egui_virtual_list) |
| [egui-notify](https://github.com/ItsEthra/egui-notify) | MIT | Avisos temporales |
| [egui_crates](https://github.com/rerun-io/egui_crates) | Apache-2.0 | Paneles que se reparten (`egui_tiles`) |
| [egui_dock](https://github.com/anhosh/egui_dock) | MIT | Pestañas y paneles acoplables |
| [egui_kittest](https://github.com/emilk/egui/tree/main/crates/egui_kittest) | MIT o Apache-2.0 | Probar la UI comparando capturas |
| [egui-phosphor](https://github.com/amPerl/egui-phosphor) | Apache-2.0 | Nuestros iconos |
| [catppuccin/egui](https://github.com/catppuccin/egui) | MIT | Ejemplo de juegos de colores |
| [Rerun](https://github.com/rerun-io/rerun) | MIT o Apache-2.0 | La mejor muestra de un egui grande y cuidado |

Descartado: `egui-modal` (sin cambios desde 2024).

### 3.2 Otras interfaces en Rust (ideas y algo de lógica)

| Proyecto | Licencia | Para qué |
|---|---|---|
| [gpui-kit](https://github.com/longbridge/gpui-kit) | Apache-2.0 | Muchas piezas modernas: selectores, tablas, avisos |
| [Zed](https://github.com/zed-industries/zed) | GPL-3.0-or-later, partes Apache-2.0 | Fluidez, paleta de órdenes, teclado |
| [COSMIC Files](https://github.com/pop-os/cosmic-files) | GPL-3.0 | Gestor de archivos: listas, menús, operaciones en curso |
| [libcosmic](https://github.com/pop-os/libcosmic) | MPL-2.0 | Sus piezas y su tema |
| [iced](https://github.com/iced-rs/iced) | MIT | Otra forma de hacer interfaces |
| [Slint](https://github.com/slint-ui/slint) | GPL-3.0-only (o la suya) | Ejemplos, que son MIT |
| [Czkawka / Krokiet](https://github.com/qarmin/czkawka) | MIT | Listas largas de archivos y borrado seguro |
| [Spacedrive](https://github.com/spacedriveapp/spacedrive) | Apache-2.0 | Explorador vistoso: cuadrícula, etiquetas |

### 3.3 Programas de Windows con buena UI (otro lenguaje: solo ideas)

| Proyecto | Licencia | Qué mirar |
|---|---|---|
| [Files](https://github.com/files-community/Files) | MIT | Explorador, clic derecho, barra de estado |
| [PowerToys](https://github.com/microsoft/PowerToys) | MIT | Ajustes agrupados, atajos de teclado |
| [WinUI Gallery](https://github.com/microsoft/WinUI-Gallery) | MIT | Cada control de Windows 11, para comparar |
| [WPF UI](https://github.com/lepoco/wpfui) | MIT | Aspecto de Windows 11 hecho a mano |
| [FluentAvalonia](https://github.com/amwx/FluentAvalonia) | MIT | Lo mismo, en Avalonia |
| [SukiUI](https://github.com/kikipoulet/SukiUI) | MIT | Tarjetas, avisos y transiciones vistosas |
| [Semi.Avalonia](https://github.com/irihitech/Semi.Avalonia) | MIT | Estilo limpio y compacto |
| [FluentFlyout](https://github.com/unchihugo/FluentFlyout) | GPL-3.0 | Ventanitas flotantes animadas |
| [Lively](https://github.com/lively-community/lively) | GPL-3.0 | Cuadrícula con vistas previas |
| [UniGetUI](https://github.com/Devolutions/UniGetUI) | MIT | Selección múltiple y cola de operaciones |
| [LocalSend](https://github.com/localsend/localsend) | Apache-2.0 | Sencillez, avance de envíos |
| [Flow Launcher](https://github.com/Flow-Launcher/Flow.Launcher) | MIT | Buscar con el teclado |
| [ShareX](https://github.com/ShareX/ShareX) | GPL-3.0 | Cómo se ve una app con demasiadas opciones a la vista |

### 3.4 Discos y enlaces (los más parecidos a PathShift)

| Proyecto | Licencia | Qué mirar |
|---|---|---|
| [NeatShift](https://github.com/BytexGrid/NeatShift) | GPL-3.0 | Hace casi lo mismo. Vista guiada y vista experta |
| [FreeMove](https://github.com/imDema/FreeMove) | GPL-3.0 | El clásico, muy simple. Sin cambios desde 2024 |
| [Symlinker](https://github.com/amd989/Symlinker) | MIT | Crear enlaces en una pantalla |
| [SymlinkCreator](https://github.com/arnobpl/SymlinkCreator) | MIT | Varios enlaces arrastrando |
| [WinDirStat](https://github.com/windirstat/windirstat) | GPL-3.0 | Mapa de bloques del espacio |
| [Filelight](https://github.com/KDE/filelight) | GPL-2.0-only o GPL-3.0-only | Espacio en anillos |
| [Bulk Crap Uninstaller](https://github.com/BCUninstaller/Bulk-Crap-Uninstaller) | Apache-2.0 | Listas densas con mucha información |
| [BleachBit](https://github.com/bleachbit/bleachbit) | GPL-3.0 | Enseñar qué se borrará antes de hacerlo |
| [dupeGuru](https://github.com/arsenetar/dupeguru) | GPL-3.0 | Grupos de elementos con uno principal |

### 3.5 Bases técnicas

| Proyecto | Licencia | Para qué |
|---|---|---|
| [Dear ImGui, parte de Windows](https://github.com/ocornut/imgui/blob/docking/backends/imgui_impl_win32.cpp) | MIT | Ventanita sin icono en la barra, con dueña y sin robar el foco |
| [Avalonia, `PopupImpl.cs`](https://github.com/AvaloniaUI/Avalonia/blob/master/src/Windows/Avalonia.Win32/PopupImpl.cs) | MIT | Lo mismo, más corto de leer |
| [AccessKit](https://github.com/AccessKit/accesskit) | MIT, Apache-2.0 y BSD | Lectores de pantalla |

## 4. Material libre

### Iconos

| Material | Licencia | Nota |
|---|---|---|
| [Phosphor](https://phosphoricons.com) | MIT | El nuestro. No mezclar con otra familia |
| [Fluent System Icons](https://github.com/microsoft/fluentui-system-icons) | MIT | El estilo de Windows 11 |
| [Lucide](https://github.com/lucide-icons/lucide) | ISC | Línea fina |
| [Tabler](https://github.com/tabler/tabler-icons) | MIT | Miles de iconos |
| [Heroicons](https://github.com/tailwindlabs/heroicons) | MIT | Pocos y muy claros |

### Letras

| Material | Licencia | Nota |
|---|---|---|
| [Inter](https://github.com/rsms/inter) | OFL-1.1 | Se comparó; se eligió Noto Sans (OFL-1.1), que ya va en `assets/fonts` |
| [IBM Plex](https://github.com/IBM/plex) | OFL-1.1 | Tiene versión para rutas y código |

### Colores

| Material | Licencia | Nota |
|---|---|---|
| [Radix Colors](https://www.radix-ui.com/colors) | MIT | 12 pasos por color, cada uno con su uso |
| [Primer Primitives](https://github.com/primer/primitives) | MIT | Colores y espacios de GitHub, en JSON |
| [Catppuccin](https://github.com/catppuccin/catppuccin) | MIT | Paletas suaves |
| [Material Color Utilities](https://github.com/material-foundation/material-color-utilities) | Apache-2.0 | Sacar una paleta entera de un solo color |

### Animación

| Material | Licencia | Nota |
|---|---|---|
| [easings.net](https://easings.net) | GPL-3.0 | Ver cada curva y su fórmula |
| [Open Props](https://github.com/argyleink/open-props) | MIT | Curvas y muelles ya afinados |
| [Motion](https://github.com/motiondivision/motion) | MIT | Cómo se calcula un buen muelle |
| [Anime.js](https://github.com/juliangarnier/anime) | MIT | Cascadas y secuencias |
| [Magic UI](https://github.com/magicuidesign/magicui) | MIT | Efectos vistosos, para ideas |
| [dotlottie-rs](https://github.com/LottieFiles/dotlottie-rs), [rive-rs](https://github.com/rive-app/rive-rs) | MIT | Dibujos animados en Rust. Pesan mucho para lo que necesitamos |

Lo de la web no se copia tal cual a Rust: se toma la fórmula o la idea.

### Dibujos

| Material | Licencia | Nota |
|---|---|---|
| [Open Doodles](https://www.opendoodles.com/about) | CC0 los clásicos | Hay paquetes nuevos con otras condiciones: comprobar |

### No usar en PathShift

| Material | Por qué |
|---|---|
| [unDraw](https://undraw.co/license) | Gratis, pero con límites: no es licencia libre |
| [Animate.css](https://github.com/animate-css/animate.css) | Licencia Hippocratic, con límites de uso |
| [APCA](https://github.com/Myndex/SAPC-APCA) | Uso restringido y patente en trámite |
| [Harmonizer](https://github.com/evilmartians/harmonizer) | No encontré licencia |
| [Polaris](https://github.com/Shopify/polaris-react-archive) | Archivado |

## 5. Guías

| Guía | Para qué |
|---|---|
| [Tiempos de Windows](https://learn.microsoft.com/en-us/windows/apps/design/motion/timing-and-easing) | 250 ms normal, 167 rápida, 83 muy rápida. Entrar: frenando. Salir: acelerando |
| [Fluent 2, movimiento](https://fluent2.microsoft.design/motion) | Cuándo animar y cuándo no |
| [Carbon, movimiento](https://carbondesignsystem.com/elements/motion/overview/) | Movimiento útil y movimiento expresivo |
| [GNOME HIG](https://developer.gnome.org/hig/) | Textos, pantallas vacías, avisos y diálogos |
| [Patrones del W3C](https://www.w3.org/WAI/ARIA/apg/patterns/) | Qué tecla hace qué en listas, menús y pestañas |
| [Contraste del texto](https://www.w3.org/WAI/WCAG22/Understanding/contrast-minimum) | Mínimo 4.5 a 1 |
| [Contraste de controles](https://www.w3.org/WAI/WCAG22/Understanding/non-text-contrast) | Mínimo 3 a 1 en lo necesario para reconocerlos |
| [Tamaño mínimo](https://www.w3.org/WAI/WCAG22/Understanding/target-size-minimum) | 24 × 24 píxeles para pulsar |

## 6. Qué mejorar en PathShift

✓ = hecho (versión 0.4.0, sin publicar). Lo demás son propuestas, nada decidido. Esfuerzo: S (poco), M (medio), L (mucho).

### 6.1 Corregir

| # | Qué pasa | Arreglo | Esf. |
|---|---|---|---|
| C1 ✓ | La lista de opciones no se abre sobre la elegida si no cabe | Ventanita propia que sobresalga | M |
| C2 ✓ | Solo en Retro: el texto gris de la fila bajo el ratón o abierta queda en 4.18 (mínimo 4.5). Sobre una opción elegida ya se usa el color de texto normal, en todos los colores | Aclarar un poco el gris de Retro (148, 159, 175 da 4.63) | S |
| C3 ✓ | El botón principal con el ratón encima baja a 4.18 en Retro, Oscuro y Claro, porque se aclara | Aclararlo menos, u oscurecerlo | S |
| C4 ✓ | Los bordes de los campos de texto casi no se ven: de 1.42 a 1.53 (se recomienda 3) | Borde algo más claro solo en los campos | S |
| C5 | No se mira el [contraste alto de Windows](https://learn.microsoft.com/en-us/windows/win32/api/winuser/ns-winuser-highcontrastw) | Detectarlo y usar una paleta para ese caso | M |
| C6 ✓ | Textos: se mezclan «mouse» y «ratón», y con varias carpetas un aviso sigue diciendo «esta carpeta» | Una sola palabra, y el aviso en plural | S |

### 6.2 Limpiar (no se nota al usarla)

| # | Qué pasa | Arreglo | Esf. |
|---|---|---|---|
| L1 | Hay 43 espacios de 4 y 8 escritos a mano, y algunos sueltos de 9, 10, 12 y 14 | Darles nombre en `theme.rs` y quitar los raros | S |
| L2 | Tres valores fuera del tema: rojo de cerrar, azul de la luz y la letra de «Suelta aquí» | Pasarlos a `theme.rs` | S |
| L3 | «Trabajando…» se dibuja por separado en 10 sitios | Una sola pieza en `theme.rs` | S |
| L4 ✓ | `manager.rs` y `move_link.rs` son muy largos, y `confirm_window` ronda las 200 líneas | Partirlos por pantalla | M |
| L5 | Las capturas de comprobación se hacen a mano | `egui_kittest`, después de A5 | M |

### 6.3 Agregar

| # | Idea | Referencia | Esf. |
|---|---|---|---|
| A2 ✓ | Pantallas vacías con icono, una frase y un botón | GNOME HIG | S |
| A4 ✓ | Cancelar una copia en marcha. Toca el motor, no solo la UI | COSMIC Files, UniGetUI | L |
| A5 | Pasar de egui 0.29 a la versión actual: mejores menús y lectores de pantalla. Obliga a revisar toda la UI | Historial de egui | L |

### 6.4 Animaciones

Todas dentro de «Efectos», para que obedezcan a Windows y a sus ajustes.

| # | Idea | Referencia | Esf. |
|---|---|---|---|
| N1 ✓ | Bordes que se desvanecen al desplazarse, para ver que hay más | egui 0.34 | S |
| N3 ✓ | Una fila que se quita se encoge y las demás suben | Motion | M |

No conviene: fondos animados, partículas ni desenfoques. Gastan batería y distraen en un
programa que mueve archivos importantes.

### 6.5 Ya decidido que no

- Buscador en «Mis enlaces», estadísticas y ranking de tamaños.
- Rebote al final de la página: la rueda usa un muelle que no se pasa.
- Rebote en errores y en barras de avance.
- Cortar las rutas por el medio: al dejar el ratón encima ya se deslizan y se ven enteras.
- Menú con clic derecho en un enlace: repite los botones de la fila y de su detalle; solo añadía «Copiar ruta».
- Avisos que se van solos: el de liberar pide vaciar la Papelera, y tiene que poder leerse con calma.
- Barras de disco que crecen al abrir la tarjeta: solo adorno.

### 6.6 Quitar lo repetido (propuesto, sin programar)

| # | Qué se repite | Arreglo | Esf. |
|---|---|---|---|
| R1 ✓ | «Abrir», en la fila de un enlace, hace lo mismo que «Ver» de «Archivos» en su detalle | Quitar «Abrir»: un botón en la fila significa que hay algo pendiente | S |
| R2 ✓ | Al mover varias carpetas, el total sale en «Desde» y otra vez en el recuadro de la derecha | Dejarlo solo en «Desde» | S |
| R3 ✓ | Si origen y destino están en el mismo disco, su espacio libre sale dos veces | Dejarlo solo en «Hacia» | S |
| R4 ✓ | El tamaño de un enlace con respaldo sale tres veces: en la fila, en «Regresa 1.2 GB…» y en «Junction · 1.2 GB» | Quitarlo de la última línea y dejar solo el tipo | S |

### 6.7 Orden propuesto

1. C1, ya elegida como idea.
2. C2, C3, C4 y C6, junto con R1 a R4.
3. L1, L2 y L3 juntas: preparan lo demás.
4. A2, N1 y N3.
5. A4, porque toca el motor.
6. A5 y L5 en una versión aparte, sin mezclarlas con nada. C5, cuando haya tiempo.

## 7. Antes de añadir algo

1. ¿Ya hay una pieza en `theme.rs` o `motion.rs`? Usarla.
2. Leer la licencia en el propio proyecto, no en esta tabla.
3. Si se copia o adapta código: conservar el aviso y anotar de dónde salió.
4. Colores y medidas, en `theme.rs`. Textos, en español e inglés.
5. Comprobar los cinco juegos de colores, 100 % y 200 %, y solo con teclado.
6. Si se mueve: que obedezca a «Efectos» y a Windows con las animaciones apagadas.
7. Demo antes de programar si cambia cómo se ve o se usa.
