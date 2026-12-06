## Qué cambia / What changes

<!-- Describe el cambio y por qué. Si cierra un issue: "Closes #123". -->

## Cómo se ha probado / How it was tested

<!-- Pasos que seguiste en la app, casos probados... -->

## Comprobaciones / Checklist

- [ ] `cargo build`, `cargo clippy --all-targets -- -D warnings` y `cargo test` pasan sin warnings
- [ ] Ningún código fuera de `core/safe_fs.rs` borra archivos o carpetas
- [ ] Los textos visibles nuevos son bilingües (`t("es", "en")` / `tr!`)
- [ ] No he ejecutado `cargo fmt` sobre archivos que no he cambiado
- [ ] Si afecta a mover, deshacer o borrar: lo he probado a mano en la app
