# Dependencias y política de actualización

Registro consultado el 28 de noviembre de 2026. El manifiesto y lockfile de la
raíz fijan la resolución de la aplicación; los crates y experimentos
autónomos tienen sus propios lockfiles. Rapier se consume desde el fork local
preparado con el parche versionado, no desde crates.io.

## Versiones y compatibilidad

| Dependencia | Versión | Estado | Rust mínimo declarado |
|---|---|---|---|
| `rapier3d` | `0.36.1` | Fork local corregido integrado por ruta. | 1.86, edición 2024. |
| `wgpu` | `30.0.2` | Renderer Vulkan integrado; DX12 no habilitado ni evaluado como fallback. | 1.87. |
| `winit` | `0.30.13` | Integrado en la ventana Windows. | 1.70. |
| `egui`, `egui-wgpu`, `egui-winit` | `0.37.0` | Integrados; interfaz desactivada por defecto. | 1.95 en los tres paquetes. |
| `parry3d` | `0.31.1` | Requisito `^0.31.1`; resolución fijada por cada lockfile. | MSRV transitivo no validado. |
| Tipos matemáticos | `glam 0.30.9` en renderer | La frontera con física usa arrays 3D y cuaterniones XYZW. | MSRV transitivo no validado. |
| `serde`, `serde_json` en `crates/scene` | `=1.0.229`, `=1.0.154` | Parser del formato de escena. | MSRV transitivo no validado. |
| `jsonschema` (desarrollo, `crates/scene`) | `=0.63.2`, sin features predeterminadas | Solo pruebas: valida ejemplos y casos inválidos contra el esquema publicado; sin resolución HTTP ni de archivos. | 1.85. |
| `serde`, `serde_json` en `crates/model` | `=1.0.229`, `=1.0.154` | Importador glTF 2.0 (Blender) `flex-model`, usado por `crates/scene` y la aplicación; base64 propio. | MSRV transitivo no validado. |
| `image` en `crates/model` | `=0.25.9`, sin features predeterminadas; `png`, `jpeg` | Decodificación PNG/JPEG glTF con validación de dimensiones y formato; evita implementar decodificadores propios. Licencia MIT o Apache-2.0. | 1.85. |
| `wasmi` en `crates/plugin-wasm` | `=2.0.4`, sin features predeterminadas; `std`, `validate`, `stable`, `auto-dispatch` | Intérprete del sandbox WASM de plugins (AG-31, [ADR 0007](adr/0007-plugins-wasm.md)); la aplicación y `flex-mcp` (`crates/agent`) lo enlazan y solo lo usan con `--plugin-wasm`. Licencia MIT/Apache-2.0. | 1.86. |
| `wat` (desarrollo, `crates/plugin-wasm` y raíz) | `=1.263.0` | Solo pruebas: compila los módulos WAT adversariales y comprueba que los `.wasm` de `schemas\examples\plugins` coinciden con su fuente. | 1.88. |

`crates/plugin-api` no añade dependencias externas: solo `flex-physics` por
ruta; su lockfile parte del de `crates/physics` y fija la misma resolución.

`crates/plugin-wasm` añade `wasmi`, que arrastra `wasmi_core`, `wasmi_ir`,
`wasmi_collections`, `wasmparser 0.228.0` (con `indexmap` y `bitflags`),
`spin` y `libm`; `wat` añade en desarrollo `wast`, `wasmparser 0.263.0`,
`wasm-encoder`, `bumpalo`, `memchr` y `unicode-width`.
La resolución exacta está en `crates/plugin-wasm/Cargo.lock`; `crates/agent/Cargo.lock`
fija las mismas versiones de `wasmi` y sus dependencias.

`jsonschema` activa `float_roundtrip` en `serde_json` dentro de las pruebas.
El parser lee los números como f64 y los reduce a f32 para que su resultado
no dependa de esa unificación de features.

Los metadatos de `egui-wgpu 0.37.0` requieren `wgpu ^30.0`, y los de
`egui-winit 0.37.0` requieren `winit ^0.30.13`. Esto hace compatibles las
versiones a nivel de restricciones declaradas. El build y las pruebas de
integración se han ejecutado con MSVC 1.99.1 en el equipo registrado.

El perfil candidato sin egui tiene un mínimo declarado de al menos Rust
1.87; el perfil completo con egui exige al menos 1.95. Las dependencias
transitivas resueltas pueden elevar esos límites. El objetivo acordado es
`x86_64-pc-windows-msvc`; la toolchain local 1.99.1 lo soporta.

