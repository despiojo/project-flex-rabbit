# Revisión visual 2026-12-12 — Propuestas Diorama / Sci-Fi / Cel-PBR para Nivel 4

- **Captura base**: [Nivel 4 clásico (`2026-12-12-melt-grates-level-4.png`)](../album/2026-12-12-melt-grates-level-4.png)
- **Modelo de revisión**: Nano Banana 3 (`image-generator`)
- **Commits asociados**: `59c1505` – `e354c0f`

## Prompts enviados

Se lanzaron tres generaciones paralelas tomando como referencia la captura real en Vulkan del nivel 4 (`docs/album/2026-12-12-melt-grates-level-4.png`) y manteniendo la geometría de gameplay (héroe `jelly`, recogida `melt`, rejillas vertical y de suelo, caja pesada de 40 kg, plataformas y meta):

### Dirección 1 — Tactile Stylized 3D Diorama PBR *(elegida)*

> Generate a high-craft game concept redesign image ("Before -> After" graphics upgrade proposal) based on the 2.5D side-scrolling 3D physics platformer shown in `docs/album/2026-12-12-melt-grates-level-4.png`.
> Style: **Tactile Stylized 3D Diorama PBR** (inspired by Ori, Unravel, and modern Nintendo 3D side-scrollers). Hero: glossy translucent emerald-green jelly with soft subsurface scattering, bright wet specular highlights, contact shadow, and cobalt-blue droplets through grates. Platforms: tactile beveled stone masonry with sunlit edges, directional shadows, oak/riveted crate, brushed-cyan-steel grates, glowing cyan orb pickup, emerald beacon gate, and warm sunlit stone-and-brass 2.5D parallax ruins.

![Dirección 1 — Diorama PBR](2026-12-12-diorama-pbr-concepts/direction-1-diorama-pbr.jpg)

### Dirección 2 — Atmospheric Industrial Sci-Fi Lab

> Style: **Atmospheric Industrial Sci-Fi Lab** (inspired by Portal 2, Inside, and Little Nightmares). Bioluminescent translucent emerald-and-cyan gel hero, weathered concrete and brushed dark-slate steel beams with puddle reflections, riveted dark-steel grates with cyan trim, industrial weighted physics block, luminous energy core inside projector ring, green containment arch, and 2.5D steel trusses with volumetric light shafts.

![Dirección 2 — Sci-Fi Lab](2026-12-12-diorama-pbr-concepts/direction-2-scifi-lab.jpg)

### Dirección 3 — Vibrant Stylized Cel-PBR

> Style: **Vibrant Stylized Cel-PBR** (inspired by Slime Rancher, Hi-Fi Rush, and Crash 4). Translucent mint-emerald jelly blob with crisp rim-light, bold purple-indigo beveled tiles, turquoise-metal grates, bright-blue armored crate with metallic rivets, droplet energy gem pickup, green portal frame, and colorful twilight parallax backdrop.

![Dirección 3 — Cel-PBR](2026-12-12-diorama-pbr-concepts/direction-3-cel-pbr.jpg)

## Sugerencias de mejora detectadas

1. **Geometría y materiales táctiles**: sustituir cubos planos por bloques biselados con normales en chaflán y textura procedural en metros de mundo (mampostería, musgo superior, madera/hierro con remaches, rejillas oscuras con acento cian).
2. **Iluminación HDR, sombras y post-proceso**: mapa de sombras direccional 2048×2048 con PCF 3×3, target HDR `Rgba16Float` con MSAA 4×, bloom en media resolución y tone mapping ACES.
3. **Volumen de `jelly` y líquido cohesivo**: sustituir esferas sueltas en fase licuada por superficie metaball 2.5D compacta (kernel Wyvill) con clearcoat y Fresnel.
4. **Legibilidad de recogidas y meta**: reemplazar wireframes 2D por cristales 3D con aura translúcida, luces puntuales locales y portal escalonado en piedra y latón.

## Resultado e inflexión de arquitectura

Se implementaron las cuatro sugerencias bajo el tema opt-in `"theme": "diorama"` y preajustes `"material"` (`59c1505`–`e354c0f`, álbum [v2](../album/2026-12-12-diorama-pbr-v2-level-4.png)). Sin embargo, al probarlo en vivo se constató que la cámara ortográfica rígida y el controlador de caja con bloqueo de rotación hacían que el conjunto siguiera sintiéndose como un juego 2D de píxeles con sombreado encima. A raíz de esta revisión se decidió pivotar hacia un núcleo real de física blanda volumétrica 3D (`crates/softbody` XPBD 240 Hz acoplado bidireccionalmente con Rapier 3D) y cámara perspectiva 3D (`--soft-playground`).
