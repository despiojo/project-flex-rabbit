# Revisión visual con Nano Banana 3 — Playground 3D XPBD (`--soft-playground`)

## Contexto y captura base

Captura real tomada en Vulkan (`NVIDIA GeForce RTX 4090`) sobre el nuevo
modo `--soft-playground` tras construir la criatura deformable volumétrica 3D
(`crates/softbody`, 42 nodos XPBD a 240 Hz, malla Loop subdividida y ojos
físicos 3D proyectados sobre la membrana) con cámara perspectiva 3/4.

| Antes (captura base real) | Concepto Nano Banana 3 | Después (shader wgpu aplicado) |
|:---:|:---:|:---:|
| ![Captura base](2026-12-12-softbody-3d-playground/capture-original.png) | ![Concepto Nano Banana 3](2026-12-12-softbody-3d-playground/nano-banana-3-upgrade.jpg) | ![Captura tras pulido](2026-12-12-softbody-3d-playground/capture-polished.png) |

También se verificó la deformación extrema en perspectiva durante el
estrujado del túnel de `0.48 m` (`soften`):

![Squeeze en túnel de 0.48 m](2026-12-12-softbody-3d-playground/capture-squeeze.png)

## Prompt enviado

> Read the real Vulkan/wgpu engine screenshot at `d:\project-flex-rabbit\docs\visual-reviews\2026-12-12-softbody-3d-playground\capture-original.png` first, then use it as your reference to generate ONE cohesive visual upgrade concept image showing how to push the real-time graphics further while strictly keeping the exact 3D perspective composition: the glossy volumetric emerald soft-body creature adhering mid-wall to the mossy brick tower, the hinged gate on the left, the brass-tethered iron pendulum hanging from the stone ceiling on the right, and the sunlit stone arches in the background. Specifically explore richer subsurface scattering inside the translucent emerald gel (deep jade-forest core + bright caustics + subtle visible inner membrane glow rather than washed-out pastel mint), warmer volumetric rim light separating the foreground blocks from the misty ruin chasm, richer crevice ambient occlusion and subtle wet specular highlights on the mossy bricks, and crisp contact glow around the sticky tendrils. Return: (1) the saved image path you generated, and (2) 4 concise, actionable shader/lighting improvements implementable in real-time wgpu/WGSL (`diorama.wgsl` / `soft_playground.rs`).

## Sugerencias de Nano Banana 3 y estado de aplicación

1. **Absorción Beer-Lambert, SSS y cáusticas internas (`diorama.wgsl`)** — **Aplicado**:
   se sustituyó el núcleo aditivo plano (`base * 1.20` que lavaba el verde hacia
   menta pastel) por absorciónBeer-Lambert dependiente del grosor (`ndv`),
   transmisión trasera (`back_sss`), cáusticas animadas en `fbm2` dentro del
   gel y *clearcoat* especular más nítido junto con bordes Fresnel diferenciados
   para modos normal, *soften* e *inflate*.
2. **Rim cálido sobre bloques de primer plano (`diorama.wgsl`)** — **Aplicado parcialmente**:
   se reforzó el *rim light* dorado cálido en `fs_diorama` para separar mejor
   las torres, cajas y rampas de la bruma del abismo trasero. Quedan pendientes
   los rayos volumétricos con fase de Mie para un hito atmosférico posterior.
3. **Oclusión en juntas de ladrillo y contraste de rugosidad húmeda (`diorama.wgsl`)** — **Pendiente para hito futuro**:
   modular la rugosidad en parches de musgo húmedo (`~0.18–0.28`) y reforzar la
   AO de mortero en los ladrillos de primer plano.
4. **Menisco luminoso en anclajes adhesivos (`soft_playground.rs` + `diorama.wgsl`)** — **Pendiente para hito futuro**:
   emitir un halo emisivo corto en los puntos de anclaje cuando `sticky` está
   activo para que los filamentos de adhesión lean con fuerza contra ladrillo oscuro.
