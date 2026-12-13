# Auditoría visual multi-muestra con Nano Banana 3 — Diagnóstico de «pelota flotante», pinchos, charcos ruidosos y decales salientes

## Contexto y muestras reales en Vulkan (`995580a`)

Tras la primera iteración de montículo viscoso (`995580a`), la prueba directa del usuario confirmó que seguía sin verse resuelto (sensación persistente de pelota flotante, decales que no parecen moco húmedo y partículas/hilos artificiales). Se reunieron **4 capturas reales en Vulkan** en una lámina `2x2` (`samples-2x2-original.png`) abarcando impacto en suelo (`01_landing_bulge.png`), avance sobre escalón (`11_viscous_slime_trail.png`), compresión líquida en túnel (`03_funnel_squeeze.png`) e impacto contra cajas (`04_crate_gate_smash.png`) para someterlas a doble auditoría en **Nano Banana 3**.

| Muestras reales en Vulkan (`2x2`) | Rediseño objetivo Nano Banana 3 (`2x2`) |
|:---:|:---:|
| ![Muestras reales 2x2](2026-12-14-multisample-mucus-audit/samples-2x2-original.png) | ![Rediseño objetivo 2x2](2026-12-14-multisample-mucus-audit/nano-banana-3-samples-2x2.jpg) |

Referencia cercana de contacto real en suelo (*hero close-up* sobre `01_landing_bulge.png`):

| Aterrizaje actual (vuela sobre un pincho central) | Referencia objetivo Nano Banana 3 (falda de succión apoyada en la piedra) |
|:---:|:---:|
| ![Captura aterrizaje actual](2026-12-14-multisample-mucus-audit/sample-landing-original.png) | ![Referencia aterrizaje Nano Banana 3](2026-12-14-multisample-mucus-audit/nano-banana-3-landing-hero.jpg) |

## Prompts literales enviados

### 1. Auditoría multi-muestra `2x2` (`Multi-Sample Slime Auditor`)

> Using `C:\Users\despi\.gemini\antigravity\brain\1e4ef289-2f0a-4e46-8251-f7234f933d1f\mucus_samples_2x2.png` as the exact 4-panel reference image, act as a strict Game Art & Physics-Visuals Auditor and generate an upgraded 2x2 redesign preserving the exact 4 camera angles, 3D diorama ruins, stone masonry, crates, and googly-eyed jelly creature while fixing EVERY visual flaw across the 4 samples:
>
> 1) Top-left panel (Landing contact): Completely eliminate the floating hover gap and the weird single hourglass pin underneath. Seat the heavy wide emerald slime mound flush and melted directly onto the mossy bricks with a natural concave suction base hugging the floor, surrounded by a subtle translucent wet glaze that darkens and glosses the stone underneath without noisy white speckle dots.
> 2) Top-right panel (Crawling & Slime Trail): Unify the fragmented trail globs into a smooth, glossy, wet hydrogel smear with organic wet sheen on the bricks and smooth stretched slime webs hugging the stone step transition (no stiff vertical legs or busy noisy white speckles).
> 3) Bottom-left panel (Funnel Squeeze): Completely eliminate all spiky metallic blue glass-shard cones/arrows poking out of the creature. Render a smooth, cohesive liquid cobalt-cyan slime oozing flat through the narrow stone chute, with gentle wet residue ribbons on the stone floor and only tiny subtle rounded beads trailing behind.
> 4) Bottom-right panel (Crate Impact): Completely eliminate the oversized floating orange pancake/bacon discs protruding past the crate edges. Keep any amber slime splatter subtle, wet, and strictly clipped inside the faces of the iron/wood crates plus small organic droplets, and soften/flatten the amber creature's impact side slightly against the crate instead of a rigid smooth bowling ball.

### 2. Referencia cercana de aterrizaje (`Slime Contact Close-Up Reviewer`)