## Features

La tabla conserva las features predeterminadas y las consideraciones de la
evaluación inicial. La configuración implementada se resume después de ella.

| Dependencia | Features predeterminadas de la versión indicada | Consideración inicial |
|---|---|---|
| `rapier3d` | `dim3`, `f32`, `std`; `std` activa `alloc`. | Base mínima propuesta: los valores predeterminados. `enhanced-determinism`, `parallel`, `simd8`, `serde-serialize`, `debug-render` y `fem` no están activadas por defecto. |
| `wgpu` | `std`, `parking_lot`, `dx12`, `metal`, `gles`, `vulkan`, `wgsl`, `webgpu`. | Evaluar un perfil Windows con `std`, `vulkan`, `wgsl` y `dx12`; compilar DX12 no habilita por sí solo un fallback. |
| `winit` | `rwh_06`, `x11`, `wayland`, `wayland-dlopen`, `wayland-csd-adwaita`. | Evaluar `rwh_06` como mínimo para Windows. |
| `egui` | Ninguna. | Evaluar `default_fonts` para texto en la interfaz. |
| `egui-wgpu` | `fragile-send-sync-non-atomic-wasm`, `macos-window-resize-jitter-fix`, `wgpu/default`, `wgpu/webgl`. | Sus valores por defecto pueden reactivar features de wgpu; revisar la unión de features de Cargo. |
| `egui-winit` | `clipboard`, `links`, `wayland`, `winit/default`, `x11`. | Revisar si portapapeles, enlaces y valores por defecto de winit son necesarios. |

La aplicación usa `wgpu` con `std`, `parking_lot`, `vulkan` y `wgsl`, y
`winit` con `rwh_06`, sin features predeterminadas. Las herramientas usan
`default_fonts` y desactivan los valores predeterminados de sus integraciones.
`flex-model` activa solo `png` y `jpeg` en `image`; sus dependencias
transitivas quedan fijadas en cada lockfile consumidor.
Los perfiles exactos están en los manifiestos y lockfiles. Las features de Cargo se unifican entre
dependientes: desactivar valores por defecto en una dependencia directa no
garantiza que otra no vuelva a activarlos.

Rapier documenta determinismo local con iguales condiciones iniciales, orden
de creación, versión del solver, compilador y máquina. El determinismo entre
plataformas requiere condiciones adicionales y `enhanced-determinism`, que
es incompatible con `simd8`; no se promete determinismo entre plataformas.
El reset y las pruebas reproducibles del proyecto deben verificarse
explícitamente incluso con la configuración predeterminada.

## Base y procedencia del fork

La versión de referencia acordada es el crate `rapier3d = 0.36.1` de
crates.io. Los manifiestos consumen el fork por ruta y los lockfiles fijan
las dependencias resueltas; la ruta mutable no queda fijada por Cargo y debe
verificarse contra el commit y el parche documentados aquí.

La base seleccionada para el fork local es el tag `v0.36.1`, commit
`3406750a38286a0d3c7d0f4be2f9d53153e81d90`, en
`D:\project-flex-rabbit\third_party\rapier`. No hay remoto configurado ni
commits locales. La comprobación de procedencia produjo estas evidencias:

