# flex-scene

Formato declarativo de escena (AG-20). Un archivo `*.scene.json` describe el
mundo, el suelo, las cajas y las uniones, y se convierte de forma explícita
en `flex_physics::Scenario` y `Articulation`. La física conserva la
autoridad: el crate solo lee, valida y construye; no abre archivos por su
cuenta, no recarga en caliente y no requiere GPU.

- Esquema publicado: [`schemas/scene.schema.json`](../../schemas/scene.schema.json)
  (JSON Schema 2020-12, también disponible como `flex_scene::SCHEMA`).
- Galería incorporada: `flex_scene::EXAMPLES`, con id, etiqueta, descripción y
  JSON fuente en [`schemas/examples`](../../schemas/examples). La aplicación
  la expone en el inspector F1, mediante **Declarative scenes → Load example**.
  La aplicación también acepta `--scene PATH` y `--watch-scene` (AG-21);
  el crate conserva su contrato sin I/O ni watcher.

## Ejemplos visuales

| Archivo | Qué observar |
|---|---|
| `default.scene.json` | Una caja, referencia de caída y reposo. |
| `stack.scene.json` | Ocho cajas, contactos y reposo; overlays colliders/sleeping. |
| `bounce.scene.json` | Restitución 0, 0.5 y 0.9 de izquierda a derecha; CCD activo. |
| `friction.scene.json` | Izquierda rugosa, derecha sin fricción, ambas a 2 m/s; overlay velocities. |
| `two-link-chain.scene.json` | Dos bisagras con anclajes reales; overlay joints. |
| `box-rain.scene.json` | 48 cajas, carga comparativa de contactos/solver, dentro del límite live de 64. |