> Using `C:\Users\despi\.gemini\antigravity\brain\1e4ef289-2f0a-4e46-8251-f7234f933d1f\sample_landing.png` as the exact reference image, create a hero close-up target render showing how true grounded viscous mucus contact should look in this 3D diorama:
> - Zero hover gap: melt and drop the heavy emerald slime mound directly onto the mossy stone bricks so its wide base conforms to the floor relief with a concave wet suction skirt (no hovering gap, no hourglass pin underneath).
> - Natural translucent mucus appearance: rich emerald-green translucent hydrogel volume with subtle organic ripples, wet glossy dark-stained stone surface glaze spreading around the contact perimeter instead of a thick floating slab or noisy white speckles, and clean googly eyes nestled naturally on the upper front slope.
> - Stylized 3D PBR diorama render with ACES filmic lighting, no UI or text.

## Diagnóstico crudo por panel y causas raíz técnicas

1. **Panel superior izquierdo (`01_landing_bulge.png`) — Elipse flotante apoyada en un «alfiler» y placa ruidosa**:
   - *Crítica visual*: El cuerpo queda suspendido con un hueco de aire visible sobre el suelo, unido solo por un único filamento central estrecho en reloj de arena sobre una placa verde plana salpicada de puntitos blancos (*speckles*). Además se percibe una costura vertical de iluminación/normales en la parte frontal-derecha del cuerpo y un brillo plástico uniforme.
   - *Causa raíz en el motor*: Al encoger las fibras musculares verticales (`0,64` / `squash_t`) alrededor del centro de masa (`COM`), los nodos superiores bajan pero **los nodos inferiores son tirados hacia arriba separándose del suelo**, generando levitación artificial mientras el nodo más céntrico crea un único `HourglassStrand`. Las burbujas procedurales (`bub_spec` / `gel_bubble`) a alta frecuencia crean ruido aliasing blanco.

2. **Panel superior derecho (`11_viscous_slime_trail.png`) — «Patas» rígidas en el escalón y estela espumosa**:
   - *Crítica visual*: Los hilos de despegue en el borde del escalón parecen patitas rígidas de insecto sosteniendo al personaje; la estela detrás se fragmenta en manchas moteadas con puntos blancos ruidosos en lugar de fundirse como moco húmedo sobre la piedra.
   - *Causa raíz en el motor*: `HourglassStrand` se dibuja como malla rígida recta entre nodo y ancla aunque haya varios centímetros de separación bajo la base; además, emitir decenas de esferas aplastadas solapadas (`SlimeTrail`) con `bub_spec` elevado produce superposición irregular de meniscos y motas blancas.

3. **Panel inferior izquierdo (`03_funnel_squeeze.png`) — Pinchos y esquirlas de cristal azul**:
   - *Crítica visual*: Al apretarse dentro del túnel estrecho salen disparados hacia atrás y arriba múltiples conos/flechas rígidas cian que parecen esquirlas de vidrio rompiendo la silueta líquida.
   - *Causa raíz en el motor*: Durante `soften` dentro del túnel (`0,48 m`), los nodos tocan simultáneamente techo y suelo y salen con velocidades tangenciales altas; `viscous_peel_strands` y `slime_droplets` (`Teardrop` estirado `2.15x` por velocidad) generan púas rígidas en el perímetro de la criatura.

4. **Panel inferior derecho (`04_crate_gate_smash.png`) — Bolón rígido y tortas naranjas flotando fuera de las cajas**:
   - *Crítica visual*: La criatura en modo `inflate` se ve como una bola de bolos rígida sin deformación en el impacto contra la caja, mientras en las aristas de las cajas flotan discos naranjas gigantes que sobresalen al vacío como tortitas o lonchas.
   - *Causa raíz en el motor*: Los decales sobre cajas estrechas (`half_extents ≈ 0,42 m`) usan radios de `0,38..0,58 m` sin recorte contra los límites de la cara del *collider*, por lo que cuelgan en el aire fuera de la caja. En `inflate`, `alpha_edge`/`alpha_muscle` altos mantienen la esfera prácticamente indeformable en colisión.