- El [tag público `v0.36.1`](https://github.com/dimforge/rapier/tree/v0.36.1) apunta a
  `3406750a38286a0d3c7d0f4be2f9d53153e81d90`.
- El `.cargo_vcs_info.json` del crate publicado señala
  `475caa3ff4646fd9a796b67d14116256f4962bc7` y `dirty: true`.
- La [comparación pública de esos commits](https://github.com/dimforge/rapier/compare/3406750a38286a0d3c7d0f4be2f9d53153e81d90...475caa3ff4646fd9a796b67d14116256f4962bc7)
  muestra dos commits posteriores al tag, con cambios en integraciones Bevy
  y ejemplos; esto no demuestra que el contenido publicado coincida con el
  tag, porque el paquete declara un árbol de trabajo modificado.
- Una comparación en memoria verificó el SHA-256 del crate publicado
  (`033e2edc815d61ab97bd74ed5d1cbea5ebe575218774a7cfedbd3551f0033317`) y
  encontró idénticos los 321 archivos de `src`, pruebas y ejemplos incluidos
  en ambos. El README también coincide, y `Cargo.toml.orig` coincide tras el
  ajuste de la ruta de `src/lib.rs` para el empaquetado.
- `cargo metadata --offline --no-deps` mostró equivalencia semántica entre el
  manifiesto normalizado y el del tag: features, 22 declaraciones de
  dependencias y 83 targets. El manifiesto normalizado expande valores
  heredados y enumera los targets; no es una comparación byte a byte.
- El `Cargo.lock` empaquetado contiene 87 paquetes. El workspace del tag no
  versiona el suyo y añade un patch Git para `puffin_egui`; por tanto, no se
  ha demostrado una resolución idéntica. El lock empaquetado tampoco fija las
  dependencias de una aplicación consumidora. El hash coincide con crates.io,
  lo que comprueba integridad frente al registro, no procedencia independiente.

La revisión respalda usar el tag como base del código, pero no garantiza builds
idénticos al paquete publicado ni acredita que el árbol publicado estuviese
limpio. Las dependencias efectivas se registrarán con el lockfile del consumidor.

## Corrección local del solver y validación de TASK-026

El PR #1048 se revisó, pero no se adoptó su fallback diagonal: puede oscilar
en matrices singulares acopladas y no resuelve por sí solo el término lineal
cruzado ni los umbrales absolutos. El parche local modifica únicamente:

- `src\dynamics\solver\contact_constraint\contact_constraint_element.rs`.
- `src\dynamics\solver\contact_constraint\contact_with_coulomb_friction.rs`.
- `src\dynamics\solver\contact_constraint\contact_with_twist_friction.rs`.

Se normaliza la matriz tangencial por su escala y se compara el determinante
con `1e-6 * lambda_max^2`. La pseudoinversa descarta la dirección casi nula
en lugar de resolver filas acopladas por separado. Los constructores incluyen
`t0 dot ((im1 + im2) * t1)` en el término cruzado, también con masas restringidas.
Se proyectan los impulsos previos al rango alcanzable para que el núcleo no
consuma el límite de fricción.

La prueba XYZ detectó otro defecto del primer parche: la proyección radial
de `K^-1 rhs` no minimiza la energía para una matriz anisótropa. En cuerpos
con traslaciones bloqueadas se resuelve `(K + alpha I) lambda = rhs` bajo
`|lambda| <= mu * impulso_normal`. Solo los casos de rango completo que
exceden el límite requieren 16 iteraciones de bisección; los de rango uno
se limitan directamente. Los cuerpos sin bloqueos conservan la proyección
anterior. El coste de esta ruta aún debe medirse en escenas representativas
durante TASK-012; las pruebas del arnés no son un benchmark del motor.

El parche congelado está en `friction-harness\solver-final.patch`; su SHA-256
antes y después de la validación es
`9D477464B43008C0718DC8C0A19298492425CAE2C050151333568707DD921CF4`.
El SHA-256 de `friction-harness\Cargo.lock` es
`B0E48AD5C2A6E8108FE459B25E6F30C6AABC5543351EACDA291E6A3E21D47BF8`.
El HEAD del fork permanece en el commit base y no tiene remotos ni commits
adicionales. La corrección sigue sin integrar ni publicar upstream.

Mediciones finales, 180 pasos a 60 Hz, masa 1 kg salvo donde se indica:

| Caso | Simplified | Coulomb | Control sin fricción |
|---|---|---|---|
| TEST-003-F: desplazamiento X | 0.91106135 m | 0.91110516 m | 8.999934 m; vx=3 m/s. |
| TEST-004-F: máximo desplazamiento en rampa 15° | 0.00014755265 m | 0.00014755265 m | 11.4414425 m cuesta abajo. |
| Masa 0.01 kg: desplazamiento X | 0.91106147 m | 0.91110504 m | 8.999934 m; vx=3 m/s. |
| Normal inclinada 20° sobre X: desplazamiento X | 0.8557464 m | 0.855793 m | 8.999934 m; vx=3 m/s. |
| Normal XYZ: desplazamiento planar cuesta abajo | 1.5315697 m | 1.5316012 m | 17.898842 m; velocidad=8.924348 m/s. |
| Sin bloqueos: desplazamiento X | 0.911073 m | 0.973407 m | 8.999934 m; vx=3 m/s. |

Los seis casos por modelo terminan con velocidad en la dirección medida de
magnitud menor que `1e-6 m/s`. El arnés verifica estado finito, ausencia de
cuarentena y deriva Z no superior a `1e-5 m` con bloqueos. Las referencias
sin bloqueos permanecen dentro de `0.02 m` de upstream.

Resultados: 12/12 regresiones del arnés y 87/87 unitarias de `rapier3d`;
7/7 unitarias tangenciales con `simd8` y 7/7 con `rapier3d-f64`.
Las salidas están en `friction-harness\corrected-both-models.txt`,
`unit-default.txt`, `unit-simd8.txt` y `unit-f64.txt`. Las medidas del baseline
y del primer parche se conservan en el mismo directorio. No son validación
de las futuras escenas del motor, deformables o todas las configuraciones.

Reproducción desde `D:\project-flex-rabbit`:

```powershell
$env:CARGO_HOME = 'D:\project-flex-rabbit\.cargo-home'
$env:CARGO_TARGET_DIR = 'D:\project-flex-rabbit\target'
$env:TEMP = 'D:\project-flex-rabbit\scratch'
$env:TMP = $env:TEMP
cargo +1.99.1-x86_64-pc-windows-msvc test --offline --locked --manifest-path friction-harness\Cargo.toml -- --nocapture --test-threads=1
cargo +1.99.1-x86_64-pc-windows-msvc test --offline --locked --manifest-path third_party\rapier\Cargo.toml -p rapier3d --lib
cargo +1.99.1-x86_64-pc-windows-msvc test --offline --locked --manifest-path third_party\rapier\Cargo.toml -p rapier3d --lib --features simd8 tangent_
$env:CARGO_TARGET_DIR = 'D:\project-flex-rabbit\target-f64-check'
cargo +1.99.1-x86_64-pc-windows-msvc test --offline --locked --manifest-path third_party\rapier\Cargo.toml -p rapier3d-f64 --lib tangent_
```

Para repetir offline deben existir las dependencias resueltas en la caché
de D:. El workspace upstream genera un `Cargo.lock` ignorado y declara un
patch Git de `puffin_egui` que Cargo advierte que no se utiliza en estas
pruebas. Se recuperó previamente al fallar la resolución offline; no se
eliminó ni se cambió la configuración upstream para ocultar la advertencia.

## Política de cambios y revisión upstream

1. Registrar versión, fuente, checksum o commit base, fecha, features y
   diferencias locales. Mantener el código y los artefactos en D: cuando sea
   viable y documentar excepciones.
2. Corregir en el solver del fork la pérdida de fricción del
   [issue #1047](https://github.com/dimforge/rapier/issues/1047), según la
   decisión acordada. Revisar el enfoque del
   [PR #1048](https://github.com/dimforge/rapier/pull/1048) antes de adaptarlo;
   no asumir que se fusionará ni copiarlo sin revisión. Si upstream integra una
   corrección equivalente, comparar y validar esa versión antes de decidir si
   se descarta el parche local. El arreglo debe incluir una regresión y superar
   TEST-003-F y TEST-004-F en el fork antes de desbloquear TASK-009.
3. Antes de integrar cada cambio upstream, revisar commits, changelog, API,
   dependencias, licencias, riesgo y compatibilidad con los parches locales.
   Registrar qué se acepta o rechaza, por qué y cómo revertirlo.
4. Validar compilación y pruebas pertinentes, incluidos TEST-003, TEST-004 y
   reset/pause/single-step cuando existan. No integrar automáticamente una
   actualización ni considerar una regresión fallida como aceptada.

Desde 0.36.0 cambiaron `PhysicsPipeline::step`, `EventHandler` y la estructura
de contactos; las instantáneas serializadas con versiones anteriores ya no se
cargan. La migración o descarte de esos datos debe decidirse explícitamente.

Fuentes: [metadatos de Rapier 0.36.1](https://crates.io/api/v1/crates/rapier3d/0.36.1),
[dependencias de Rapier](https://crates.io/api/v1/crates/rapier3d/0.36.1/dependencies),
[metadatos de wgpu 30.0.2](https://crates.io/api/v1/crates/wgpu/30.0.2),
[metadatos de winit 0.30.13](https://crates.io/api/v1/crates/winit/0.30.13),
[metadatos de egui 0.37.0](https://crates.io/api/v1/crates/egui/0.37.0),
[egui-wgpu](https://crates.io/api/v1/crates/egui-wgpu/0.37.0),
[egui-winit](https://crates.io/api/v1/crates/egui-winit/0.37.0),
[procedencia del crate](https://docs.rs/crate/rapier3d/0.36.1/source/.cargo_vcs_info.json),
[determinismo de Rapier](https://rapier.rs/docs/user_guides/rust/determinism/) y
[changelog de Rapier](https://github.com/dimforge/rapier/blob/master/CHANGELOG.md).
