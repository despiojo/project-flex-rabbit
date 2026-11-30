---
status: accepted
date: 2026-11-28
---

# ADR 0001: Rust y bibliotecas especializadas

## Contexto

project-flex-rabbit necesita un motor propio con prioridad en físicas reactivas y personajes elásticos, una primera plataforma Windows y una base mantenible en Rust. La implementación debe evitar escribir motores generales cuando una biblioteca especializada puede resolver las partes difíciles.

## Decisión

Usar Rust y bibliotecas especializadas, manteniendo el control del núcleo del
motor y límites entre física, escena, renderizado y herramientas. El objetivo
inicial es Windows con `x86_64-pc-windows-msvc`; no se adopta un framework
completo ni FFI/C++ para el núcleo. Las dependencias y sus versiones vigentes
se registran en [`../dependencias.md`](../dependencias.md), y los requisitos
del entorno en [`../toolchain.md`](../toolchain.md).

## Alternativas

- **C++ con bibliotecas maduras:** mayor acceso a ecosistemas de motores y herramientas, pero costo mayor de seguridad de memoria, integración de build y mantenimiento Rust.
- **Bevy:** ECS, assets y renderer integrados, pero acopla el diseño del motor a una arquitectura concreta y puede introducir complejidad innecesaria al validar primero física y wgpu.
- **Godot con GDExtension:** productividad y editor rápidos, pero deja de ser un motor propio en la parte de ejecución y no conserva el control deseado sobre el núcleo.
- **C#/.NET:** buena productividad y herramientas, pero menor alineación con el ecosistema físico y gráfico Rust elegido.
- **Objetivo `x86_64-pc-windows-gnu`:** Rust lo clasifica como Tier 1 con herramientas de host y no necesita Visual Studio, pero su página de plataforma indica que no tiene mantenedores ni se mantiene adecuadamente, y que requiere un MinGW moderno. Se descarta para este proyecto; MSVC es el objetivo fijado.

## Referencias

- [The Rust crates ecosystem](https://crates.io/)
- [Rust platform support: Windows MSVC](https://doc.rust-lang.org/rustc/platform-support/windows-msvc.html)
- [Rust platform support: Windows GNU](https://doc.rust-lang.org/rustc/platform-support/windows-gnu.html)
- [winit documentation](https://docs.rs/winit/latest/winit/)
- [egui_winit documentation](https://docs.rs/egui-winit/latest/egui_winit/)
- [wgpu documentation](https://docs.rs/wgpu/latest/wgpu/)
