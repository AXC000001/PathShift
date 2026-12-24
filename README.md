<p align="center"><img src="assets/icon.png" width="96" alt="PathShift"></p>

# PathShift

*[English version](README.en.md)* · **Programado con IA** ([Créditos](#créditos))

App de escritorio para **Windows 11** que gestiona enlaces de carpeta (symlinks,
junctions y hardlinks). Su uso principal es **mover carpetas pesadas** (por
ejemplo de `%APPDATA%` o `%LOCALAPPDATA%`) **a otro disco** y dejar un enlace en
su lugar, para que los programas sigan funcionando como si nada hubiera cambiado.

[![CI](https://github.com/AXC000001/PathShift/actions/workflows/ci.yml/badge.svg)](https://github.com/AXC000001/PathShift/actions/workflows/ci.yml)

> **Esto es la beta 0.4.0.** Una versión de prueba con la interfaz más personalizable.
> Parte de ella cambiará en la versión final; la estable está en
> [Releases](https://github.com/AXC000001/PathShift/releases/latest).

> La interfaz está en **español e inglés**: sigue el idioma de Windows y se puede
> cambiar en Configuración (🌐 Idioma / Language).

## Qué hace

- **Solo enlazar**: crea un symlink hacia una carpeta que ya existe.
- **Mover carpeta**: copia la carpeta al destino, verifica la copia, aparta el
  original y deja un enlace. Antes muestra una **simulación** de lo que va a pasar,
  con el espacio libre que le quedará a cada disco. También puedes **arrastrar una
  carpeta** desde el Explorador a la ventana.
- Esas dos páginas tienen dos vistas: **Visual** (de un sitio a otro, con el
  espacio de cada disco y el avance en la flecha) y **Sencilla** (solo los campos).
- **Atajos y discos**, en una tarjeta que se abre al pasar el mouse. Los atajos guardan las
  carpetas de donde sueles sacar cosas y donde sueles guardarlas: púlsalos o arrástralos a
  los campos. Los discos enseñan lo lleno que está cada uno y, al simular, cómo quedará.
- **A tu gusto**: el menú puede ir a la izquierda, arriba, a la derecha o abajo. La tarjeta se
  arrastra a cualquier lado, y puede quedar siempre a la vista, en una bandeja como la de
  Windows u oculta (Ctrl + B la enseña; la tecla se puede cambiar). Cada parte se
  desplaza y se agranda por su cuenta.
- **Mis enlaces**: lista las operaciones hechas y el estado de cada enlace
  (correcto, roto, disco desconectado). Permite:
  - **Deshacer**: devuelve los datos a su sitio original.
  - **Liberar espacio**: envía a la Papelera la copia de respaldo del original.
  - **Reparar**: si el disco destino cambió de letra (por ejemplo `D:` -> `E:`),
    lo encuentra por su número de serie y rehace el enlace. Si un programa cambió el
    enlace por una carpeta nueva (suele pasar al actualizarse), la aparta como
    `*.pathshift-new`, sin borrarla, y vuelve a poner el enlace.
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
- **Configuración**: colores (PathShift, oscuro, claro o según Windows), tamaño de la interfaz (de 50 a 200 %, o uno personalizado con el ajuste fino, además de la escala de Windows; también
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
