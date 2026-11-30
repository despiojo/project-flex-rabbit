---
status: accepted
date: 2026-11-28
---

# ADR 0002: Mundo 3D con vista lateral

El motor representa modelos, colisiones y articulaciones en 3D, con una vista lateral inicial y movimiento dinámico restringido al plano X/Y. Así se conserva la geometría 3D sin convertir la física en 2D; las reglas de ejes, paso fijo, pausa, reinicio e interpolación están en [las convenciones de simulación](../simulacion.md).

La cámara lateral inicial es ortográfica. La perspectiva y el uso de profundidad visual quedan fuera de esta decisión.

## Alternativas consideradas

- **Física 2D con modelos planos:** más simple, pero no valida geometría, articulaciones ni cámara 3D.
- **Mundo 3D con movimiento lateral:** conserva volumen 3D y permite ampliar grados de libertad después, a cambio de imponer y validar restricciones explícitas.
- **Plano Y/Z con cámara sobre X:** alternativa válida para futuros assets, pero se fija X/Y como convención inicial.
