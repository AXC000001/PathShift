# Cómo contribuir a PathShift

*English below.*

¡Gracias por querer ayudar! PathShift mueve datos de usuario, así que la
prioridad número uno es **no perder nunca información**. Todas las
contribuciones se revisan con eso en mente.

## Formas de ayudar

- **Informar de un error**: abre un [issue](../../issues/new/choose) con la
  plantilla «Error». Indica tu versión de Windows y de PathShift, los pasos para
  reproducirlo y, si puedes, una captura.
- **Proponer una mejora**: usa la plantilla «Idea / mejora».
- **Traducciones**: la interfaz es bilingüe (español / inglés). Las correcciones
  de textos son muy bienvenidas.
- **Código**: abre antes un issue para comentar el cambio si es grande.

> ¿Encontraste un fallo de seguridad o algo que pueda borrar datos?
> **No abras un issue público**: sigue la [política de seguridad](SECURITY.md).

## Preparar el entorno

Necesitas Windows 10/11, [rustup](https://rustup.rs) y las
*Visual Studio 2022 Build Tools* (componente «Desarrollo para el escritorio con C++»).

```powershell
cargo build
cargo clippy --all-targets -- -D warnings
cargo test
```

Un cambio no está listo si cualquiera de estos tres comandos da **errores o
warnings**. La CI de GitHub ejecuta lo mismo en cada pull request.

## Reglas del código

1. **Solo `src/core/safe_fs.rs` puede borrar.** `remove_dir_all`,
   `remove_dir` y `remove_file` están prohibidos en el resto del código
   (`clippy.toml`).
2. **Ningún recorrido sigue enlaces** (`walkdir` con `follow_links(false)`).
3. **Nunca borrar datos sin verificar** y siempre con confirmación explícita.
   Preferir la Papelera.
4. **Todo texto visible es bilingüe**: `t("es", "en")` o `tr!("es {x}", "en {x}")`.
5. **No ejecutes `cargo fmt`**: el código no usa rustfmt y generaría un diff enorme.
6. Cambios pequeños y enfocados: un pull request por tema.

## Pull requests

1. Haz un fork y crea una rama desde `main`.
2. Haz tus cambios y comprueba que build, clippy y tests pasan sin warnings.
3. Prueba la app a mano si tu cambio afecta a mover, deshacer o borrar.
4. Abre el pull request rellenando la plantilla.

Al contribuir aceptas que tu código se publique bajo la licencia del proyecto,
[GPL-3.0-or-later](LICENSE). Respeta el [código de conducta](CODE_OF_CONDUCT.md).

---

## Contributing (English)

Thanks for helping! PathShift moves user data, so **never losing data** comes first.

- **Bugs and ideas**: open an [issue](../../issues/new/choose) using a template.
- **Security problems or anything that could delete data**: do not open a public
  issue, see [SECURITY.md](SECURITY.md).
- **Setup**: Windows 10/11, rustup and VS 2022 Build Tools (C++ desktop workload).
  `cargo build`, `cargo clippy --all-targets -- -D warnings` and `cargo test`
  must pass with no errors or warnings.
- **Code rules**: only `src/core/safe_fs.rs` may delete files; no traversal
  follows links; every visible string is bilingual (`t("es", "en")`); do not run
  `cargo fmt`.
- Contributions are licensed under [GPL-3.0-or-later](LICENSE) and must follow the
  [Code of Conduct](CODE_OF_CONDUCT.md). Issues and PRs in English are welcome.
