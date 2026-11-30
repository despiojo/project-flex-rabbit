# Arquitectura inicial del motor

El diagrama describe límites y flujo de datos. La base actual integra winit,
wgpu sobre Vulkan, física Rapier y egui activable; la animación procedural
se evalúa aparte y no está integrada en la escena.

```mermaid
flowchart LR
    Window["Ventana y entrada<br/>winit"]
    Loop["Núcleo<br/>reloj fijo y frame pacing"]
    Scene["Escena y recursos<br/>poses 3D y geometría"]
    Physics["Física 3D<br/>Rapier 0.36.1<br/>fork local validado"]
    Animation["Animación procedural<br/>evaluación posterior"]
    Interpolation["Interpolación visual<br/>estado anterior y actual"]
    Camera["Cámara lateral<br/>plano X/Y; profundidad Z"]
    Renderer["Renderizador<br/>wgpu y Vulkan"]
    Tools["Herramientas de depuración<br/>egui: opcional"]

    Window -->|eventos| Loop
    Tools -->|comandos explícitos| Loop
    Loop -->|paso fijo y comandos| Physics
    Scene -->|configuración y recursos| Physics
    Physics -->|poses por paso| Scene
    Physics -->|estado físico| Animation
    Animation -->|objetivos o fuerzas| Physics
    Scene -->|poses anterior y actual| Interpolation
    Loop -->|factor de interpolación| Interpolation
    Interpolation -->|poses solo visuales| Renderer
    Scene -->|mallas y recursos| Renderer
    Camera -->|vista y proyección| Renderer
    Tools -.->|interfaz y diagnóstico| Renderer
    Renderer -->|presentación| Window
```

La física conserva la autoridad sobre el estado simulado; interpolar o
dibujar no modifica ese estado. La cámara observa una escena 3D y no convierte
la física en 2D. Las herramientas solo cambian la simulación mediante
comandos explícitos. El ragdoll activo no es requisito de la base.

Las convenciones espaciales y temporales están en
[`simulacion.md`](simulacion.md), y la decisión que las establece en
[`adr/0002-mundo-3d-lateral.md`](adr/0002-mundo-3d-lateral.md). La selección
de versiones y features está en `docs\dependencias.md`.
