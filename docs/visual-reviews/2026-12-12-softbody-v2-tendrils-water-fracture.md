# Revisión visual con Nano Banana 3 — Softbody 3D v2 (tendones, fractura y estanque)

## Contexto y captura base

Captura real en Vulkan (`NVIDIA GeForce RTX 4090`) de la segunda iteración de
`--soft-playground`: tendones adhesivos 3D (`StickyGel`) con menisco luminoso,
muro de ladrillos con fractura calibrada por impulso, y estanque translúcido con
flotabilidad arquimediana y compuerta sumergida (`y = 0,88 m`).

| Antes (captura base real) | Concepto Nano Banana 3 | Después (shader wgpu aplicado) |
|:---:|:---:|:---:|
| ![Captura base](2026-12-12-softbody-v2-tendrils-water-fracture/capture-original.png) | ![Concepto Nano Banana 3](2026-12-12-softbody-v2-tendrils-water-fracture/nano-banana-3-upgrade.jpg) | ![Captura tras pulido](2026-12-12-softbody-v2-tendrils-water-fracture/capture-polished.png) |

Evidencia de los nuevos tendones adhesivos volumétricos 3D y del refuerzo de
AO en mortero + brillo húmedo en musgo sobre el muro escalable:

![Tendones adhesivos 3D](2026-12-12-softbody-v2-tendrils-water-fracture/capture-tendrils.png)

## Prompt enviado

> Read the real Vulkan/wgpu engine screenshot at `d:\project-flex-rabbit\docs\visual-reviews\2026-12-12-softbody-v2-tendrils-water-fracture\capture-original.png` first, then use it as your reference to generate ONE cohesive visual upgrade concept image showing how to push the real-time water tank & underwater soft-body rendering further while strictly preserving the exact 3D perspective composition: the mossy brick retaining basin, the submerged sapphire soft-body creature swimming underneath the center stone weir, the translucent turquoise water surface with foam, and the sunlit stone arches in the background. Specifically explore underwater floor/weir caustics projected onto the submerged brick tiles, subtle refraction/tint depth gradient from bright cyan surface to deep teal tank bottom, small rising air/pressure bubbles trailing behind the softened creature, and crisp meniscus highlights where water meets the brick walls. Return: (1) the saved image path you generated, and (2) 4 concise, actionable shader improvements implementable in real-time wgpu/WGSL (`diorama.wgsl` / `soft_playground.rs`).

## Sugerencias de Nano Banana 3 y estado de aplicación

1. **Cáusticas duales proyectadas y franja húmeda (`fs_diorama` en `src/diorama.wgsl`)** — **Aplicado**:
   en la zona del estanque (`x ∈ [47,6; 56,4]`), las superficies sumergidas por
   debajo de `y = 1,55` reciben cáusticas animadas proyectadas según `sun_dir` y
   la banda inmediatamente superior (`1,55..1,72 m`) reduce rugosidad y albedos
   para simular piedra mojada por salpicadura.
2. **Gradiente de absorción Beer-Lambert en agua (`fs_diorama_aura`, `mat_id == 17u`)** — **Aplicado parcialmente**:
   se aplicó absorción `exp(-sigma * depth)` en el volumen de agua para pasar
   de cian luminoso en superficie a verde azulado profundo en el fondo sin
   ocultar la criatura sumergida. La refracción por copia de *render target* queda
   para un hito dedicado.
3. **Menisco luminoso y espuma de contacto en la compuerta (`fs_diorama_aura`)** — **Aplicado**:
   se añadió banda especular de menisco en el borde superior (`local_pos.y`) y
   espuma animada rodeando las caras de la compuerta central (`x = 52,0 m`).
4. **Estela de burbujas instanciadas tras nodos rápidos (`soft_playground.rs`)** — **Pendiente para hito futuro**:
   la transmisión trasera del gel ya resalta la criatura bajo el agua; el emisor
   de burbujas instanciadas se pospone para no añadir ruido geométrico antes de
   la integración con campaña.
