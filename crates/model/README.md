# flex-model

> Validado el 2026-12-12: 12 pruebas unitarias (11 de diagnóstico) y 29 de
> integración ok, 1 ignorada; `clippy --all-targets -- -D warnings` sin avisos.
> La prueba Vulkan de TASK-038 y las medidas están en `crates\scene\README.md`.

Importa modelos exportados desde Blender como glTF 2.0 y conserva por separado
la geometría de triángulos para física y los atributos/materiales por primitiva
para render. Usa `serde`, `serde_json` e `image` con las features PNG y JPEG;
el decodificador base64 de las URI `data:` es propio.

## Exportar desde Blender

1. *File > Export > glTF 2.0 (.glb/.gltf)*.
2. *Format*: **glTF Binary (.glb)** (recomendado). También se aceptan
   *glTF Separate* (`.gltf` + `.bin`) y *glTF Embedded*.
3. *Transform > +Y Up* activado (valor por defecto).
4. *Mesh > Apply Modifiers* recomendado: los modificadores no aplicados no se
   exportan.
5. Escala de la escena: 1 unidad de Blender = 1 m.
6. Desactiva compresión Draco (*Compression*), que no está soportada.

glTF es Y arriba, dextrógiro y en metros, igual que el motor (Y arriba, Z hacia
la cámara). El exportador de Blender ya convierte de Z arriba a Y arriba, así
que **no se aplica ninguna conversión de ejes**.

## Qué se soporta

- Contenedor `.glb` (versión 2, chunks JSON y BIN) y `.gltf` JSON.
- Buffers en el chunk BIN, en URI `data:application/octet-stream;base64,` o
  `data:application/gltf-buffer;base64,`, o en ficheros externos relativos.
  Las URI externas se decodifican (`%XX`) y se rechazan rutas absolutas, letras
  de unidad, segmentos `..` y esquemas distintos de `data:` antes de leer nada.
- `POSITION` `FLOAT` `VEC3` (con `byteOffset`/`byteStride`) e índices `u8`,
  `u16` o `u32`; sin índices se usan secuenciales. Para render, `NORMAL`
  (`FLOAT` o `BYTE`/`SHORT` normalizados), `TEXCOORD_0` (`FLOAT` o
  `UNSIGNED_BYTE`/`UNSIGNED_SHORT` normalizados) y `TANGENT` (`FLOAT` o
  `BYTE`/`SHORT` normalizados) se conservan por primitiva, también con
  offsets y strides.
  Los normales ausentes se generan a partir de las caras y los tangentes se
  generan si hay UV0. Los normales usan la matriz normal inversa-transpuesta;
  las transformaciones también se aplican a tangentes. Un accessor sin
  `bufferView` para `POSITION` se interpreta como ceros.
- Primitivas de triángulos (modo 4) y conversión de *strips* (5) y *fans* (6).
- Jerarquía de nodos de la escena por defecto (`scene`, o la 0; sin `scenes`,
  todos los nodos raíz) con TRS o `matrix`; las transformaciones de mundo se
  hornean en las posiciones. Si el determinante es negativo (escala espejo) se
  invierte el orden de los triángulos para que sigan siendo antihorarios.
- Un `Mesh` por instancia de nodo con malla, en orden de recorrido en
  profundidad. La geometría física se fusiona como antes; `render_primitives`
  conserva por separado índices y asignaciones de material. El nombre es el
  del objeto de Blender (nodo), si no el de la malla glTF y si no `mesh<N>`
  (N = posición en `Model::meshes`).
- Factores glTF base-color, metallic, roughness y emissive con sus defaults,
  además de referencias de textura para base-color, metallic-roughness,
  normales, oclusión y emissive. Se decodifican imágenes PNG y JPEG desde
  archivos relativos, URI `data:` base64 o `bufferView` de GLB; el MIME de un
  `bufferView` es obligatorio. Una imagen declarada que falte, esté corrupta,
  tenga MIME incompatible o no sea PNG/JPEG produce un error explícito.
  Los samplers conservan wrap y filtros glTF, incluidos los modos con mipmaps.
  Los índices de textura y la selección UV0 se validan; se comparte la imagen
  decodificada entre primitivas y texturas que la referencian.
- Solo se acepta `alphaMode: "OPAQUE"`; `MASK` y `BLEND` devuelven un error
  explícito porque todavía no hay renderizado de transparencia.
- Cualquier `extensionsRequired` se rechaza explícitamente; las extensiones no
  requeridas se ignoran, incluidas las de materiales y transformación de UV.

## Límites

- Se ignoran colores de vértice, *skins*, animaciones, *morph targets* y
  cámaras. Una textura que solicite coordenadas distintas de UV0 se rechaza.
- Los tangentes generados acumulan derivadas por triángulo; no implementan
  MikkTSpace, así que un mapa normal horneado con ese estándar puede diferir.
- No se soportan Draco (`KHR_draco_mesh_compression`), meshopt
  (`EXT_meshopt_compression`), cuantización (`KHR_mesh_quantization`,
  posiciones normalizadas o no `FLOAT`), accessors *sparse* ni primitivas de
  puntos o líneas.
- Tamaño máximo por fichero y por buffer: `MAX_MODEL_BYTES` (64 MiB).
- Por modelo: 32 imágenes, 256 texturas y 256 samplers; ancho y alto de
  imagen ≤4096 píxeles y ≤256 MiB en RGBA8 decodificado acumulado. El
  decodificador tiene un objetivo de asignación de 128 MiB por imagen:
  `image::Limits::max_alloc` es de mejor esfuerzo, no un límite estricto
  para todas las asignaciones internas.
