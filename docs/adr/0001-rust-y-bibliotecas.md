# ADR 0001: Rust y bibliotecas especializadas

- **Estado:** Acordado
- **Fecha:** 2026-11-28

## Contexto

project-flex-rabbit necesita un motor propio con prioridad en físicas reactivas y personajes elásticos, una primera plataforma Windows y una base mantenible en Rust. La implementación debe evitar escribir motores generales cuando una biblioteca especializada puede resolver las partes difíciles.

## Estado

**Acordado:** usar Rust, bibliotecas especializadas y mantener el control del núcleo del motor. El objetivo inicial de Windows es `x86_64-pc-windows-msvc`; la base física es un fork de `rapier3d 0.36.1`.

**Estado actual:** la aplicación usa `winit`, `wgpu` sobre Vulkan y `egui`
optativo; las versiones y features fijadas por los lockfiles se registran en
`docs\dependencias.md`. Esta configuración es la implementación vigente, no
una afirmación de que la arquitectura completa esté cerrada.

**Pendiente:** decidir si se necesita ECS/scene graph, la organización final
del motor y las políticas de async y assets. La carga y recarga optativa de
escenas ya están implementadas (AG-20/21); su alcance y límites constan en
`docs\agentic.md` y `crates\scene\README.md`.

## Decisión o propuesta

Rust será el lenguaje principal. Se conservarán límites claros entre:

1. núcleo del motor y reloj;
2. escena y recursos;
3. física;
4. animación procedural;
5. renderizado;
6. herramientas de depuración.

La elección de MSVC no modifica la toolchain predeterminada del equipo. Las
versiones candidatas, features y mínimos de Rust se registran en
`docs\dependencias.md`; el entorno observado y sus excepciones, en
`docs\toolchain.md`.

La implementación actual usa:

- `winit` para ventana, eventos y entrada;
- `wgpu` con Vulkan para gráficos;
- `egui` optativo para herramientas;
- `glam` en el renderer y arrays 3D/cuaterniones XYZW en la frontera con Rapier.

No se adopta Bevy ni un framework completo de juego en esta fase. Tampoco se adopta una solución FFI o C++ para el núcleo inicial.

## Alternativas

- **C++ con bibliotecas maduras:** mayor acceso a ecosistemas de motores y herramientas, pero costo mayor de seguridad de memoria, integración de build y mantenimiento Rust.
- **Bevy:** ECS, assets y renderer integrados, pero acopla el diseño del motor a una arquitectura concreta y puede introducir complejidad innecesaria al validar primero física y wgpu.
- **Godot con GDExtension:** productividad y editor rápidos, pero deja de ser un motor propio en la parte de ejecución y no conserva el control deseado sobre el núcleo.
- **C#/.NET:** buena productividad y herramientas, pero menor alineación con el ecosistema físico y gráfico Rust elegido.
- **Objetivo `x86_64-pc-windows-gnu`:** Rust lo clasifica como Tier 1 con herramientas de host y no necesita Visual Studio, pero su página de plataforma indica que no tiene mantenedores ni se mantiene adecuadamente, y que requiere un MinGW moderno. Es la toolchain predeterminada actual del equipo; se descartó por decisión del usuario y MSVC se fija por proyecto.

## Consecuencias

### Positivas

- Seguridad de memoria y expresividad adecuadas para datos físicos y gráficos.
- Interfaces modulares que permiten reemplazar renderer o herramientas sin reescribir física.
- Dependencias compartidas por el ecosistema Rust reducen integración de C/C++.
- Mejor control de la evolución del motor.
- MSVC es un objetivo Tier 1 de Rust con herramientas de host y mantenedores asignados, y produce información de depuración nativa de Windows (CodeView/PDB).

### Negativas

- Hay que resolver el scene graph, assets, plugin/extension boundaries y tooling.
- Algunas APIs presentan cambios frecuentes o documentación incompleta.
- Integrar Rapier, wgpu y egui exige adaptadores y pruebas de compatibilidad de tipos.
- Windows y Vulkan deberán probarse con diferentes controladores.
- MSVC exige las herramientas de compilación C++ de Visual Studio en cada equipo de compilación (presentes en el equipo actual según `docs\toolchain.md`); la licencia aplicable a la edición usada y el enlace del CRT, estático o dinámico, quedan por verificar. Como la toolchain predeterminada del equipo es GNU, MSVC debe fijarse por proyecto.

### Riesgos y mitigaciones

- **Fuga de responsabilidades:** cada módulo debe depender de interfaces y datos mínimos.
- **Duplicación de tipos:** definir tipos de escena y conversión explícita desde/hacia Rapier y wgpu.
- **Crecimiento prematuro:** no crear ECS, scripting o editor antes de probar el bucle ventana + render + física.
- **Dependencias no bloqueadas:** fijar versiones por fase y registrar cambios upstream.

## Referencias

- [The Rust crates ecosystem](https://crates.io/)
- [Rust platform support: Windows MSVC](https://doc.rust-lang.org/rustc/platform-support/windows-msvc.html)
- [Rust platform support: Windows GNU](https://doc.rust-lang.org/rustc/platform-support/windows-gnu.html)
- [winit documentation](https://docs.rs/winit/latest/winit/)
- [egui_winit documentation](https://docs.rs/egui-winit/latest/egui_winit/)
- [wgpu documentation](https://docs.rs/wgpu/latest/wgpu/)
