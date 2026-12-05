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

- **Crear enlace**: crea un symlink o junction hacia una carpeta que ya existe.
- **Mover y enlazar**: copia la carpeta al destino, verifica la copia, aparta el
  original y deja un enlace. Antes muestra una **simulación** de lo que va a pasar,
  con el espacio libre que le quedará a cada disco. También puedes **arrastrar una
  carpeta** desde el Explorador a la ventana.
- **Gestionar**: lista las operaciones hechas y el estado de cada enlace
  (correcto, roto, disco desconectado). Permite:
  - **Deshacer**: devuelve los datos a su sitio original.
  - **Liberar espacio**: envía a la Papelera la copia de respaldo del original.
  - **Reparar**: si el disco destino cambió de letra (por ejemplo `D:` -> `E:`),
    lo encuentra por su número de serie y rehace el enlace.
  - **Buscar enlaces** que no creó PathShift y registrarlos para vigilarlos.
  - **Limpiar historial** de operaciones terminadas que ya no dejan nada en disco.
  - Ver **cuánto has sacado de cada disco** y abrir el origen o el destino en el
    Explorador.
- **Configuración**: tamaño de la interfaz (80 / 90 / 100 % o ajuste fino, también
  con Ctrl + / Ctrl −), idioma, carpeta destino y tipo de enlace por defecto, estado de los
  permisos para symlinks y un **modo experto** opcional.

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
> iconos junto al reloj). Si algo la está usando, PathShift no podrá terminar y
> dejará todo como estaba.

### Modo experto

En Configuración puedes «despedir a la niñera»: se quitan las ventanas de
confirmación y aparecen opciones peligrosas (mover en un clic, borrar respaldos
para siempre, mover carpetas de programas), cada una con su propia advertencia.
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
(journal y configuración) se guardan en `%LOCALAPPDATA%\PathShift`.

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
