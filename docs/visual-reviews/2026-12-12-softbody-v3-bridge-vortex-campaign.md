# Revisión visual con Nano Banana 3 — Softbody 3D v3 (campaña, puente rasgable, olas y vórtice)

## Contexto y captura base

Captura real en Vulkan (`NVIDIA GeForce RTX 4090`) de la tercera iteración de
`--soft-playground` / `--soft-campaign`: zona de vórtice eólico procedural en la
izquierda con escombros en órbita y criatura ablandada en el interior, segunda
criatura XPBD autónoma de 42 nodos en el centro (renderizado multi-blob en un
único buffer concatenado), y altar de meta dorado a la derecha.

| Antes (captura base real) | Concepto Nano Banana 3 | Después (shader wgpu aplicado) |
|:---:|:---:|:---:|
| ![Captura base](2026-12-12-softbody-v3-bridge-vortex-campaign/capture-original.png) | ![Concepto Nano Banana 3](2026-12-12-softbody-v3-bridge-vortex-campaign/nano-banana-3-upgrade.jpg) | ![Captura tras pulido](2026-12-12-softbody-v3-bridge-vortex-campaign/capture-polished.png) |

Evidencia de las zonas nuevas de la v3 en el motor real tras el pulido:

| Generador de olas y flotabilidad (`WoodFloat`, `RubberBuoy`, `IronAnchor`) | Colapso del puente rasgable de doble cable bajo impacto `inflate` |
|:---:|:---:|
| ![Olas y densidades](2026-12-12-softbody-v3-bridge-vortex-campaign/capture-waves.png) | ![Puente rasgable](2026-12-12-softbody-v3-bridge-vortex-campaign/capture-bridge.png) |

## Prompts enviados (2 pases)

- **Pase 1** (sobre `capture-original.png`):

> Edit and visually upgrade this 3D game diorama screenshot while strictly preserving the exact 3D camera framing, perspective, object positions, foreground stone-brick ruin deck, right stone overhang wall, background stone arches, brass pipe on the left, orbiting debris, softened blue creature on the left, companion creature in the center, and goal shrine on the right. Apply these targeted visual upgrades: 1) Left wind vortex: completely remove the pale solid-looking spherical bubble shell; replace it with swirling, layered translucent wind currents, graceful curved spiral air ribbons and trails, subtle volumetric sunlit dust motes, and soft cyan-indigo rim light weaving around the orbiting brass and stone debris. 2) Soft-body jelly creatures: render both creatures with rich Beer-Lambert volumetric subsurface absorption, glowing translucent interiors, and crisp wet clearcoat specular highlights; give the softened left creature deep cobalt-cyan translucency with a rich sapphire core and bright cyan Fresnel rim, and give the center companion creature vibrant saturated coral-magenta subsurface glow and deep berry-magenta core absorption instead of washed-out pale pink-white, keeping both creatures' cute 3D googly eyes crisp and glossy. 3) Stone masonry, atmosphere, and goal shrine: deepen the foreground stone-brick bevel ambient occlusion and mortar crevices, add warm emerald-olive moss nestled into stone crevices and top ledges, add soft grounded contact shadows beneath both creatures and props, and introduce warm golden atmospheric depth haze separating the sharp foreground deck from the misty background stone arches. On the right goal shrine, replace the chalky translucent sphere shell around the diamond crystal with a luminous faceted golden-amber crystal surrounded by a soft, subtle golden volumetric halo inside the carved stone-and-brass shrine frame. Stylized 3D PBR game diorama look, ACES filmic lighting, crisp material contrast, no text or UI.

- **Pase 2** (refinamiento sobre el concepto intermedio):

> Refine this 3D game diorama concept while strictly keeping the exact camera framing, geometry positions, the glossy cobalt-cyan softened jelly creature on the left, and the vibrant saturated coral-magenta glossy jelly companion in the center. Apply these focused visual improvements: 1) Right goal shrine: completely eliminate the sharp circular bubble outline/sphere shell around the golden diamond crystal—replace that spherical shell with a completely seamless, soft radial golden-amber atmospheric glow and subtle light halo fading smoothly outward with zero hard rim edge. 2) Left wind vortex: keep the swirling translucent air ribbons and dust motes, adding richer cyan-to-deep-indigo color gradients in the outer swirling wind streams and soft volumetric cyan-indigo rim lighting on the orbiting debris blocks. 3) Foreground masonry, moss, contact shadows, and atmospheric depth: noticeably enrich the foreground stone-brick deck and right stone wall with deeper, darker beveled mortar ambient occlusion, weathered warm stone texture variation, lush velvety warm olive-emerald moss growing in mortar crevices and along top slab edges, and soft, natural grounded contact shadows beneath both jelly creatures and shrine pillars. Add soft warm golden-cream atmospheric depth haze and gentle diagonal sunbeam glow between the crisp foreground deck and the receding background stone arches so foreground and background separate with rich depth. Stylized 3D PBR diorama render, ACES filmic tone mapping, no UI or text.

## Sugerencias de Nano Banana 3 y estado de aplicación

1. **Eliminar el borde sólido de `PickupAura` y pasar el vórtice a corrientes helicoidales (`fs_diorama_aura` y `GoalCore` en `src/diorama.wgsl` + `src/soft_playground.rs`)** — **Aplicado**:
   - Se reemplazó el borde Fresnel duro en los halos de meta (`smoothstep(0.0, 0.45, ndv)`) para fundir el halo radial sin contorno de burbuja.
   - En volúmenes grandes (`extents_mat.x > 2.2`), `fs_diorama_aura` genera bandas helicoidales cian-índigo animadas con desvanecimiento suave en bordes y polos, sustituyendo las barras rígidas `StickyGel` por dos volúmenes concéntricos más motas luminosas en órbita.
   - En `GoalCore` (`mat_id == 7u`) se respetó `in.color.rgb` para que el cristal dorado de campaña brille en ámbar cálido sin romper los cristales esmeralda de `campaign-2`.
2. **Absorción Beer-Lambert exponencial y color de borde derivado por criatura (`fs_diorama_jelly` en `src/diorama.wgsl` + `src/soft_playground.rs`)** — **Aplicado**:
   - Se sustituyó el `mix` lineal por `exp(-sigma * depth)` y `rim_color` derivado de `in.color.rgb` en lugar del verde fijo, reduciendo `wrap_diffuse` y la luz puntual de la compañera (`0,55`) para evitar el lavado hacia blanco bajo ACES y recuperar saturación interna cálida/ámbar y magenta.
3. **AO de mortero bajo luz de contorno y neblina de profundidad suave (`fs_diorama` en `src/diorama.wgsl`)** — **Aplicado**:
   - Se multiplicó `rim_light` por `ao` para preservar el relieve oscuro del biselado y se suavizó el umbral de niebla trasera (`smoothstep(1.4, 3.2, -in.world_pos.z)`). La variación adicional de musgo en junta vertical queda como detalle menor para futuras texturas.
