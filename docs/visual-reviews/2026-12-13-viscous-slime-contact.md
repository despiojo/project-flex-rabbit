# Revisión visual con Nano Banana 3 — Contacto viscoso, charcos y estela de gel en el entorno

## Contexto y captura base

Captura real en Vulkan (`NVIDIA GeForce RTX 4090`, tiro `11_viscous_slime_trail.png`) de `--soft-playground` tras sustituir la física de rebote elástico tipo balón por reología de hidrogel viscoso: cumplimiento XPBD más blando, amortiguación normal en aterrizaje (*splat, don't bounce*), amortiguación viscosa Rayleigh en aristas de membrana, filamentos de despegue (*peel strands*), gotitas balísticas y estela/charcos anclados en el espacio local de cada *collider* estático y dinámico.

| Antes (captura base real) | Concepto Nano Banana 3 | Después (pulido aplicado en wgpu) |
|:---:|:---:|:---:|
| ![Captura base](2026-12-13-viscous-slime-contact/capture-original.png) | ![Concepto Nano Banana 3](2026-12-13-viscous-slime-contact/nano-banana-3-upgrade.jpg) | ![Captura tras pulido](2026-12-13-viscous-slime-contact/capture-polished.png) |

Evidencia en cuerpos dinámicos articulados (`02_seesaw_tilt.png`): los charcos ámbar (`inflate`) rotan solidariamente con el tablón del balancín en su propio sistema local, junto con gotas balísticas al borde:

![Estela ámbar sobre balancín articulado](2026-12-13-viscous-slime-contact/capture-seesaw.png)

## Prompt enviado a Nano Banana 3

> Using `C:\Users\despi\.gemini\antigravity\brain\1e4ef289-2f0a-4e46-8251-f7234f933d1f\viscous_slime_capture.png` as the exact reference image, create an improved visual target (Nano Banana 3 review pass) that preserves the exact 3D camera angle, diorama ruins background, mossy stone deck, stone step, ramp, and emerald translucent jelly creature with googly eyes, while upgrading how the viscous slime contact reads:
>
> 1) Bottom contact silhouette: melt and flatten the lower base of the green jelly creature onto the stone ramp with a wet concave suction meniscus hugging the masonry, removing the rigid little cylindrical stilts under the belly while showing 2-3 organic, tapering emerald slime strands stretching cleanly between the trailing underside and the stone step.
> 2) Surface slime trail: blend the green slime puddles across the mossy stone blocks and step into a cohesive, glossy, wet hydrogel residue — deep emerald Beer-Lambert absorption in the thicker pools, darker wet-stone tint underneath (never milky or chalky), sharp sunlit clearcoat specular highlights along wet meniscus ridges, and a few tiny glistening emerald droplets scattered around the trail.
> 3) Stylized 3D PBR diorama render with crisp ACES filmic lighting, clean edge transitions without protruding decal artifacts over block edges, no UI or text.

## Sugerencias de Nano Banana 3 y estado de aplicación

1. **Eliminar los pequeños cilindros rígidos visibles bajo el vientre en reposo (`viscous_peel_strands` en `crates/softbody/src/lib.rs` + `src/soft_playground.rs`)** — **Aplicado**:
   - Se elevó el umbral visual de estiramiento a `len > NODE_RADIUS + 0,045` (`0,13 m`), se ancló el inicio del filamento dentro del grosor de la membrana (`NODE_RADIUS * 0,45`) y se redujo el radio base (`0,008..0,023 m`), de modo que los filamentos solo aparecen al despegarse de un escalón o muro y nunca como zancos en reposo.
2. **Estela cohesiva con absorción Beer-Lambert profunda sin anillos lechosos (`fs_diorama_aura` `mat_id == 18u` en `src/diorama.wgsl` + color normal en `state_slime_color`)** — **Aplicado**:
   - Se eliminó el realce anular duro donde solapaban decales consecutivos y se suavizó el fundido radial (`smoothstep(0.34, 0.95, dist)`), oscureciendo la absorción interna (`exp(-sigma * depth)`) y la paleta base esmeralda (`[0,04, 0,48, 0,14]`) para eliminar el aspecto lechoso bajo ACES.
3. **Ajuste fino en bordes de bloques estrechos (`crates/softbody/src/lib.rs`)** — **Aplicado**:
   - Se redujeron el grosor vertical de los decales (`0,014–0,018 m`) y el radio de estela (`0,22 m` normal, `0,28 m` `soften`, espaciado `0,20 m`) para evitar salientes notables sobre escalones estrechos; el envolvente exacto sobre aristas verticales de 90 grados queda como posible mejora futura mediante proyección decal dedicada.
