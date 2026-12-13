# Revisión visual con Nano Banana 3 — Montículo viscoso, puentes en reloj de arena, gotas en lágrima y moco con tensión superficial

## Contexto y captura base

Captura real en Vulkan (`NVIDIA GeForce RTX 4090`, tiro `11_viscous_slime_trail.png`) de `--soft-playground` tras rediseñar la locomoción y renderizado para eliminar la sensación de «pelota de playa»: cero par motor de rueda en modo normal, avance por cizalla con onda peristáltica, cúpula aplastada dinámica (*gravity-slumped mound*), gotas que resbalan por muros verticales, mallas procedurales 3D `HourglassStrand` y `Teardrop`, y *shader* de tensión superficial con normales en espacio tangente y microburbujas atrapadas.

| Captura v2 inicial (en Vulkan) | Concepto Nano Banana 3 | Después (pulido Beer-Lambert en wgpu) |
|:---:|:---:|:---:|
| ![Captura base](2026-12-13-mucus-ooze-rework/capture-original.png) | ![Concepto Nano Banana 3](2026-12-13-mucus-ooze-rework/nano-banana-3-upgrade.jpg) | ![Captura tras pulido](2026-12-13-mucus-ooze-rework/capture-polished.png) |

Evidencia en cuerpos dinámicos y muros verticales tras el pulido final:

| Gotas en lágrima y charco rotando en el balancín (`02_seesaw_tilt.png`) | Cúpula deformada y puentes en reloj de arena en muro vertical (`05_sticky_climb_pendulum.png`) |
|:---:|:---:|
| ![Balancín y gotas Teardrop](2026-12-13-mucus-ooze-rework/capture-seesaw.png) | ![Muro y puentes HourglassStrand](2026-12-13-mucus-ooze-rework/capture-sticky.png) |

## Prompt enviado a Nano Banana 3

> Using `C:\Users\despi\.gemini\antigravity\brain\1e4ef289-2f0a-4e46-8251-f7234f933d1f\mucus_v2_capture.png` as the exact reference screenshot, perform a Nano Banana 3 visual polish pass preserving the exact 3D diorama camera framing, mossy stone deck, stone step, ramp, background ruins, googly-eyed slumped emerald slime mound leaning onto the step, and the hourglass peel strands / mucus puddles underneath.
>
> Apply these focused material refinements:
> 1) Deeper translucent emerald Beer-Lambert saturation in the puddles and creature belly: shift the bright chalky mint sheen on top of the puddle toward rich darker translucent emerald mucus with crisp white glossy specular glints, subtle trapped micro-bubbles, and a tight darkened wet-stone border right outside the liquid surface-tension meniscus.
> 2) Seamless molten belly junction where the slime mound meets the hourglass strands and step: soften the bright white glare under the mound so the underside looks like thick translucent green mucus gripping the stone, and keep the stretching hourglass strands glossy and rich emerald.
> 3) Keep ACES filmic lighting, sharp foreground masonry and moss contrast, no UI or text.

## Sugerencias de Nano Banana 3 y estado de aplicación

1. **Absorción Beer-Lambert esmeralda profunda sin brillo lechoso en charcos (`fs_diorama_aura` `mat_id == 18u` en `src/diorama.wgsl`)** — **Aplicado**:
   - Se eliminó el sesgo blanco aditivo en `rim_glint` (`+ vec3(0.24)`), se bajó el lóbulo especular ancho (`0.28 -> 0.08`) concentrando el reflejo en un *clearcoat* fino (`pow(..., 128.0) * 3.6`), se intensificó la absorción Beer-Lambert (`exp(-sigma * (0.75 + ... * 1.85))`) y se oscureció el borde exterior húmedo (`vec3(0.015, 0.04, 0.02)`).
2. **Atenuar el reflejo blanco bajo el vientre de la criatura (`fs_diorama_jelly` en `src/diorama.wgsl`)** — **Aplicado**:
   - Se moduló el *clearcoat* y parte del Fresnel con `smoothstep(-0.25, 0.35, n.y)` para que la cara inferior que agarra la piedra conserve verde translúcido denso en lugar de quemarse bajo ACES.
3. **Preservación de silueta aplastada, puentes `HourglassStrand` y gotas `Teardrop`** — **Aplicado**:
   - Tanto las capturas de rastro (`capture-polished.png`) como las de balancín (`capture-seesaw.png`) y escalada en muro (`capture-sticky.png`) verifican meniscos nítidos con burbujas, puentes en reloj de arena y gotas orientadas según velocidad/escurrimiento.
