# flex-scene

Formato declarativo de escena (AG-20). Un archivo `*.scene.json` describe el
mundo, el suelo, las cajas y las uniones, y se convierte de forma explícita
en `flex_physics::Scenario` y `Articulation`. La física conserva la
autoridad: el crate solo lee, valida y construye; no abre archivos por su
cuenta, no recarga en caliente y no requiere GPU.

- Esquema publicado: [`schemas/scene.schema.json`](../../schemas/scene.schema.json)
  (JSON Schema 2020-12, también disponible como `flex_scene::SCHEMA`).
- Ejemplos: [`default.scene.json`](../../schemas/examples/default.scene.json)
  y [`two-link-chain.scene.json`](../../schemas/examples/two-link-chain.scene.json).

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

Pendiente (fuera de este crate): publicar el esquema en el catálogo MCP o
añadir una herramienta de carga en `crates/agent`, una opción `--scene` en
la aplicación y la recarga de AG-21.