Los ejemplos no cambian el arranque. La carga se valida y construye antes
de sustituir el mundo, fuera del render y los pasos físicos; conserva pausa
y renueva los IDs del inspector. R/**Restart example** reconstruye el JSON
completo, incluso tras añadir cajas o editar parámetros. Record/Save y
Reset to draft conservan el formato anterior de configuración de una caja;
no exportan estos mundos y sustituyen su base de reinicio. `sim_reset` live
usa la reconstrucción de la física, no el selector.

El suelo sin fricción/restitución evita aplicar el mismo coeficiente a todas
las cajas de las comparaciones. Rapier combina ambos materiales mediante
promedio: los valores indicados son los de cada caja, no el coeficiente
efectivo de contacto. La caja sin fricción sale de cámara: reinicia para
repetir la comparación. No hay aleatoriedad ni autoencuadre;
los JSON de la galería se incorporan al compilar. La recarga opcional de
archivos externos no modifica la galería incorporada.

### Carga y recarga en la aplicación (AG-21)

`cargo +1.99.1-x86_64-pc-windows-msvc run --locked -- --scene PATH --watch-scene --tools`
carga la ruta explícita y observa su contenido cada 250 ms con debounce de
250 ms. Sin `--watch-scene` solo se carga al arrancar. La aplicación limita
las escenas a 64 cajas, mantiene la pausa y conserva el último mundo válido
ante errores; R reconstruye el último documento válido en memoria.
Los informes JSON de stderr y los avisos del inspector contienen `file`,
`errors[].code`, `errors[].path` y `errors[].message`. Además de los códigos
del crate, `io_error` indica fallo de lectura con el puntero raíz `""`;
`limit_exceeded` en `/bodies` indica el límite del host o IDs agotados.
No se repite un rechazo sin cambios de contenido; la siguiente carga válida
limpia el informe. No hay dependencia nueva ni garantía de latencia en disco
lento: el sondeo es síncrono y lee como máximo 1 MiB más un byte.

Validación del 2026-11-29, sobre la implementación AG-21 y la base
`51584efe9aa1a972d86ddf10c1f14d4dcdb4feb5`, toolchain
`+1.99.1-x86_64-pc-windows-msvc` y fork parcheado indicado arriba:

```powershell
cargo +1.99.1-x86_64-pc-windows-msvc test --locked
cargo +1.99.1-x86_64-pc-windows-msvc clippy --locked --all-targets -- -D warnings
cargo +1.99.1-x86_64-pc-windows-msvc test --locked --test live_capture scene_file_startup_and_paused_hot_reload_are_transactional -- --ignored --nocapture
```

31 pruebas unitarias de la aplicación pasan, incluidas cuatro nuevas sin GPU:
argumentos opt-in, debounce/recuperación/errores únicos, lectura acotada y
sustitución transaccional con reinicio de geometría/uniones y pausa.
La regresión live Vulkan pasa: carga inicial de dos cajas, recarga a tres
en pausa, versión inválida rechazada una vez con `/version` sin cambiar el
estado, recuperación a cuatro cajas y cero pasos tras las recargas pausadas.
Una segunda ejecución sin watcher conserva cuatro cajas aunque el archivo
pase a cinco. Ambos procesos se cierran al finalizar. Clippy no informa
warnings. No se midió rendimiento GPU ni latencia máxima de recarga.

### Medidas headless — 2026-11-29

Base `3a74aa6335edf34ebc8e6f217d6c4d788d647335` más cambios de galería.
Toolchain `+1.99.1-x86_64-pc-windows-msvc`, Rapier `3406750a…` y
`friction-harness/solver-final.patch`. Comando:

```powershell
cargo +1.99.1-x86_64-pc-windows-msvc test --locked --manifest-path crates\scene\Cargo.toml gallery_examples -- --nocapture
```

Máximos sobre 600 pasos de 1/60 s, muestreados después de cada paso:

| Ejemplo | Solape con suelo (mm, AABB) | Velocidad lineal (m/s) |
|---|---:|---:|
| default | 0.042886 | 5.395512 |
| stack | 0.342071 | 1.144501 |
| bounce | 52.557051 | 8.338535 |
| friction | 0.016898 | 2.000000 |
| two-link-chain | 0 | 5.730654 |
| box-rain | 0.718206 | 6.703518 |

Deriva Z máxima 0 m y ningún fallo en los seis ejemplos. **El rebote es una
demostración visual, no una prueba de precisión de contacto**: su solape
transitorio de 52.56 mm, incluso con CCD, supera el límite de 5 mm de
TEST-004. La regresión admite 60 mm solo para ese ejemplo; los demás
exigen ≤5 mm, todos ≤1 mm en Z y ≤50 m/s. No se midió coste GPU,
rendimiento comparativo ni estabilidad prolongada. F2 permite obtener
medidas CPU en el equipo real; no se infiere rendimiento del número de cajas.

## Formato v1

```json
{
  "format": "flex-scene",
  "version": 1,
  "name": "ejemplo",
  "world": { "gravity": [0, -9.81, 0], "solver_iterations": 8 },
  "floor": { "half_extents": [20, 0.5, 2], "friction": 0.8, "restitution": 0 },
  "bodies": [{ "id": "caja", "shape": { "type": "box", "half_extents": [0.5, 0.5, 0.5] } }],
  "joints": []
}
```

- `format` y `version` son obligatorios y se comprueban antes que el resto:
  un archivo de otra versión devuelve `unsupported_version` aunque tenga
  campos nuevos. No se admiten campos desconocidos.
- Los campos omitidos toman los valores por defecto de `flex-physics`
  (`Scenario::default()`, `BoxSpec::default()`, `AxisLocks::default()`). Si
  se omite `bodies`, la escena no tiene cajas; a diferencia de `sim_create`,
  no se añade una caja implícita.
- Cuerpos: solo cajas (`shape.type = "box"`). `id` es obligatorio, cumple
  `^[a-z][a-z0-9_-]{0,63}$` y no puede ser `world`. La caja `i` del array
  se convierte en `BoxId::from_index(i)`; `Scene::box_id` resuelve la
  correspondencia. La componente Z de `linear_velocity` debe ser 0.
- `locks` es opcional. Si se omite, la caja usa los bloqueos por defecto de
  la física (traslación Z, rotación X/Y) y no se añade a `box_locks`; si se
  indica, sus campos omitidos también toman esos valores.
- Uniones: `revolute` (exige `axis1` y `axis2`, longitud ≥ 1e-6) y
  `spherical` (sin ejes). `body1`/`body2` son ids de cuerpo o `world`, el
  marco fijo en el origen; deben ser distintos. `id` es opcional y comparte
  espacio de nombres con los cuerpos. `contacts_enabled` vale `true` por
  defecto. Se insertan en el orden del archivo.
- No hay paso de tiempo, mallas, materiales ni extensiones en v1.

### Limitación de bloqueos y uniones

La física documenta que las uniones entre cajas con el bloqueo Z por
defecto divergen (medido hasta 1.466 m y 345 m/s). El formato no lo
rechaza para conservar los valores por defecto de la física, pero una cadena
estable debe desbloquear la traslación Z y bloquear solo la rotación X/Y,
como hace `two-link-chain.scene.json`. La prueba del crate solo comprueba 60
pasos sin fallo en ese ejemplo; la estabilidad medida de la cadena está en
`crates/physics/tests/joints.rs`.

## Errores y límites

`flex_scene::parse` devuelve `Scene` o una lista de `SceneError` con
`code`, `path` (JSON Pointer) y `message` (en inglés, para máquinas).

| Código | Significado |
|---|---|
| `too_large` | Más de 1 MiB. |
| `invalid_json` | JSON mal formado, tipo incorrecto o campo desconocido; se informa solo, con línea y columna. |
| `unsupported_format`, `unsupported_version` | Cabecera distinta de `flex-scene` v1. |
| `invalid_value` | Valor fuera de rango, no finito o no representable en f32, o campo obligatorio ausente. |
| `invalid_id`, `reserved_id`, `duplicate_id` | Identificador inválido, `world` o repetido. |
| `unknown_body`, `self_joint` | Referencia a un cuerpo inexistente o unión de un cuerpo consigo mismo. |
| `limit_exceeded` | Más de 1000 cuerpos o 1000 uniones; se informa solo. |
| `physics_rejected` | `Scene::build` falló al crear la simulación. |

Los errores semánticos se acumulan (hasta 100) en orden de documento. El
esquema y el parser coinciden en estructura y rangos; los ids duplicados,
las referencias desconocidas, las uniones a sí mismas y el desbordamiento de
f32 solo los detecta el parser.

## Uso

```powershell
cargo +1.99.1-x86_64-pc-windows-msvc run --quiet --locked --manifest-path crates\scene\Cargo.toml -- validate schemas\examples\two-link-chain.scene.json
cargo +1.99.1-x86_64-pc-windows-msvc test --locked --manifest-path crates\scene\Cargo.toml
```

`validate` imprime `{"valid":true,"name":...,"bodies":n,"joints":m}` (salida
0) o `{"valid":false,"errors":[...]}` (salida 1); un error de uso o de
lectura sale con 2. Las pruebas validan los ejemplos con el esquema
(`jsonschema` fijado como dependencia de desarrollo) y el parser.

El esquema y los ejemplos se publican como recursos MCP
(`flex://schemas/scene`, `flex://scenes/examples/{id}`) y `sim_load_scene`
carga escenas headless en `crates/agent`. La aplicación admite `--scene PATH`
y `--watch-scene` opt-in, con sustitución transaccional documentada arriba.
Pendiente: carga live por MCP; la galería del inspector es finita y explícita.