## Soluciones concretas propuestas (antes de tocar código)

1. **Asentar el moco en el suelo (eliminar hueco de aire y patitas rígidas)**:
   - Anclar el aplastamiento en `step_soft_body` bajando los nodos superiores y manteniendo/extendiendo hacia el suelo y hacia afuera la falda inferior (succión real con el suelo, nunca tirando los nodos inferiores hacia arriba al contraer músculos).
   - Usar el *mesh* deformado real con los nodos inferiores apoyados formando faldón ancho y cóncavo; restringir o sustituir los filamentos `HourglassStrand` para que nunca se dibujen como zancos verticales debajo del cuerpo, sino solo cuando haya despegue claro lateral/mural (`黏`/escalada) y con transición suave.
2. **Acabar con los pinchos en túnel y compresión (`soften`)**:
   - Suprimir `viscous_peel_strands` cuando `soften = true` o dentro de túneles (`in_tunnel`/contacto dual arriba+abajo), y bajar `stretch_y` máximo de `Teardrop` (`1.0..1.35` máximo, tamaño más pequeño, expulsión suave hacia atrás/suelo) para eliminar por completo las esquirlas picudas.
3. **Recortar decales estrictamente a la cara del *collider* (`SlimeTrail` sin salientes flotantes)**:
   - Pasar la mitad de extensión tangencial de la cara del *collider* en `SlimeDecal` (o proyectar/recortar en el *shader* `fs_diorama_aura` respecto al rectángulo `half_extents` de la cara de la caja/tablón), de modo que ningún charco cuelgue jamás fuera de una caja, escalón o tablón del balancín.
4. **Hacer que el charco parezca mojado orgánico real (sin ruido de motas blancas ni costura en el cuerpo)**:
   - Reemplazar los charcos ruidosos llenos de micro-puntos (`bub_spec` / `gel_bubble`) por un oscurecimiento húmedo progresivo de la piedra + capa translúcida limpia de moco con brillos *clearcoat* suaves y continuos (como en la referencia cercana `nano-banana-3-landing-hero.jpg`).
   - Revisar la costura de normales en la parte frontal de la malla subdividida Loop o la perturbación `bump` en `fs_diorama_jelly` (donde aparece una línea vertical en `01_landing_bulge.png`), y suavizar ligeramente la rigidez de impacto en `inflate` para que el contacto contra cajas se aplane sutilmente.

## Después (correcciones aplicadas en Vulkan)

Todas las correcciones anteriores se implementaron y verificaron en capturas reales (`--capture-dir F:\Temp\Gemini\mucus_v3_fixed`):

| Comparativa 2x2 corregida en Vulkan | Aterrizaje apoyado sin hueco ni pincho |
|:---:|:---:|
| ![Muestras 2x2 corregidas](2026-12-14-multisample-mucus-audit/samples-2x2-fixed.png) | ![Aterrizaje corregido](2026-12-14-multisample-mucus-audit/sample-landing-fixed.png) |

- **Aterrizaje y succión**: la piel subdivide con `NODE_RADIUS * 0,95`, los nodos inferiores quedan anclados en la contracción asimétrica (`0,14 * NODE_INV_MASS`, `com.y` baja a `0,38 m`), y desaparecen el hueco flotante, el alfiler central y el sangrado de caras traseras (`dot(base_n, v) < -0.02` descartado).
- **Túnel y gotas**: `input.soften` limpia y suprime `peel_strands` y reduce gotas (`0,022..0,038 m`), eliminando los pinchos azules.
- **Decales recortados y glaseado limpio**: `push_slime_decal` recorta radio y estiramiento al rectángulo de cada cara del cuboide (el salpicado sobre la caja de hierro queda contenido dentro de su cara frontal) y `fs_diorama_aura` / `fs_diorama_jelly` eliminan las motas blancas ruidosas en favor de un glaseado húmedo continuo.

