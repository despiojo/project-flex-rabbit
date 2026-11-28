# project-flex-rabbit

Motor de juego propio en Rust, para Windows primero, con mundo y físicas 3D
y cámara lateral. El objetivo es explorar una animación procedural elástica
y reactiva.

El proyecto está en sus primeras fases. El plan y las decisiones técnicas
están en [`plan`](plan/architecture-engine-foundation-1.md) y
[`docs`](docs/). El renderizador y la integración del motor siguen en
desarrollo; el ragdoll activo es una propuesta para evaluar, no un requisito.

## Física

El arnés independiente de `friction-harness` prueba una corrección local
para Rapier 0.36.1 con movimientos restringidos a un plano. El fork no se
incluye en este repositorio: se prepara a partir del tag upstream y el parche
registrado aquí.

Desde PowerShell, con Git y la toolchain de Rust MSVC disponibles:

```powershell
git clone --branch v0.36.1 --depth 1 https://github.com/dimforge/rapier.git third_party\rapier
$base = git -C third_party\rapier rev-parse HEAD
if ($base -ne '3406750a38286a0d3c7d0f4be2f9d53153e81d90') { throw 'El tag Rapier no coincide con la base validada.' }
git -C third_party\rapier apply ..\..\friction-harness\solver-final.patch
cargo +1.99.1-x86_64-pc-windows-msvc test --locked --manifest-path friction-harness\Cargo.toml -- --nocapture --test-threads=1
```

GitHub Actions ([`ci.yml`](.github/workflows/ci.yml)) repite estos pasos
en `windows-latest` en cada push a `main` y en cada PR, y guarda la salida
de las pruebas como artefacto. Al publicar un tag `v*`, crea una release con
el parche, la salida de las pruebas y la licencia de Rapier.

La procedencia, los resultados y las limitaciones se detallan en
[`docs/dependencias.md`](docs/dependencias.md). La corrección no se ha
publicado en Rapier upstream.

## Código de terceros

El parche modifica código de [Rapier](https://github.com/dimforge/rapier),
distribuido bajo Apache License 2.0. Su licencia se conserva en
[`third_party/licenses/rapier-LICENSE`](third_party/licenses/rapier-LICENSE).
