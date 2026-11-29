# Entorno de desarrollo en Windows

Datos comprobados el 28 de noviembre de 2026. Son propios de este equipo y
deben actualizarse si cambia el entorno.

## Herramientas y plataforma

| Elemento | Estado observado |
|---|---|
| Sistema | Windows 11 Pro x64, compilación 10.0.26300. |
| Rust | `rustc 1.99.1`; la toolchain activa por defecto es `1.99.1-x86_64-pc-windows-gnu`. |
| Cargo | `cargo 1.99.1`. |
| Objetivo acordado | `x86_64-pc-windows-msvc`; está instalada la toolchain `1.99.1-x86_64-pc-windows-msvc`. La configuración global sigue usando GNU. |
| Enlace | Un programa mínimo compiló y enlazó con cada toolchain. El arnés, las pruebas del fork y el motor compilan y se ejecutan con MSVC 1.99.1. |
| Herramientas nativas | Visual Studio Community con herramientas C++ está instalado en `C:\Program Files\Microsoft Visual Studio\18\Community`. `cl.exe`, `link.exe` y `gcc.exe` no estaban en `PATH`; una futura dependencia nativa puede necesitar una configuración adicional. |

El objetivo MSVC es una decisión acordada para el proyecto, no un cambio de
la toolchain global. Ambos objetivos x64 de Windows son Tier 1; la
[documentación de Rust para Windows GNU](https://doc.rust-lang.org/rustc/platform-support/windows-gnu.html)
advierte que ese objetivo carece actualmente de mantenedores.

Rapier 0.36.1 declara Rust 1.86. La combinación propuesta con wgpu 30.0.2
requiere al menos 1.87 y, si se incluyen los paquetes egui 0.37.0 propuestos,
al menos 1.95. Estos son mínimos declarados de dependencias directas, no un
MSRV validado de todo el árbol; la toolchain instalada 1.99.1 los supera.
Las versiones y sus estados están en `docs\dependencias.md`.

## Vulkan

| Elemento | Estado observado |
|---|---|
| GPU | NVIDIA GeForce RTX 4090, controlador 621.40. |
| Cargador | `C:\Windows\System32\vulkan-1.dll`, versión 1.4.357.0. |
| Inspección | `vulkaninfo.exe --summary` devolvió código 0, enumeró la GPU con Vulkan 1.4.357 y `VK_KHR_win32_surface`. |
| SDK | `VULKAN_SDK` no está definido; esto no demuestra por sí solo si hay un SDK instalado. |

La inspección normal informó de una advertencia de versión de
`VK_LAYER_reshade` y del error 1114 al cargar
`C:\ProgramData\ReShade\ReShade64.dll`. Al desactivar solo esa capa para el
proceso de diagnóstico, el error de carga desapareció y se enumeró la misma
GPU. No se modificó la configuración global. Para repetir esa comparación
en un proceso hijo:

```powershell
powershell.exe -NoProfile -Command '$env:VK_LOADER_LAYERS_DISABLE = "VK_LAYER_reshade"; & vulkaninfo.exe --summary; exit $LASTEXITCODE'
```

Esta observación de `vulkaninfo` por sí sola no demuestra que wgpu pueda crear
un device o una surface. El plan registra TASK-006 —probe de wgpu Vulkan—
como completada; la aceptación visual completa de TEST-002 sigue pendiente.
No se desactivará la capa para el proyecto de forma permanente sin una decisión
específica.

## Rutas y excepciones

| Elemento | Ubicación o estado actual |
|---|---|
| Proyecto | `D:\project-flex-rabbit`; contiene un fork local de Rapier y un arnés de pruebas independientes. |
| Ejecutables de Rust | `F:\Rust\cargo\bin`. |
| `CARGO_HOME` | `F:\Rust\cargo`; incluye la ubicación actual de la caché de Cargo, fuera del proyecto. |
| `RUSTUP_HOME` | `F:\Rust\rustup`; contiene las toolchains instaladas, fuera del proyecto. |
| `CARGO_TARGET_DIR` | No definido en el entorno inspeccionado. |
| `TEMP` y `TMP` | La carpeta temporal del perfil local de Windows (`%LOCALAPPDATA%\Temp`). |
| Componentes de Windows | Visual Studio, el cargador Vulkan y la capa ReShade se encuentran en C:. |

Estas ubicaciones externas son excepciones observadas, no autorizaciones para
mover o reinstalar herramientas. El motor tiene `Cargo.toml` y `Cargo.lock`, pero no `rust-toolchain.toml` ni
configuración local de Cargo. El arnés independiente tiene manifiesto y
lockfile propios. Esta implementación se desarrolló en un worktree en F:;
el fork, los outputs y los archivos del worktree se mantuvieron en esa ruta,
sin modificar el checkout principal en D:.

Para una futura sesión de PowerShell del proyecto se pueden mantener caché,
salidas y temporales en D: sin cambiar variables globales:

```powershell
$project = 'D:\project-flex-rabbit'
$env:CARGO_HOME = Join-Path $project '.cargo-home'
$env:CARGO_TARGET_DIR = Join-Path $project 'target'
$env:RUSTUP_TOOLCHAIN = '1.99.1-x86_64-pc-windows-msvc'
$env:CARGO_BUILD_TARGET = 'x86_64-pc-windows-msvc'
$env:TEMP = Join-Path $project '.tmp'
$env:TMP = $env:TEMP
New-Item -ItemType Directory -Force -Path $env:TEMP | Out-Null
```

Estos comandos no se han aplicado al entorno global ni instalan paquetes.
`RUSTUP_HOME` permanecería en F: y los ejecutables existentes deben seguir
disponibles en `PATH`. La versión explícita de la toolchain corresponde a la
instalada en este equipo. Cambiar `CARGO_HOME` también cambia la ubicación
desde la que Cargo lee su configuración y caché; no se copian credenciales
ni se descargan dependencias como parte de esta fase.

## Entorno aplicado al arnés de TASK-026

Las pruebas del fork y `friction-harness` se ejecutaron con
`cargo +1.99.1-x86_64-pc-windows-msvc`, manteniendo variables solo del proceso:
`CARGO_HOME=D:\project-flex-rabbit\.cargo-home`,
`CARGO_TARGET_DIR=D:\project-flex-rabbit\target` y
`TEMP/TMP=D:\project-flex-rabbit\scratch`. La comprobación f64 usa
`D:\project-flex-rabbit\target-f64-check`. No se cambiaron la toolchain
predeterminada ni variables globales.

Después de fallos offline por dependencias ausentes, se descargaron los
paquetes y el commit Git de `puffin_egui` requeridos por la resolución del
workspace en la caché de D:. Las verificaciones finales pasan con
`--offline --locked`; los comandos, lockfile y resultados constan en
`docs\dependencias.md`. Esto no instala una nueva toolchain ni valida la
pila propuesta de renderizado y herramientas.