- Por `Mesh`: `MAX_VERTICES` (65 536) vértices y `MAX_TRIANGLES` (131 072)
  triángulos. Por modelo completo: 16 veces esos valores.
- Profundidad máxima de la jerarquía: 64. Un nodo alcanzable dos veces (ciclo
  o nodo compartido) es un error.
- No se deduplican vértices ni se eliminan triángulos degenerados al cargar;
  `Mesh::diagnose` los informa (ver abajo).
- Los errores de lectura del fichero principal en `load_file` se devuelven como
  `ModelError::Buffer`.

## Diagnóstico de geometría

Opt-in y de solo lectura: `Mesh::diagnose(&cfg)` y `Model::diagnose(&cfg)`
devuelven un informe sin modificar la malla ni el comportamiento de carga.
Es determinista: suma en `f64` en orden de triángulos, con coordenadas
relativas al centro de la caja envolvente, y recorre las aristas en orden.

```rust
let report = model.diagnose(&flex_model::DiagnosticsConfig::default());
for mesh in &report.meshes {
    assert!(mesh.is_clean(), "{}: {:?}", mesh.name, mesh.warnings);
}
```

Comprobaciones por malla (`MeshDiagnostics`):

- **Triángulos degenerados** (`degenerate`, con índice y primer motivo):
  índice fuera de rango, índice repetido, posición no finita o área
  ≤ `area_epsilon` (1e-12 m² por defecto). Se excluyen del resto de cálculos.
- **Topología y orientación** (`winding`): arista dirigida usada dos veces →
  `Inconsistent`; aristas de borde o usadas por más de dos caras → `Open`;
  cerrada con |volumen| ≤ `volume_epsilon` (1e-12 m³) → `ZeroVolume`; si no,
  el signo del volumen da `Outward` (antihorario visto desde fuera) o `Inward`.
- **Normales de render**: longitud fuera de 1 ± `normal_tolerance` (1e-3) o no
  finitas, índices sin normal y esquinas cuya normal forma ≥90° con la cara
  (producto escalar ≤ 0). La normal de la primitiva `k` empieza en la suma de
  normales de las anteriores, como las genera el importador y `Model::merged`.
- **Caja envolvente** (`bounds`, igual que `Mesh::bounds`), área y
  **centro de masas**: centroide del sólido (densidad uniforme) si la malla
  es cerrada y orientada; si no, centroide de superficie ponderado por área.
- **Presupuesto de triángulos**: aviso si una malla supera
  `mesh_triangle_budget` (32 768 por defecto) o el modelo supera
  `model_triangle_budget` (131 072); `None` desactiva cada uno.

Medido en las pruebas: el cubo unidad da volumen 1, área 6 y centro de masas
(0,5; 0,5; 0,5) con error < 1e-12; trasladado a x = 1000 m conserva el
centroide con error < 1e-9; invertido da volumen −1, `Inward` y 36 esquinas
con normal opuesta; `tests\fixtures\cube.glb` pasa sin avisos (volumen 1,
centro en el origen con error < 1e-6).

Límites: no detecta autointersecciones, componentes anidadas ni vértices
duplicados por posición (la topología usa índices, así que una malla con
costuras de UV sin soldar aparece `Open`). El centro de masas supone densidad
uniforme y, para mallas `Inconsistent` u `Open`, es solo de superficie.

## API

```rust
let model = flex_model::load_file(std::path::Path::new("assets/cube.glb"))?;
let cube = model.mesh("Cube").expect("objeto Cube");
let (min, max) = cube.bounds().unwrap();
let all = model.merged("escena")?; // todas las mallas en una sola

// Desde memoria, resolviendo buffers e imágenes externos con un cargador propio:
let model = flex_model::parse(&bytes, &mut |uri| std::fs::read(uri).map_err(|e| e.to_string()))?;
```

`Mesh::triangles` sigue siendo la geometría física; `Mesh::render_primitives`
expone la geometría y los materiales visuales sin fusionar sus límites.
`Material` guarda factores y referencias glTF; `RenderPrimitive::textures`
comparte los píxeles RGBA8 y la configuración del sampler. El color codificado
se interpreta como sRGB o lineal según el uso de cada mapa en el renderer.

Constantes: `MAX_MODEL_BYTES`, `MAX_VERTICES`, `MAX_TRIANGLES`,
`MAX_IMAGE_DIMENSION`, `MAX_IMAGE_BYTES`, `MAX_IMAGES`, `MAX_TEXTURES`. Errores:
`ModelError` (`TooLarge`, `InvalidGlb`, `InvalidJson`, `UnsupportedVersion`,
`Unsupported`, `InvalidData`, `Buffer`, `Image`, `LimitExceeded`, `NoMeshes`).

## Tests

```powershell
cargo +1.99.1-x86_64-pc-windows-msvc test --locked --manifest-path crates\model\Cargo.toml
```

`tests\fixtures\cube.glb` es un cubo de 1 m llamado `Cube` (8 vértices, 12
triángulos, índices `u16`) generado por el test ignorado
`write_cube_fixture`, que no sobrescribe un fichero existente. Se comprobó con
el validador de Khronos (`gltf-validator`): 0 errores y 0 avisos.
