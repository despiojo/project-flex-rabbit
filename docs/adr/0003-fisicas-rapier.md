---
status: accepted
date: 2026-11-28
---

# ADR 0003: Física con fork de Rapier

## Contexto

Se necesita un solver 3D de cuerpos rígidos y articulaciones con una ruta
controlada para ampliar capacidades. Rapier ofrece una base Rust adecuada,
pero sus capacidades experimentales no se consideran soporte general de
deformables, destrucción o fluidos.

## Decisión

Adoptar Rapier 3D `0.36.1` como base del solver rígido y mantener un fork
controlado. La pérdida de fricción con restricciones planares del
[issue #1047](https://github.com/dimforge/rapier/issues/1047) justificó una
corrección local. Se descartó adoptar sin cambios el enfoque del
[PR #1048](https://github.com/dimforge/rapier/pull/1048), porque su fallback
no cubría de forma segura matrices singulares acopladas ni todos los términos
de masa efectiva. La procedencia, el parche, los resultados medidos y la
política de actualización están en
[`../dependencias.md`](../dependencias.md); los límites de aceptación física,
en [`../../plan/architecture-engine-foundation-1.md`](../../plan/architecture-engine-foundation-1.md).

Esta decisión cubre la base rígida inicial. El alcance de deformables,
destrucción y fluidos sigue abierto y se evalúa de forma aislada; sus resultados
no amplían la aceptación del solver rígido.

## Referencias

- [Rapier repository](https://github.com/dimforge/rapier)
- [Rapier issue #1047: planar locked-axis friction loss](https://github.com/dimforge/rapier/issues/1047)
- [Rapier PR #1048: keep friction when the tangent effective-mass matrix is singular](https://github.com/dimforge/rapier/pull/1048)
- [Rapier changelog](https://github.com/dimforge/rapier/blob/master/CHANGELOG.md)
- [Rapier soft-bodies](https://rapier.rs/docs/user_guides/rust/soft_bodies/)
- [Rapier soft-body clusters](https://rapier.rs/docs/user_guides/rust/soft_body_clusters/)
- [Rapier deformable colliders](https://rapier.rs/docs/user_guides/rust/soft_body_deformable_colliders/)
- [Rapier tearing/cutting](https://rapier.rs/docs/user_guides/rust/soft_body_tearing/)
- [Rapier GitHub issues](https://github.com/dimforge/rapier/issues)
