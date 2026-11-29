# flex-model

Importa modelos exportados desde Blender como glTF 2.0 y los convierte en
mallas de triángulos (posiciones + índices) para la física y el render del
motor. Solo depende de `serde` y `serde_json`; el decodificador base64 de las
URI `data:` es propio.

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
  `u16` o `u32`; sin índices se usan secuenciales. Un accessor sin
  `bufferView` se interpreta como ceros, tal como permite la especificación.
- Primitivas de triángulos (modo 4) y conversión de *strips* (5) y *fans* (6).
- Jerarquía de nodos de la escena por defecto (`scene`, o la 0; sin `scenes`,
  todos los nodos raíz) con TRS o `matrix`; las transformaciones de mundo se
  hornean en las posiciones. Si el determinante es negativo (escala espejo) se
  invierte el orden de los triángulos para que sigan siendo antihorarios.
- Un `Mesh` por instancia de nodo con malla, en orden de recorrido en
  profundidad; las primitivas de esa malla se fusionan. El nombre es el del
  objeto de Blender (nodo), si no el de la malla glTF y si no `mesh<N>`
  (N = posición en `Model::meshes`).
- `extensionsRequired` solo se acepta si son extensiones que afectan a datos
  ignorados (`KHR_materials_*`, `KHR_texture_*`, `EXT_texture_*`,
  `KHR_lights_punctual`); las extensiones no requeridas se ignoran.

## Límites

- Se ignoran materiales, normales, UV, colores, *skins*, animaciones, *morph
  targets* y cámaras.
- No se soportan Draco (`KHR_draco_mesh_compression`), meshopt
  (`EXT_meshopt_compression`), cuantización (`KHR_mesh_quantization`,
  posiciones normalizadas o no `FLOAT`), accessors *sparse* ni primitivas de
  puntos o líneas.
- Tamaño máximo por fichero y por buffer: `MAX_MODEL_BYTES` (64 MiB).
- Por `Mesh`: `MAX_VERTICES` (65 536) vértices y `MAX_TRIANGLES` (131 072)
  triángulos. Por modelo completo: 16 veces esos valores.
- Profundidad máxima de la jerarquía: 64. Un nodo alcanzable dos veces (ciclo
  o nodo compartido) es un error.
- No se deduplican vértices ni se eliminan triángulos degenerados.
- Los errores de lectura del fichero principal en `load_file` se devuelven como
  `ModelError::Buffer`.

## API

```rust
let model = flex_model::load_file(std::path::Path::new("assets/cube.glb"))?;
let cube = model.mesh("Cube").expect("objeto Cube");
let (min, max) = cube.bounds().unwrap();
let all = model.merged("escena")?; // todas las mallas en una sola

// Desde memoria, resolviendo buffers externos con un cargador propio:
let model = flex_model::parse(&bytes, &mut |uri| std::fs::read(uri).map_err(|e| e.to_string()))?;
```

Constantes: `MAX_MODEL_BYTES`, `MAX_VERTICES`, `MAX_TRIANGLES`. Errores:
`ModelError` (`TooLarge`, `InvalidGlb`, `InvalidJson`, `UnsupportedVersion`,
`Unsupported`, `InvalidData`, `Buffer`, `LimitExceeded`, `NoMeshes`).

## Tests

```powershell
cargo +1.99.1-x86_64-pc-windows-msvc test --locked --manifest-path crates\model\Cargo.toml
```

`tests\fixtures\cube.glb` es un cubo de 1 m llamado `Cube` (8 vértices, 12
triángulos, índices `u16`) generado por el test ignorado
`write_cube_fixture`, que no sobrescribe un fichero existente. Se comprobó con
el validador de Khronos (`gltf-validator`): 0 errores y 0 avisos.
