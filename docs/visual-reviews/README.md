# Revisiones visuales con Nano Banana 3

Registro cronológico e inmutable de las revisiones gráficas de cada hito del
motor, siguiendo la misma filosofía de trazabilidad que el
[álbum de evolución visual](../album/README.md).

## Convención

1. En cada hito con cambios visuales o de render, se parte de una captura real
   en Vulkan guardada en `docs/album/` o en `F:\Temp\Gemini\`.
2. Se solicita a **Nano Banana 3** una revisión visual o concepto objetivo
   tomando esa captura como referencia.
3. Las revisiones se guardan sin sobrescribir las anteriores:
   - Documento de revisión: `docs/visual-reviews/AAAA-MM-DD-<hito>-<slug>.md`
     con la captura base, el prompt literal enviado, las imágenes generadas, las
     sugerencias extraídas y los cambios o decisiones de arquitectura resultantes.
   - Imágenes generadas: `docs/visual-reviews/AAAA-MM-DD-<hito>-<slug>/*.jpg|png`.
4. Cada revisión añade una fila al índice cronológico inferior.

## Índice

| Fecha | Hito | Captura base | Revisión | Resultado y decisión | Commit |
|-------|------|--------------|----------|----------------------|--------|
| 2026-12-12 | Rediseño gráfico inicial y giro a física 3D | [Nivel 4 clásico](../album/2026-12-12-melt-grates-level-4.png) | [Conceptos Diorama / Sci-Fi / Cel-PBR](2026-12-12-diorama-pbr-concepts.md) | 3 propuestas conceptuales; se implementó Dirección 1 (`59c1505`–`e354c0f`) y tras probarla en vivo se decidió pivotar a soft-body volumétrico 3D XPBD + cámara perspectiva real | Ver fila |
| 2026-12-12 | Playground 3D XPBD + cámara perspectiva (`--soft-playground`) | [Captura adhesión en muro](2026-12-12-softbody-3d-playground/capture-original.png) | [Revisión Beer-Lambert y atmósfera 3D](2026-12-12-softbody-3d-playground.md) | Se aplicó absorción Beer-Lambert + cáusticas internas en `fs_diorama_jelly` y refuerzo del rim cálido de primer plano | `fd1ef1e` |
| 2026-12-12 | Softbody 3D v2: tendones 3D, muro fracturable y estanque | [Captura buceo en estanque](2026-12-12-softbody-v2-tendrils-water-fracture/capture-original.png) | [Revisión cáusticas y menisco de agua](2026-12-12-softbody-v2-tendrils-water-fracture.md) | Se añadieron tendones 3D (`StickyGel`), AO de mortero + musgo húmedo, cáusticas sumergidas proyectadas, absorción Beer-Lambert y menisco/espuma | `d84265c` |
| 2026-12-12 | Softbody 3D v3: campaña, puente rasgable, olas y vórtice | [Captura vórtice y gemelo](2026-12-12-softbody-v3-bridge-vortex-campaign/capture-original.png) | [Revisión halos radiales, vórtice helicoidal y Beer-Lambert](2026-12-12-softbody-v3-bridge-vortex-campaign.md) | Halos sin borde sólido, vórtice helicoidal cian-índigo con motas, cristal dorado en `GoalCore`, absorción exponencial Beer-Lambert multi-criatura y neblina de arco suave | `e722b10` |
| 2026-12-13 | Contacto viscoso, filamentos de despegue y estela en superficies | [Captura estela viscosa](2026-12-13-viscous-slime-contact/capture-original.png) | [Revisión contacto viscoso y charcos Beer-Lambert](2026-12-13-viscous-slime-contact.md) | Sin zancos en reposo (`len > NODE_RADIUS + 0,045`), esmeralda Beer-Lambert profundo sin anillos solapados ni aspecto lechoso, charcos finos y solidarios en balancín | `a2e6fad` |
| 2026-12-13 | Rediseño a montículo viscoso (`ooze`), puentes `HourglassStrand`, gotas `Teardrop` y moco con tensión superficial | [Captura montículo y charcos](2026-12-13-mucus-ooze-rework/capture-original.png) | [Revisión moco viscoso y tensión superficial](2026-12-13-mucus-ooze-rework.md) | Cero par de pelota de playa en modo normal, cúpula aplastada con reptación por cizalla, normales de menisco en espacio tangente con microburbujas y Beer-Lambert profundo sin brillos lechosos | `995580a` |
| 2026-12-14 | Auditoría multi-muestra (4 zonas reales en Vulkan) | [Lámina 2x2 real](2026-12-14-multisample-mucus-audit/samples-2x2-original.png) | [Auditoría 2x2 y contacto cercano](2026-12-14-multisample-mucus-audit.md) | Diagnóstico crudo: levitación sobre pincho central al aterrizar, «patas» rígidas en escalón, esquirlas picudas en túnel (`soften`), charcos con motas blancas ruidosas y decales flotantes fuera de cajas en `inflate` | Diagnóstico |
