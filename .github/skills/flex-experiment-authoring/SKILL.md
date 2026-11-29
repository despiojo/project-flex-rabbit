---
name: flex-experiment-authoring
description: Añadir un experimento Rust aislado y opt-in sin alterar el comportamiento normal del motor. Usar al prototipar física o subsistemas y comprobar sus límites.
---

# Experimentos aislados

1. Define la pregunta, escenario, controles, métricas, duración, semilla y
   criterios de fallo antes de medir. Distingue hipótesis de resultados.
2. Crea el crate en `crates\`, con su propio `[workspace]`, `Cargo.toml` y
   `Cargo.lock` versionado; usa `publish = false`. Sigue los manifiestos de
   `crates\ragdoll` y `crates\deformables`. Declara solo las dependencias y
   features necesarias; si usas Rapier, apunta al fork local parcheado, no a
   otra copia ni a la versión publicada.
3. Mantén ejecutable y pruebas independientes de la aplicación y del
   manifiesto raíz. No actives el experimento en el arranque ni alteres la
   física normal, el render o las herramientas; la integración posterior
   requiere una decisión explícita.
4. Comprueba estados finitos y cuarentena en cada paso, pruebas de repetición
   y reset cuando correspondan, y límites específicos del escenario. No
   afirmes que una muestra supera un gate general.
5. Añade un README propio y anota mediciones, procedimiento y límites con
   `flex-experiment-results`. No sobrescribas datos previos.

Prepara el fork con `motor-flex`. Desde la raíz, estas órdenes comprueban los
dos patrones existentes; usa después el manifiesto del nuevo crate:

```powershell
cargo +1.99.1-x86_64-pc-windows-msvc test --locked --manifest-path crates\ragdoll\Cargo.toml
cargo +1.99.1-x86_64-pc-windows-msvc test --locked --manifest-path crates\deformables\Cargo.toml
```

`--locked` exige un lockfile ya resuelto y compatible: no crea ni actualiza
el primer `Cargo.lock`. Si falta o debe actualizarse, identifica el bloqueo
y coordina una resolución autorizada; no copies un lock incompatible ni
presentes una ejecución sin lock como validada. Un lockfile fija las
dependencias de Cargo, no el contenido mutable del fork.
