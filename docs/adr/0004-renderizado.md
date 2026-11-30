---
status: accepted
scope: initial implementation; DX12 fallback undecided
date: 2026-11-28
---

# ADR 0004: Renderizado con wgpu sobre Vulkan

## Contexto

El primer objetivo necesita una ventana, modelos 3D simples, una vista lateral, debug rendering y herramientas. wgpu ofrece una API Rust portable sobre Vulkan y otros backends. En Windows, Vulkan es una opción disponible, pero no la única ni necesariamente la más fiable en todos los equipos.

## Decisión

Usar `wgpu` como abstracción de renderizado y habilitar únicamente Vulkan en la
implementación inicial de Windows. No se habilita fallback DX12 hasta que se
implemente y valide explícitamente. Esta elección permite validar primero el
backend acordado sin cerrar la posibilidad de añadir otros backends de wgpu.
El procedimiento y los resultados de aceptación visual están en
[`../validacion-visual.md`](../validacion-visual.md); versiones y features,
en [`../dependencias.md`](../dependencias.md).

## Alternativas

- **wgpu con DX12 preferido:** mejor cobertura de Windows moderna en muchos equipos, pero no valida primero la propuesta Vulkan acordada.
- **Vulkan directo con ash:** más control sobre recursos, synchronization y profiling, pero amplía la implementación y el alcance de mantenimiento.
- **DirectX 12 directo:** API familiar en Windows y buena integración con tooling Microsoft, pero enlaza el primer producto a Windows y aumenta complejidad.
- **OpenGL/GLES:** compatible con más drivers antiguos, pero menor alineación con un renderer moderno y no es el objetivo Vulkan.
- **Renderer 2D sobre wgpu:** más rápido al principio, pero no demuestra cámaras, meshes, profundidad y render 3D.
- **Integrar Bevy para rendering:** reduce código inicial, pero acopla ECS, assets y renderer y difiere la decisión de arquitectura propia.

## Referencias

- [wgpu documentation](https://docs.rs/wgpu/latest/wgpu/)
- [wgpu backends](https://docs.rs/wgpu/latest/struct.Backends.html)
- [winit documentation](https://docs.rs/winit/latest/winit/)
- [egui-winit documentation](https://docs.rs/egui-winit/latest/egui_winit/)
