# Use the hardware each device has, and keep one path that runs everywhere

**The choice.** Thrum builds separate paths for hardware that is worth it: Apple's tile memory, MetalFX, ray queries, mesh
stages. One **portable** path runs on every device. It is the fallback, and the reference that the others are compared with.
Designing everything for what all devices share lost, because it leaves most of a Mac unused. Letting Metal and Chrome become
two renderers lost, because a scene would look different in each and every fix would be made twice.

## Frame recipes

A recipe is one way to run the same frame graph on one family of device. There are two, chosen once for each device
(`crates/thrum-render/src/capabilities/recipe.rs`):

- **Portable** is what a device gets unless something asks for more. It uses ordinary stored targets and Thrum's own
  reconstruction. Chrome always runs it, and so do a 2D game and a 3D game whose look asks for no rays.
- **Apple tile** needs Metal, unified memory and transient targets. It adds memoryless targets, MetalFX and ray queries, and
  mesh stages when a launch turns them on. A 3D game made with the SDK gets it on a Mac that traces rays, with nothing set,
  and so does the sky fixture because the standard look requests ray queries for bounced light
  ([how a recipe is chosen](../../plans/APPLE-TILE/DESIGN.md#how-a-recipe-is-chosen)).

Desktop Vulkan would be a third recipe over the same graph. Quality settings scale work inside a recipe and never choose one.

## The rules

- **Ask the device once.** `DeviceCapabilities` is fixed for a device's life, and a pass never probes for itself, or two
  passes could disagree about one device ([C04](../CONTRACTS.md#c04-feature-composition-and-quality--f2)).
- **Every faster path has a fallback that is prepared before play,** and the scene reports which one it got and why. Most
  fallbacks draw the same picture another way, as a shader traces the light probes' rays where the hardware traces none. A
  few look plainer: the Sun's shadows come from maps. What a contact, a query or a digest says never depends on the path.
- **A faster path becomes the default only after it wins a [paired timing](../../PAIRED-TIMING.md)** of a whole frame on that
  device. Until then a scene or a launch asks for it. A gain in one pass can be lost elsewhere in the frame.
  The Apple tile recipe of an SDK game has no such timing on record: it came with the hardware's rays. The book's own table
  has Chrome, on the portable recipe, cheaper than the Mac in the same three scenes
  ([what the look costs](../../../book/light3d.md#the-look)), so this pairing is owed.
- **Hardware that wgpu calls experimental is opted into at launch** (`HardwareFeature` in `capabilities/hardware.rs`).
- **Every reconstructor reads [the same things](../../plans/APPLE-PRESENTATION/DESIGN.md#what-a-contribution-writes)** and
  hands on a `PreToneInput`. Add an upscaler to `Reconstruction` in `render_config/display.rs`, with TAAU prepared
  behind it. The passes before and after it stay the same.
- **Shaders are written once, in WGSL,** and a Mac can load them ready compiled (`capabilities/metallib.rs`). A shader
  written by hand in Metal would be a second copy to keep true.
- **Stay on wgpu.** Raw Metal joins a frame only in [the native segment](../../plans/APPLE-TILE/DESIGN.md#the-native-segment).

**What would change this.** Measured frames where wgpu's own overhead, and not the scene, is what misses the refresh. That
would justify recording a whole frame in Metal, which must then own its hazards, lifetimes, surface and recovery.

## What four views share

These choices bound the work as players join and separate. The paired tests used individual builds of the renderer
and rules worker on an M3 Max under load on 29–30 December 2026. They measure each change in isolation.
Display pacing and performance on a physical iPhone remain unmeasured.

### Scratch textures

Finish reading one pane's scratch textures before reusing them for the next pane in that frame. Match the complete
[texture descriptors](../../../crates/thrum-render/src/graph/scratch.rs) after the graph has worked out their lifetimes.
Merging usage flags could force a memoryless target to have backing storage. Keep two independent sets for the two frames
that can be in flight, and give a capture, a replacement and another world their own sets.

With four 640 × 360 panes, two frames requested 7,372,804 backed scratch bytes in place of 29,491,216 with private sets.
That excludes driver padding, the outputs and memoryless depth. All 12 output pairs matched byte for byte. The two
frames' GPU pass times overlapped in 240 of 540 runs at the renderer's submission pace and 243 of 600 with commands
recorded ahead. Median overlap was zero in both. The change in total GPU time fell within the variation between repeats
of the same build.

### Instance uploads

Pack active parts separately for the world and for visual overrides. Moving a row must preserve the identity by which
a camera finds its visibility and previous transform. Reusing the logical slot for a new generation must lose that
history. The [uploader](../../../crates/thrum-render/src/synthetic/upload.rs) sends at most 64 runs of rows. If more are
needed, it writes across the narrowest gaps first. It can turn the remaining 64 writes into one if that adds at most 4%
to the bytes and at most 2 KiB on average per write saved. A few edits far apart keep their separate writes.

Of 16,384 slots, 9,216 changed each frame. With logical slots scattered, the median write count fell from 64 to one and
the median payload rose from 3,044,352 to 3,145,536 bytes. Colour and motion matched. Packing and writing together saved
1.58 to 1.91 ms of CPU upload time at the paired median across direct draw, frustum and occlusion tests. Scattering
still cost 0.45 to 0.67 ms against the same code with ordered slots. No change in total GPU time was resolved.

### Light probes

Nearby players share an update. For separate groups [the pool](../../../crates/thrum-render/src/synthetic/shadow_pool.rs)
divides the ordinary budget into steps of 500, 1,000 or 2,000 probes and rotates turns when there are too few steps.
Mac Metal doubles the allowance for multiple groups. At the 2,000 setting, four distant players each get 1,000 there
and 500 elsewhere. Filling after a change costs extra. With four 128 × 128 views the median cost of going from 2,000
updates to 4,000 was about 0.5 ms per display, both with hardware rays and with a shader. Ten pairs timed through
completion give a sense of the cost. There was no repeat control to separate it from noise.

### Rules workers

The [native host](../../../crates/thrum-game/src/game/crew.rs) counts performance cores on Apple devices and reserves
two for the caller and presentation. If it finds two or fewer or cannot read the count, it requests no helpers.
Web games also get none. Two games side by side [split the helpers](../../../crates/thrum-core/src/sim/runtime/executor.rs).
Four views of one world share one budget. The operating system chooses the cores.

With ten performance cores and four views, eight helpers beat serial rules on the two heavy workloads. Twelve gave
no clear further gain. At 16,384 pursuers, drawing the last published world while the worker stepped the next saved
a median 1.16 ms over stepping then drawing, with a 95% interval of 0.82 to 1.41 ms. Every final world digest matched.
This timed CPU work alone. The 95th percentile showed no reliable gain, and some steps still took over 8.33 ms.
