# ADR 0004: Renderizado con wgpu sobre Vulkan

- **Estado:** Implementación inicial con wgpu/Vulkan; fallback DX12 y aceptación visual completa pendientes.
- **Fecha:** 2026-11-28

## Contexto

El primer objetivo necesita una ventana, modelos 3D simples, una vista lateral, debug rendering y herramientas. wgpu ofrece una API Rust portable sobre Vulkan y otros backends. En Windows, Vulkan es una opción disponible, pero no la única ni necesariamente la más fiable en todos los equipos.

## Estado

**Implementado:** aplicación Windows con `winit` y `wgpu`, backend Vulkan,
shader WGSL, escena 3D con profundidad, captura de color/profundidad y
herramientas optativas. La aplicación no habilita DX12.

**Pendiente:** decidir si Vulkan será un requisito permanente o si se añadirá
un fallback DX12. La validación existente cubre escenarios concretos, pero no
completa toda la aceptación visual: faltan capturas conservadas a 1280×720 y
1920×1080, la verificación integral de resize/minimizar/restaurar y evidencia
de presentación real prolongada. Procedimiento y límites medidos:
`docs\validacion-visual.md`.

## Decisión o propuesta

La implementación inicial es:

- `winit` para creación de ventana y eventos;
- `wgpu` para device, surface, pipeline y swapchain;
- `WGSL` como lenguaje de shaders inicial;
- Vulkan como único backend habilitado mediante selección en wgpu;
- egui sobre wgpu/winit solo para herramientas;
- renderer forward simple al principio.

wgpu también soporta DX12 en Windows, pero no está habilitado ni evaluado como
fallback en esta implementación.

## Flujo inicial

1. crear window/surface;
2. seleccionar adapter y backend;
3. crear device/queue;
4. configurar surface;
5. renderizar un mesh de box;
6. añadir ground/depth/camera;
7. añadir instancing de boxes;
8. añadir debug line rendering;
9. integrar egui como capa opcional.

El fixed timestep físico no controlará el frame loop. El frame loop consume interpolated physics poses y render state.

## Alternativas

- **wgpu con DX12 preferido:** mejor cobertura de Windows moderna en muchos equipos, pero no valida primero la propuesta Vulkan acordada.
- **Vulkan directo con ash:** más control sobre recursos, synchronization y profiling, pero amplía la implementación y el alcance de mantenimiento.
- **DirectX 12 directo:** API familiar en Windows y buena integración con tooling Microsoft, pero enlaza el primer producto a Windows y aumenta complejidad.
- **OpenGL/GLES:** compatible con más drivers antiguos, pero menor alineación con un renderer moderno y no es el objetivo Vulkan.
- **Renderer 2D sobre wgpu:** más rápido al principio, pero no demuestra cámaras, meshes, profundidad y render 3D.
- **Integrar Bevy para rendering:** reduce código inicial, pero acopla ECS, assets y renderer y difiere la decisión de arquitectura propia.

## Consecuencias

### Positivas

- API Rust segura y portable.
- Soporte Vulkan explícito en Windows, Linux y Android.
- WGSL reduce el crecimiento de sistemas de compilación en la fase inicial.
- Abstrae diferencias entre dispositivos y permite probar DX12 sin reescribir un renderer completo.

### Negativas

- Seleccionar Vulkan no garantiza disponibilidad en todas las máquinas.
- wgpu añade una capa sobre el intercambio de recursos y puede ocultar detalles de driver.
- Multiview, compute, feature detection y shaders avanzados pueden variar por backend.
- egui-wgpu depende de versiones compatibles de wgpu y winit.

### Riesgos y mitigaciones

- **Sin adapter Vulkan:** devolver un diagnóstico claro y permitir DX12 solo como fallback probado.
- **Swapchain resize:** recrear surface/config después de resize y al perder surface.
- **Depth mismatch:** fijar una profundidad y formato únicos para el renderer básico.
- **Shader portability:** mantener WGSL inicial simple y verificar por feature.
- **UI cost:** la UI de egui debe estar aislada y desactivable.
- **GPU stalls:** registrar pipeline and queue timing sin asumir un contador disponible en todos los drivers.

## Criterios de aceptación

- Se abre una ventana de al menos 1280x720 en Windows.
- wgpu selecciona Vulkan o informa el backend real y el motivo de fallback.
- Se dibuja un box con ground, cámara lateral y depth de forma estable.
- Resize, minimize y restore no pierden device/surface de forma silenciosa.
- egui puede activarse y desactivarse sin afectar al paso físico.
- 300 segundos de ejecución no muestran acumulación de recursos ni crecimiento lineal de memoria.
- 60 FPS o el umbral acordado se mide contra el baseline documentado del hardware.

## Referencias

- [wgpu documentation](https://docs.rs/wgpu/latest/wgpu/)
- [wgpu backends](https://docs.rs/wgpu/latest/struct.Backends.html)
- [winit documentation](https://docs.rs/winit/latest/winit/)
- [egui-winit documentation](https://docs.rs/egui-winit/latest/egui_winit/)
