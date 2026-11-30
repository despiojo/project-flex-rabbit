---
name: flex-polyhaven-import
description: Descargar y preparar modelos CC0 de Poly Haven para Blender y flex-scene con un comando reproducible. Usar al importar assets de Poly Haven, conservar texturas y procedencia, o preparar personaje, obstaculos y plataformas.
---

# Importar modelos de Poly Haven

## Importar con un comando

Desde la raiz del repositorio, con PowerShell 7 (sin Blender, Python ni
paquetes externos):

```powershell
& .\.github\skills\flex-polyhaven-import\scripts\import-polyhaven.ps1 `
  -Asset rubber_duck_toy `
  -OutputDirectory schemas\examples\models\mi-pato `
  -Size 0.8,0.8,0.6 -YawDegrees 90
```

`-Asset` acepta el id o la URL `https://polyhaven.com/a/<id>`.
`-Resolution` admite `1k` (predeterminado), `2k` o `4k`.
`-Size X,Y,Z` fija las dimensiones finales en metros **en los ejes del motor**
despues del giro alrededor de Y; puede deformar las proporciones. Omitelo
para conservar la escala original. El modelo preparado siempre queda centrado
en su AABB. `-YawDegrees` permite orientar su perfil hacia la camara lateral.

El directorio de salida **debe ser nuevo**. Una descarga fallida no publica
una carpeta parcial ni reemplaza archivos existentes. Para otra variante,
elige otro directorio.

## Archivos resultantes

- `<id>.gltf`: documento original sin modificar.
- Buffers `.bin` y texturas referenciadas, con sus rutas originales.
- `model.gltf`: variante centrada, girada y escalada mediante un nodo raiz;
  conserva materiales, UV, normales y texturas para su uso futuro.
- `provenance.json`: URL CC0, autores, fecha UTC, resolucion, URLs de
  descarga, tamanos, MD5 del proveedor y SHA-256 locales; dimensiones,
  vertices y triangulos de la geometria seleccionada.

Se usan exclusivamente la API y el CDN oficiales de Poly Haven. Cada fichero
se comprueba contra el tamano y MD5 publicados (integridad, no autenticidad
criptografica) y se limita a 64 MiB segun metadatos y comprobacion posterior.
No se ejecutan scripts ni se abren archivos `.blend` descargados.
Los fallos de red, formato, rutas o integridad son errores, nunca sustitutos.
La API es mutable: los hashes del manifiesto identifican la descarga concreta.
No se descarga durante el arranque del motor.
Al versionar otra carpeta de salida, protege sus archivos `.gltf` de la
normalizacion de finales de linea en `.gitattributes` (`-text`): cambiar sus
bytes invalida los hashes y el MD5 original del proveedor.

## Usar en el motor o Blender

Referencia `model.gltf` desde una escena vecina:

```json
{
  "format": "flex-scene",
  "version": 1,
  "bodies": [{
    "id": "pato",
    "center": [0, 1, 0],
    "shape": {"type": "mesh", "model": "models/mi-pato/model.gltf"}
  }]
}
```

Omite `object` para incluir todas las piezas (la caja tiene cuerpo y tapa).
Los cuerpos dinamicos usan convex hull; las superficies concavas van en
`meshes`, como geometria estatica. La normalizacion usa posiciones reales
FLOAT VEC3, jerarquias TRS/matrix y listas de triangulos; rechaza geometria
sparse, cuantizada o comprimida. El validador del motor es la comprobacion
final de limites por malla, triangulos degenerados y volumen.

Importar no certifica estabilidad fisica. La escena de referencia con pato y
caja cae desde Y=1,5 m y mide 56,36 mm de penetracion transitoria, incluso con
CCD: supera los 5 mm de TEST-004. Consulta `crates\scene\README.md` antes de
promover estos assets a valores por defecto o afirmar precision de contactos.

En Blender: **File > Import > glTF 2.0**, selecciona `model.gltf`.
Para reexportar sigue `flex-scene-authoring`: +Y Up, aplicar modificadores,
sin Draco. El motor actual ignora materiales, texturas, skins y animaciones;
su soporte visual esta planificado, no implementado por esta skill.

Valida con `motor-flex` y `flex-scene-authoring`:

```powershell
cargo +1.99.1-x86_64-pc-windows-msvc run --quiet --locked --manifest-path crates\scene\Cargo.toml -- validate schemas\examples\polyhaven.scene.json
cargo +1.99.1-x86_64-pc-windows-msvc run --locked -- --scene schemas\examples\polyhaven.scene.json
```

MCP rechaza referencias a modelos (`model_unavailable`); no sustituir esta
validacion por `sim_load_scene`. Documenta cambios de estado y evidencia
visual con `flex-experiment-results`; nunca sobrescribas el album.

## Comprobar el importador sin red

```powershell
& .\.github\skills\flex-polyhaven-import\scripts\test-import-polyhaven.ps1
```
