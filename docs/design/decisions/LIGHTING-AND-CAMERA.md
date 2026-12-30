# Light first, then reconstruction, then the camera

**The choice.** Light reaches the picture in four steps, and every effect belongs to exactly one of them.

1. **The surface** says what a material is: colour, roughness, normal, glow, how much light a thin leaf passes.
2. **The light** adds the Sun, the lamps and one evaluation of the indirect light.
3. **Reconstruction** turns the drawn size into the output size.
4. **The camera** does what a lens and a film do; bloom and an eye that adapts are built. Then exposure, the tone curve and encoding.

[LIGHTING](../../plans/LIGHTING/DESIGN.md) and [POST-PROCESS](../../plans/POST-PROCESS/DESIGN.md) say how each is built. An
effect that fits two steps gets built twice, and the two then disagree.

**The rules that are easy to undo:**

- **A surface has one source of indirect light.** Ask `ambient_irradiance` and `indirect_radiance`, by position and pixel. A
  term that knows a direction better replaces the coarser answer. It is never added on top, or corners glow.
- **The sky is asked by direction alone.** `environment_diffuse`, `environment_reflection` and `ambient_source` describe a
  source at infinity. Water, cloud and other media read those. Bounced light changes what reaches a surface, not what the
  sky sends.
- **Camera effects come after reconstruction and enter no history.** Blur put before it gives the upscaler pixels whose
  motion is wrong, and each upscaler then smears them in its own way.
- **Exposure is one sample for each view.** Lens values may shape blur and never brightness, or a wide aperture darkens the
  game.
- **An effect a scene did not ask for costs nothing:** no pass, texture, binding or shader text.

**What a game decides, and the engine does not:** what is in focus, where one look gives way to another, which lamps are
lit, and any stylised filter.

**What is left out, and why:**

- **Light volumes and voxel cones** leak through walls. Probes that know how far they see do so much less.
- **Baked light that a scene must have.** An edit would wait for it. Bakes are allowed as an extra
  ([LIGHT-BAKING](../../plans/LIGHT-BAKING/DESIGN.md)).
- **A buffer of normals and roughness for the whole scene.** Tracing light per pixel would need a depth prepass for it.
  The forward pass already has three colour targets. [Custom surfaces](#what-a-custom-surface-keeps) store their own
  materials before lighting.
- **Blurred light under skin,** in screen space, because it too needs another colour target.
- **Clusters that change detail by themselves, and virtual shadow maps.** No scene has needed them. The first needs a
  hierarchy from the cooker and the second needs depth before shading.

## What a custom surface keeps

A game can supply up to 255 surface shaders. Each writes the material, motion and depth of its own pixels. One pass then
lights all those surfaces, so editing one shader need not compile the lights again. In the `Rgba32Uint` material image,
[the packing](../../../crates/thrum-render/src/synthetic/surfaces/kept.wgsl) keeps two 16-bit coordinates for the
material normal and two 8-bit coordinates for the face of the geometry. The latter leave room for the lamp bit and all
three weather bits. [The lighting pass](../../../crates/thrum-render/src/synthetic/surfaces/resolve.wgsl) needs both
directions. A glowing surface can have a material normal of its own, so neither the glow nor the normal is spare storage.

In December 2026 on an M3 Max we compared 8 bits per coordinate with a reconstruction of the former 10-bit precision.
These offscreen tests held the view and time fixed and preserved all 16 combinations of the four bits.

- On a curved shadow receiver, three of 63,337 pixels changed by one output level. At grazing light, 13 changed by at
  most five.
- At rain detail 1, rounding shifted narrow runoff streaks on a corrugated surface. Of 65,536 pixels, 5,780 changed by
  at least eight levels in one RGB channel, with a peak of 165. At detail 0.999 only 11 did.
- On the puddle surface, 250 eligible pixels crossed the 0.993 slope threshold for a hollow. Only 15 of those changed
  colour, each by one level. Changing that threshold would miss the runoff error.

Against an unrounded reference, 1,435 of 16,384 glowing pixels with an independent normal differed by at least eight
levels in rain. Taking six bits from each coordinate of the material normal reduced that count to two. The dry control
then changed by up to three levels. Keep the two 16-bit coordinates. The wet error remains.

The limit of 255 counts admitted programs. On the same Mac under load, all 36 first builds with new shader constants
on a prepared device exceeded 10 ms. The test kept the Metal cache. Assembly, module creation and pipeline creation
together took a median 222 ms. Module creation alone took a median 3.18 ms.
On the third run with the same sources 24 of 36 finished within 10 ms.
