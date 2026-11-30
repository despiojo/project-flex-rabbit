---
name: flex-scene-authoring
description: Crear y validar escenas declarativas flex-scene v1 y simularlas sin GPU. Usar al diseñar escenas de cajas o uniones y comprobar sus límites físicos.
---

# Autoría de escenas

## 1. Crear la escena

Prepara el fork y la toolchain con `motor-flex`. Usa
`schemas\scene.schema.json` y `crates\scene\README.md` como referencia;
parte de un ejemplo en `schemas\examples` sin sobrescribirlo. Por ejemplo,
crea `schemas\examples\autorada.scene.json` si no existe:

```json
{
  "format": "flex-scene",
  "version": 1,
  "name": "autorada",
  "bodies": [{ "id": "caja", "center": [0, 2, 0] }]
}
```

- Solo `format` y `version` son obligatorios; sin `bodies` no hay cajas.
  Los campos omitidos toman los valores de la física. `seed` es una etiqueta,
  no genera aleatoriedad.
- Los cuerpos dinámicos pueden ser cajas o mallas convexas; también hay
  plataformas y mallas estáticas. Los identificadores declarados son únicos;
  `world` está reservado. La velocidad lineal inicial en Z debe ser cero.
  El formato v1 no permite fijar el paso de tiempo ni incluir extensiones.
- Las uniones `revolute` requieren dos ejes locales de longitud al menos
  1e-6; las `spherical` no aceptan ejes. Referencia cuerpos existentes o
  `world`, nunca el mismo cuerpo dos veces. Máximo: 1 MiB, 1000 cuerpos y
  1000 uniones. El parser también comprueba referencias, duplicados y f32.
- Las uniones entre cajas con el bloqueo de traslación Z predeterminado han
  divergido. `two-link-chain.scene.json` desbloquea esa traslación y bloquea
  las rotaciones X/Y; úsalo como ejemplo, no como garantía general.

## 2. Validar y simular

Desde la raíz, valida el ejemplo; sustituye la ruta por la escena propia:

```powershell
cargo +1.99.1-x86_64-pc-windows-msvc run --quiet --locked --manifest-path crates\scene\Cargo.toml -- validate schemas\examples\autorada.scene.json
```

La salida JSON indica `valid`, o errores con código y JSON Pointer. Los
códigos de salida son 0 si es válida, 1 si no lo es y 2 por uso o lectura.
Validar no construye ni avanza la física.

Para simular **ese archivo** sin GPU, crea la prueba
`crates\scene\tests\escena_autorada.rs` si no existe; ajusta la ruta al
archivo propio. Si el nombre ya existe, elige otro y cambia también el
argumento `--test` del comando:

```rust
#[test]
fn escena_headless() {
    let bytes = include_bytes!("..\\..\\..\\schemas\\examples\\autorada.scene.json");
    let scene = flex_scene::parse(bytes).expect("escena invalida");
    let mut sim = scene.build().expect("construccion rechazada");
    let (mut overlap, mut abs_z, mut speed) = (0.0_f32, 0.0_f32, 0.0_f32);
    for _ in 0..600 {
        sim.advance_steps(1).expect("paso rechazado");
        assert!(sim.diagnostics().fault.is_none(), "fallo de simulacion");
        for id in sim.box_ids() {
            let state = sim.box_state(id).expect("caja ausente");
            assert!(state.bottom_y.is_finite());
            assert!(state.pose.translation.iter().all(|v| v.is_finite()));
            assert!(state.linear_velocity.iter().all(|v| v.is_finite()));
            let v = state.linear_velocity.iter().map(|x| x * x).sum::<f32>().sqrt();
            assert!(v.is_finite());
            overlap = overlap.max(-state.bottom_y);
            abs_z = abs_z.max(state.pose.translation[2].abs());
            speed = speed.max(v);
        }
    }
    println!("overlap_m={overlap} abs_z_m={abs_z} speed_mps={speed}");
}
```

```powershell
cargo +1.99.1-x86_64-pc-windows-msvc test --locked --manifest-path crates\scene\Cargo.toml --test escena_autorada escena_headless -- --nocapture
```

Son 600 pasos de 1/60 s. El solape usa el mínimo Y de la AABB respecto al
plano Y=0: no mide contactos y puede sobreestimar fuera de la huella del
suelo. `abs_z` es la posición absoluta, no el desplazamiento desde el inicio.
Define y comprueba umbrales apropiados antes de afirmar estabilidad; registra
resultados y límites con `flex-experiment-results`.

El MCP headless acepta el documento mediante `sim_load_scene` con
`{"scene": documento}` o un ejemplo incorporado mediante `{"example": id}`.
No acepta rutas ni lee archivos arbitrarios. `sim_create` no es un cargador
equivalente; `sim_reset` reconstruye las uniones de la escena cargada.
La aplicación acepta `--scene PATH` y, opcionalmente, `--watch-scene` para
recarga transaccional. La galería solo incluye ejemplos registrados
explícitamente: añadir un JSON no lo incorpora automáticamente.

## Modelos de Blender

- Exporta glTF 2.0 `.glb` (+Y Up, *Apply Modifiers*, sin Draco) en un
  subdirectorio del archivo de escena; referencia con `"model":
  "models/x.glb"` y `"object": "NombreEnBlender"`.
- Cuerpos `"shape": {"type": "mesh", ...}`: origen del objeto en su centro;
  colisionan con la envolvente convexa. Geometría cóncava en `meshes`.
- Usa sólidos cerrados: la cámara lateral no ve caras abiertas extruidas en Z.
- Genera el recurso sin interfaz (el CLI MCP de Blender puede agotar el
  tiempo):
  `& "C:\Program Files\Blender Foundation\Blender 5.3\blender.exe" --background --factory-startup --python script.py -- <dir>`.
  Ejemplo: `schemas\examples\models\blender-demo.py`.
- Valida con `flex-scene validate` (resuelve modelos) o `--scene`;
  `sim_load_scene`, MCP y galería rechazan modelos (`model_unavailable`),
  así que para headless usa `positions`/`triangles` en línea.
