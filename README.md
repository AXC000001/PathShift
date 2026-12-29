<p align="center"><img src="assets/icon.png" width="96" alt="PathShift"></p>

# PathShift

*[English version](README.en.md)* · **Programado con IA** ([Créditos](#créditos))

App de escritorio para **Windows 11** que gestiona enlaces de carpeta (symlinks,
junctions y hardlinks). Su uso principal es **mover carpetas pesadas** (por
ejemplo de `%APPDATA%` o `%LOCALAPPDATA%`) **a otro disco** y dejar un enlace en
su lugar, para que los programas sigan funcionando como si nada hubiera cambiado.

[![CI](https://github.com/AXC000001/PathShift/actions/workflows/ci.yml/badge.svg)](https://github.com/AXC000001/PathShift/actions/workflows/ci.yml)

> La interfaz está en **español e inglés**: sigue el idioma de Windows y se puede
> cambiar en Configuración (🌐 Idioma / Language).

## Qué hace

- **Solo enlazar**: crea symlinks hacia una o varias carpetas que ya existen.
- **Mover carpeta**: copia la carpeta al destino, verifica la copia, aparta el
  original y deja un enlace. Antes **revisa todo solo**, sin tocar nada: permisos, programas
  abiertos y el espacio que le quedará a cada disco. También puedes **arrastrar carpetas**
  desde el Explorador a la ventana.
- **Varias carpetas de una vez**: con «+ Agregar» se forma una lista. Van a un mismo sitio, y al
  pulsar una puedes mandarla a otro o con otro nombre. Se mueven una por una: si una falla vuelve a su
  sitio y las demás siguen. Si PathShift se cierra de golpe, al abrirlo recuerda las que faltaban.
- **Carpeta maestra**: si varias se llaman igual (por ejemplo, las de un mismo programa en
  `Archivos de programa` y en `AppData`), ofrece guardarlas juntas en una sola carpeta. También
  puedes juntar las que quieras. Cada una conserva su enlace, y a la maestra se le cambia el nombre
  desde «Mis enlaces» sin romper nada.
- **Si algo estorba**: dice qué programa tiene abierta la carpeta y te deja cerrarlo ahí mismo, como
  con su X. Si falta un permiso, se vuelve a abrir como administrador con lo que ya elegiste. Si el
  programa no tiene ventana (o en modo experto) también puede forzar el cierre, avisando antes. Nunca cierra programas de Windows.
- En esas dos páginas, a la izquierda se elige de dónde, hacia dónde y con qué tipo de enlace, y a
  la derecha un recuadro dice siempre **qué sigue**: los pasos, cómo quedará, el avance y el resultado.
- **Atajos y discos**, en una tarjeta que se abre al pasar el mouse. Los atajos guardan las
  carpetas de donde sueles sacar cosas y donde sueles guardarlas: púlsalos o arrástralos a
  los campos. Los discos enseñan lo lleno que está cada uno y cómo quedará al mover.
- **A tu gusto**: el menú va arriba de fábrica y puede ir a la izquierda, a la derecha o abajo. La tarjeta se
  arrastra a cualquier lado, puede quedar siempre a la vista u oculta (Ctrl + B la enseña; la tecla se puede cambiar), y
  sus atajos y discos se ven en lista o en cuadrícula. Cada parte se desplaza y se agranda por
  su cuenta.
- **Agregar rápido**: arrastra las carpetas, cópialas en el Explorador y pégalas con Ctrl + V, o
  elígelas todas y usa «Mover con PathShift» en el clic derecho (se activa en Configuración).
- **Atajos temporales**: los últimos sitios donde guardaste algo salen en «Hacia» hasta cerrar
  PathShift; con «+» se quedan.
- **Sin interrupciones**: mientras copia, la PC no se suspende sola. La pantalla sí se puede apagar. Si quieres, apaga la PC al terminar.
- **En la bandeja** (opcional, apagado de fábrica): al cerrar la ventana, PathShift se queda junto al reloj. Una copia en marcha sigue y te avisa al terminar.
- **Teclado y Ayuda**: todas las teclas se pueden cambiar, y F1 abre una Ayuda sin conexión que
  explica cada error: qué pasó, cómo están tus datos y qué hacer.
- **Efectos a tu gusto**: cuatro estilos, o cada efecto por separado (encendido, intensidad y
  velocidad). Si Windows tiene las animaciones apagadas, PathShift tampoco se mueve.
- **Mis enlaces**: lista las operaciones hechas y el estado de cada enlace
  (correcto, roto, disco desconectado). Los que se llaman igual, o están en una misma carpeta
  maestra, salen juntos en un grupo; en el disco no se mueve nada. Permite:
  - **Deshacer**: devuelve los datos a su sitio original.
  - **Liberar espacio**: envía a la Papelera la copia de respaldo del original, de uno en uno, de
    los que marques o de todos los que funcionan. El espacio vuelve al vaciar la Papelera.
  - **Reparar**: si el disco destino cambió de letra (por ejemplo `D:` -> `E:`),
    lo encuentra por su número de serie y rehace el enlace. Si un programa cambió el
    enlace por una carpeta nueva (suele pasar al actualizarse), la aparta como
    `*.pathshift-new`, sin borrarla, y vuelve a poner el enlace.
  - **Quitar de la lista** los enlaces que ya no existen, cuando tampoco están sus archivos. No
    borra nada, y no se ofrece si el disco está desconectado.
  - **Mostrar** solo una parte de la lista y **ordenarla**.
  - **Limpiar historial** de operaciones terminadas que ya no dejan nada en disco.
  - Ver **cuánto has sacado de cada disco** y abrir el origen o el destino en el
    Explorador.
- **Buscar enlaces** que no creó PathShift y registrarlos para vigilarlos.
- **Avance en la barra de tareas** mientras copia; al terminar, el icono parpadea si
  estás en otra ventana.
- **Clic derecho en una carpeta > «Mover con PathShift»** (opcional, apagado de
  fábrica; en Windows 11 sale en «Mostrar más opciones»). Se activa en Configuración:
  apágalo antes de borrar PathShift.
- **Buscar actualizaciones** con un botón. Es lo único que se conecta a internet
  (consulta la última versión en GitHub) y solo si lo pulsas; no descarga ni instala nada.
- **Configuración**: colores (de fábrica, claro u oscuro según Windows; también Abismo, Profundo, Retro, Oscuro o Claro), tamaño de la interfaz (de 50 a 200 %, o uno personalizado con el ajuste fino, además de la escala de Windows; también
  con Ctrl + / Ctrl −), idioma, carpeta destino y tipo de enlace por defecto, estado de los
  permisos para symlinks, la carpeta donde PathShift guarda sus datos y un **modo experto**
  opcional.

## Seguridad

PathShift está pensado para no perder datos:

- Cada paso queda escrito en un **journal** antes de hacerse. Si algo falla (o se
  va la luz) la operación se **revierte** y todo queda como estaba.
- El original **no se borra**: se renombra a `*.pathshift-bak` hasta que tú
  decidas liberar el espacio, y entonces va a la **Papelera**.
- Rutas prohibidas: raíz del disco, `C:\Windows`, `Program Files`, la raíz del
  perfil de usuario y las apps de la Microsoft Store.
- Ningún recorrido sigue enlaces, y solo un módulo del código puede borrar.

> **Cierra la aplicación** que usa la carpeta antes de moverla (revisa también los
> iconos junto al reloj). Si algo la está usando, PathShift te dice qué
> programa es antes de copiar nada.

### Modo experto

En Configuración puedes «despedir a la niñera»: se quitan las ventanas de
confirmación y se pueden encender opciones peligrosas (mover en un clic, permitir
carpetas de programas, no guardar respaldos, borrar para siempre), cada una con su
propia advertencia.
Úsalo solo si sabes lo que haces: **puedes perder información**.

## Symlink, junction o hardlink

| Tipo | Carpetas | Otro disco | Permisos |
|---|---|---|---|
| Junction (por defecto) | Sí | Sí (local) | Ninguno |
| Symlink | Sí | Sí | Modo de desarrollador o administrador |
| Hardlink | No (solo archivos) | No | Ninguno |

PathShift trabaja con carpetas, así que en la práctica usa **Junction** o
**Symlink**; Hardlink aparece como opción pero el plan lo bloquea y explica por qué.

Para crear symlinks activa el **Modo de desarrollador** de Windows
(Configuración > Sistema > Para desarrolladores) o ejecuta PathShift como
administrador. La pestaña Configuración te dice si ya tienes permiso.

## Compilar desde el código

Necesitas [Rust](https://rustup.rs) con el toolchain MSVC (Visual Studio Build
Tools con «Desarrollo para el escritorio con C++»).

```powershell
cargo build --release
```

El ejecutable queda en `target\release\pathshift.exe`. Los datos de la app
(journal y configuración) se guardan en `%LOCALAPPDATA%\PathShift`, o en la carpeta
que elijas en Configuración.

Pruebas:

```powershell
cargo test
```

El icono se genera con `assets/make-icon.ps1`.

## Contribuir

Cualquiera puede proponer cambios: haz un *fork*, crea una rama y abre un
*pull request*. GitHub compila y pasa clippy y las pruebas automáticamente en
cada pull request; nada entra al proyecto sin que el autor lo revise y acepte.

Los textos de la interfaz van en pareja español/inglés en el código:
`t("texto", "text")` o `tr!("… {x} …", "… {x} …")` (ver `src/core/i18n.rs`).

## Créditos

> 🤖 **Programado con IA.** Todo el código de PathShift es escrito por
> **Claude** (modelo IA de [Anthropic](https://www.anthropic.com)).

- **Idea, diseño, decisiones y pruebas reales**: [AXC000001](https://github.com/AXC000001)
- **Programación**: Claude (Anthropic), con [Claude Code](https://claude.com/claude-code)

Cada función se probó en un Windows real antes de darla por terminada. Aun así,
revisa el código si vas a depender de él: está abierto justamente para eso.

## Licencia

[GPL-3.0](LICENSE). Puedes usar, estudiar, modificar y compartir PathShift; las
versiones modificadas que distribuyas deben seguir siendo libres bajo la misma
licencia.

Se ofrece **sin ninguna garantía**. Ten copias de seguridad de lo importante.

La letra es [Noto Sans](https://github.com/notofonts/latin-greek-cyrillic), de The Noto Project Authors, con licencia
[SIL Open Font License 1.1](assets/fonts/OFL.txt).
