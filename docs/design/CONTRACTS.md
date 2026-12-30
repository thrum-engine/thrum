# Shared engine contracts

These are the rules two or more crates must agree on. They let a game trust that one tick is one whole change to its
world, that the picture shows a world that existed, that a save or a recording opens again, and that four players see
the same match. Break one and each crate still passes its own tests while the game goes wrong.

[Where things live](../plans/ARCHITECTURE.md) maps the crates, and `.config/architecture.toml` says which may use which.
A rule that only one crate needs belongs in that crate or its design. Change a contract here together with its producers
and consumers, and read the named file first: where this page and the code differ, the code is right and this page needs
the fix. The words after each dash in the headings are old module codes, kept because other documents link to them.

## The shape

[Game::compile](../../crates/thrum-game/src/game/host/compile.rs) consumes the builder once. The result
separates reusable `Arc<GameDefinition>` declarations from a launch. A new seed, peer or editor preview
gets fresh mutable state. A name resolves against the compiled catalog, even after the loader returns.
The [owner map](../plans/ARCHITECTURE.md#a-tick-and-a-picture) links the private declarations.

| Owner | Decision | Hand-off |
|---|---|---|
| `GameDefinition` | Which declarations, actions, actors, assets, rules and frame callbacks exist | Immutable recipes shared by runs |
| `RunSession` | Which input may advance, what a recording means, which outputs are final | Checked input to one world, receipts to the originating callers |
| `WorldRun` | Whether the complete ordered tick commits | An endpoint, its outputs and a publication when a page is available |
| `Presentation` | How the published pair looks and sounds to each viewer | Display data, viewer requests and listener values |
| `LiveHost` | When to prepare, drive and replace the active host | Prepared scene work, platform events and submission acknowledgement |

`thrum-core` owns the column store, history and publication leases. The physics step writes bodies and
contacts in the game world. Animation evaluates poses on the CPU. The cooker publishes a product set,
`thrum-asset` reads it and `thrum-asset-gpu` holds uploaded leases. The hardware and camera lifetimes
are separate under C06 and C07. The platform owns windows, surfaces and replacement of a lost device.
The network admits ordered input to the match, while the session owns save and replay decisions.

## C01 Identity, units and coordinate frames — F3 with W1

- **Identities are different types because they live for different times** (`thrum-core/src/ids.rs`).
  - `StableId` (128 bits) names an authored or lasting thing. `ActorId` and `PeerId` name who controls and who is
    connected.
  - `Handle` is a world epoch, a slot and a 64-bit generation. It names something only in the world that made it. A slot
    whose generation runs out retires permanently in [the column world](../../crates/thrum-core/src/sim/column_world.rs).
    An old handle can never name a new entity.
  - `WorldEpoch` is new for every constructed world, and the host supplies it.
  - Content is named by its BLAKE3-256 hash (`thrum-asset/src/hash.rs`). A rule set is named by `RuleSetIdentity`, which
    includes a fingerprint of the compiler and the shipped sources and is the same on every target (`thrum-build-id`).
  - Never save, send or cook a handle, a row number or a GPU slot: store the `StableId`. Order in an array is not
    identity.
- **Units and axes.** Metres, seconds, kilograms and radians. Right-handed, +Y up, which is glTF's own convention, so
  the cooker imports without converting (`thrum-cook/src/mesh.rs`). A 2D scene has X right and Y up.
- **Rule numbers are exact.** Rules use `profile::Number`: binary32 with add, subtract, multiply, divide, square root,
  rounding and comparison only (`thrum-core/src/profile.rs`). There is no platform sine or power, because those differ
  between a Mac and a browser and one different bit spoils a match. Hash maps, clocks, threads and atomics are refused
  for the same reason. `scripts/sim2d_profile.py` holds every `rule_package` in `.config/architecture.toml` to it: each
  carries an exact copy of `.config/sim2d-profile/clippy.toml` and may not suppress a lint. Fixed point lost: it adds
  overflow rules, a slower divide and a conversion at every page read, for a guarantee these operations already give.
- **3D queries accept coordinates within 32,768 units on each axis** and refuse the rest (`DOMAIN_BOUND`,
  `thrum-sim3d/src/shape.rs`).
- **The renderer works near the camera.** Extraction keeps the view origin as `f64` and gives the GPU `f32` positions
  relative to it (`thrum-render/src/extract.rs`). A position that cannot be represented is dropped and counted.
- **Reparenting promises a bound.** `keep_world()` keeps a child where it stood to one part in 2^17 and refuses, with
  nothing changed, a parent scale outside 1/10,000 to 10,000 or a result past that bound (`thrum-game/src/transform.rs`).
  Scale is one number, so a parent can never shear its child.

## C02 Time and committed state — F1 coordinator, W1 world

- **A tick commits whole or not at all.** A tick prepares, validates and commits (`thrum-core/src/sim/runtime.rs`). A
  refusal leaves the world, the tick number and the published pages as they were. A panic during commit poisons the
  runtime until a full restore, because half a tick is not a state anyone can reason about. A system reaches only what
  it declared, and creating or removing entities needs its own permit.
- **The clock never runs away.** `TickClock` (`thrum-core/src/clock.rs`) defaults to 60 Hz, at most four ticks a call
  and eight queued. Past that it is `Overloaded`: it refuses the due ticks, counts them and waits for an explicit
  resume. Dropping time silently would mislead anything counting ticks; unlimited catching up makes a slow frame slower.
  Pausing throws away the part-tick.
- **A leased page never changes.** `SnapshotRing` keeps a bounded set of pages. If they are all
  leased, the tick can still commit. Count the skipped publication and merge its dirty words into the
  next page. Keep structural changes separate. A reader retaining data beyond the ring's working
  lifetime can detach its own copy. A skipped picture cannot clear an unpublished change.

- **A pair of ticks is safe to blend only when it says so.** `PublicationPage` (`sim/publication.rs`) carries its
  timeline, its previous page and `pair_valid`. Restoring or rewinding starts a new timeline, so the same tick number on
  two timelines is two different things: compare the epoch, the timeline and the tick (`SourceTick`). When a slot is
  reused, its despawn comes before its spawn.
- **Presentation time is separate.** `EffectTime` (`thrum-render/src/features/effect/state.rs`) gives every effect the same
  clock:
  - `alpha`, 0 to 1, blends the two published ticks. `display_phase` may run past the newer tick by up to 50 ms, for
    looks only.
  - An effect with a closed form samples `(tick − 1 + alpha) × tick length` (`display_seconds`, `thrum-sea/src/lib.rs`).
  - Nothing in presentation counts drawn frames as time or advances the world.
- **One owner steps a world.** [The session](../../crates/thrum-game/src/game/session.rs)
  admits a checked input. On a [rules trip](../../crates/thrum-game/src/game/play/hosted/rules.rs) it
  lends the world and output buffers to one worker. A different game cannot collect that result.
  Interactive native solo play can use a worker when measured rules time reaches 2,083 μs a tick.
  Light work stays inline. The match host supplies the match clock.
- **A picture may arrive between two ticks.** The driver reads the last published pair even while
  the world is away. Derive `SourceTick` from the committed page. Paused animation time cannot name
  that page. Advance held controls and display time once per displayed picture. Apply accepted viewer
  requests to the right player's controller after returning borrowed input.
- **A branch changes every reader.** Rewind each viewer's event cursor against the retained prefix.
  Replacing the baseline also resets the lost counts. Drop requests and camera effects from the old
  branch. A prediction correction can keep an effect the player has already seen.

## C03 Authority and interaction ordering — W1 and P3/P4/P6

- **Rules are the only code that changes the world.** A frame function reads the world as shown and writes only what
  belongs to its screen. To affect play it sends input like a player does.
- **A rule boundary admits physical facts.** Keep authored rules sequential. Resolve a writable
  projection against the declared column, journal its touched rows and retain their prior values.
  Use the checked scalar or batch through reservation and application exactly once.
  [ColumnWorld](../../crates/thrum-core/src/sim/column_world.rs) keeps typed storage and `WorldUndo`.
  Preserve spawn order, parent changes and motion paths across a refusal. A rule can parallelise
  disjoint rows through the shared crew. Observed faults belong to the invocation that failed.
- **One writer for each transform.**
  - One physics step a tick resolves bodies and contacts (`thrum-dynamics3d/src/step.rs`). A rule moves a kinematic body
    by setting its velocity; it pushes others and is not pushed. Nothing advances a body again for a camera, a frame or
    an inspection.
  - Contacts and sensor overlaps are world state, because the next step starts from them. The game keeps `Contacts`
    among its resources, or a digest, a rewind and a joiner miss them. The collider index is rebuilt from the bodies
    every tick and is never saved. Queries read the same shapes the step used, at a named tick.
  - The step works in identity order, so its result does not depend on storage order. It checks every body and limit
    before it changes anything (`StepError`).
  - Each contact event has an identity made from the tick, the pair and the kind. A frame can be drawn twice, so sound
    and effects use that identity to act once.
- **Animation follows motion.** `thrum-animation` works the pose out from the motion the world committed. It never moves
  the body, and a clip that carries travel or turning is refused when it is bound to its skeleton (`Clip::bind`,
  `thrum-asset/src/animation/rig.rs`). If the clip could also move the body, the two positions would disagree at the
  first wall.
- **Quality never changes play.** No visual setting may change a contact, a query answer or a digest.
- **Answers that arrive late name their question.** A water query carries its body, the body's generation, the tick it
  was posted on and the tick it is for (`thrum-water/src/query.rs`). A receiver checks them and has a fallback for a
  missing answer.

## C04 Feature composition and quality — F2

- **A device is described once.** [DeviceCapabilities](../../crates/thrum-render/src/device.rs) is fixed for a device
  generation. Preparation chooses a path from it, and recording a frame never probes the device.
- **Every host declares its hardware.** [HostApp](../../crates/thrum-app/src/host.rs) carries scene
  kind, hardware requests, tile preferences and EDR support. The same recipe applies to first launch,
  recovery and replacement. A zero-sized or background iOS surface cannot admit a foreground submission.
- **A request and a preference differ.** An explicit request the device cannot meet is refused by name. A preference
  falls back to a prepared path and keeps the reason (`capabilities/recipe.rs`). There are two recipes: `Portable`,
  which runs everywhere, and `AppleTile`, which needs Metal, unified memory and transient storage.
- **Every method records what was asked, what was chosen and why.** Ray structures, ambient occlusion, Sun shadow and
  bounced light each have one selection, made when the scene is prepared: asking for `Probes` without ray queries gives
  probes whose rays a shader traces, and the reason. Only one ambient occlusion method runs, because two would darken a
  surface twice.
- **Hardware that is experimental in wgpu is opt-in at launch** (`capabilities/hardware.rs`): mesh stages, ray queries,
  Metal shader libraries and pipeline archives. A path earns a default by a paired measurement ([the hardware-native
  decision](decisions/HARDWARE-NATIVE-ENGINE.md)).
- **Quality knobs are declared, not discovered.** A `QualityKnob` (`resources/quality.rs`) has a name, an effect, a
  range and the history it invalidates. An unknown name or a value out of range is refused, and changes land at a frame
  boundary.
- **The governor spends only prepared choices.** `governor.rs` works to 85% of the display interval. Three consecutive
  frames that the graphics chip takes longer for move one step down, part by part in the look's order, and the drawn size
  never goes under two thirds of the display's. A frame that a thread or the display holds up costs no quality. Going back
  up needs sustained headroom, and heat sets a floor. It never touches the simulation.

## C05 Assets, streaming and retirement — F4 with W2, V1 and P7

- **A cooked store is immutable files behind one pointer** (`thrum-asset/src/store.rs`, `head.rs`). Files are named by
  their hash. `HEAD` is 64 bytes, names a manifest and is replaced atomically. A reader sees the old set or the new one,
  never a mix, and needs no lock.
- **Cookers take turns; games only read.** `thrum-cook/src/cas.rs` locks a file for each cycle, so any number of tools
  can have one store open, and what one cooks the others find. A shipped game does not link
  `thrum-cook`: `scripts/repo_check.py` reads what each one is built from.
- **A cook key names everything that shaped the output** (`thrum-cook/src/cooker/identity.rs`): library versions, the
  container format, the recipe version, the settings and every input's path and hash. Change what a cook writes and its
  recipe version must change, or old output is served as new. That version is the digest of the recipe's golden outputs.
- **The container** (`thrum-asset/src/container.rs`) is little-endian with sections on 64-byte boundaries. An unknown
  format is refused, never guessed at. Images and volumes are KTX2. Vertex numbers and index order belong to the
  product, so a baked map or a row that refers to them carries the product's hash. A new fact about a product is a new
  section and a new recipe version. Don't put a version or spare fields inside a record: the format, the section sizes and
  the cook key already version it, and the GPU reads some records as they are.
- **Live replacement is all or nothing.** `thrum-asset-gpu` owns every upload. A whole publication switches at once,
  after its copies are submitted. If one product is malformed the publication is refused and the last good set stays on
  screen. A borrowed product carries a device generation and a serial; a consumer rebuilds its bindings when either
  changes ([leases](../plans/CONTENT-LOOP/DESIGN.md#a-borrowed-texture-is-a-lease)). Code that reads a product on the
  CPU for rules pins its `portable_hash` and never follows `HEAD`, or a live edit would change a running world.
- **A browser trusts nothing it downloads.** It checks every file against its hash (`thrum-asset/src/remote.rs`).
- **Baked light is made on request and states what it covers** (`thrum-lightbake/src/coverage.rs`). Dynamic is the
  default, an unknown dependency counts as dynamic, and highlights and reflections are never baked.

## C06 GPU execution and lifetime — V1

- **Device, scene and camera have different lifetimes.** [DeviceContext](../../crates/thrum-render/src/capabilities/context.rs)
  holds generation-wide limits and shared allocations. [RenderWorld](../../crates/thrum-render/src/runtime.rs)
  owns a prepared scene. Each `RenderView` keeps a camera's targets, exposure and history. Pool compatible
  temporary graph resources by flight slot. A different in-flight slot cannot overwrite them. Drain
  pending work before retiring a scene. Refuse an extent prepared for a displaced owner, even when the
  replacement declares the same passes.
- **The offscreen inspector owns its cameras.** The [MCP host](../../crates/thrum-game/src/game/play/mac/dev_session.rs)
  opens its own renderer. [Its views](../../crates/thrum-render/src/history.rs) use the inspected seat's
  appearance and separate temporal histories, even at the same size on the same device. Keep this identity
  through a scene change and a diagnostic draw. [Pixel attribution](../../crates/thrum-game/src/game/play/hosted/pixel.rs)
  can run the inspector's own presentation callbacks. Never run it on a player's display.
- **Submission makes a prepared product available to other scenes.** A device can keep
  [pipelines](../../crates/thrum-render/src/device/reuse.rs) with complete descriptors and
  [cloud textures](../../crates/thrum-clouds/src/noise_product.rs) baked from the same recipe.
  A candidate can use its own work before submission. Discarding it gives another scene no claim
  on that work. Replacing the device closes the old generation even if the driver reported no loss.
- **Each feature declares its complete contract.** `RenderFeature` separates shared work from its
  associated `ViewState`. Name every `FeatureCapabilities` field. A flat `FeatureTable` admits one
  member per exclusive role, including water. A refused post must leave the accepted entry available.
  Advance a view's history only on the submission that accepts its work.
- **The renderer owns the frame's submission,** and records every pass into one graph. A contribution never owns the
  device, the queue, the lighting mode or the frame clock (`thrum-render/src/features/entry.rs`). Preparation and tick
  work are separate submissions, and tick passes do not depend on a view.
- **A pass declares what it touches** (`graph.rs`): the resource, the range and the kind of access. The graph derives
  the order and refuses an uninitialised read, a conflicting use or a pipeline that is not ready. Temporary resources
  that do not overlap in time share memory. A write must cover the whole range it declares, or a later pass reads stale
  memory as valid.
- **Recording is not publication.** A contribution commits its state only in `submitted`, called once for each encoder
  that was submitted and never for one that was dropped. Advancing while recording breaks every history at the first
  skipped frame.
- **Two frames are in flight** (`IN_FLIGHT`, `runtime.rs`). A resource is released only when the GPU has finished with
  it. Nothing in a live frame waits for a readback: answers come a tick or more later, or not at all.
- **GPU times are resolved in a later submission,** once the frame's own has finished (`resolve_if_ready`, `timing.rs`).
  Resolving in the frame's submission saves one, and gave stale or zero end times on Metal while the picture stayed right
  (M3 Max, November 2026).
- **A lost device is replaced, not repaired.** Each device has a generation (`capabilities/device.rs`). The shell opens
  a new one, uploads again from the same store and installs a complete replacement, while the world, the controls and
  the chosen content carry on (`runtime/device.rs`).
- **The records Rust and WGSL share** use revision 2. In [the renderer ABI](../../crates/thrum-render/src/abi.rs),
  `MaterialRecord` is 96 bytes, `InstanceRecord` 192 and `ViewRecord` 240. A material field has one
  [shader declaration](../../crates/thrum-render/src/records/material.wgsl). Match it in the renderer and in
  [the cooked record](../../crates/thrum-asset-gpu/src/records.rs). Check both the
  [ordinary placement](../../crates/thrum-asset-gpu/src/draw.rs) and [per-model](../../crates/thrum-asset-gpu/src/draw/model.rs)
  writers. `tests/wgsl_records.rs` in both crates compares sizes and offsets. Check a distinctive value through
  each writer as well, since layout checks alone cannot tell when a writer leaves a field empty.
- **Logical identity survives packing.** An instance's `ids[0]` is its `LogicalPartId` for ownership,
  motion and picking. A compacted draw row can move. In `ids[3]` the low 23 bits are the motion
  generation, with zero inactive. The next eight select the audience. Bit 31 identifies the canonical
  part. A GPU token can wrap. Keep the 64-bit simulation generation for C01.
- **A pixel belongs to the view that drew it.** Keep the [row descriptions](../../crates/thrum-game/src/game/play/hosted/picked.rs)
  for that request. A successful answer must match the request and its source tick, timeline and
  epoch. Describe the old picture even after a slot is reused. Check whether the entity is still
  live before offering a mark.
- **Portable ceilings apply independently to each shader stage.** Sum the declarations across groups
  and array entries. Admit at most 12 uniform buffers, 16 sampled textures, 8 storage buffers and
  16 samplers. Select typed source modules before assembly. Check the combined program with Naga
  and keep each entry used to reach play below 40,000 expanded operations. Exercise
  [the composition checks](../../scripts/cargo_cases.py) and [the actual first visit](../../site/first_visit.mjs).
- **The scene uses four bind groups:** view, light and environment, materials, instances. That is all a portable device
  has, so a new lighting input goes in group 1. A missing texture reads as white, or as a flat normal, so a factor alone
  gives the right result.

## C07 Render scene, views and temporal data — V2 with P4/V3/V4

- **Viewers share a publication.** Keep the player identity, event cursors, input, dressing and camera
  history with each viewer. A split can use up to four local panes. Cull per eye after evaluating the
  pose. Include the audience in solid and model draws. A scaler is identified by view and extent.
  Reset history when a camera misses the frame it would need as its predecessor.
- **An authored camera has a name.** `View3d` declares the camera, extent and cadence for a monitor
  or mirror. The material names the view. Keep this identity separate from the local seat and from
  a transient reflection request. A continuously updated monitor must leave a turn for a slower
  camera when both are due. Pick the submitted pane before interpreting the local pixel.
- **Depth is reversed.** `Depth32Float`, cleared to 0, nearer is greater. Scene colour is `Rgba16Float`
  (`thrum-render/src/render_config.rs`).
- **Motion is where the pixel was, minus where it is,** in render pixels from the top left, without jitter
  (`motion_vector`, `synthetic/forward/opaque_output.wgsl`). A pixel with no valid past writes 65,504 in both channels
  and reactive 1. Anything that draws opaque pixels writes motion the same way, or it smears.
- **Jitter** is a 32-step Halton sequence that advances only when a frame is submitted (`synthetic/view.rs`).
- **History belongs to one `HistoryKey`** (`history.rs`): view, provider, output size, device generation, and the
  content, profile, origin and correspondence epochs. Change any and history starts again. A change of render scale
  alone does not. Submitting on the one queue is what accepts a sample. Waiting for the GPU to finish first lost: with
  two frames in flight, history would reset constantly. An error that shows up later takes the lost-device path, which
  resets every history.
- **A new object has no past.** Extraction marks each row's history as valid only when the same identity was in the
  adjacent tick (`extract.rs`). A row marked invalid holds its current position and must not be reprojected.
- **One reconstructor is chosen when the scene is prepared:** none, the engine's own, MetalFX or a reference. No effect
  adds a private upscaler. A 2D scene runs at output size without one.
- **A transient reflection has a declared slot.** Its request (`features/views.rs`)
  lasts for one recording, cannot exceed the slot's size, sits on the vertical through the main camera and keeps no
  history. Cull from the reflected eye. A player can see their own body in water even when the
  first-person camera omits it. Material inputs, clip coverage and depth must agree on every visible pixel.
- **Exposure is worked out on the GPU and stays there** (`synthetic/exposure.wgsl`). It is fixed, or metered from the
  light falling on level ground: `EV100 = log2(0.4 × lux) − compensation`, clamped, with gain `2^−EV100 / 1.2`. An
  optional low-light key leaves dim scenes darker than that. Colour is stored multiplied by a storage scale, so readers
  use that frame's exposure sample and rescale history when the scale changes. There is no meter that reads the
  picture's own brightness.
- **Order at the end of a frame:** reconstruct, then camera effects such as bloom, then exposure and the tone curve,
  then output encoding.

## C08 Light, materials and transport — V3 with E1 and V4

- **Author materials once and light them together.** Up to 255 material shaders write `MADE_FORMAT`
  without group 1. One fullscreen `shaded_lit` pass resolves the shared lighting. The geometric
  facing uses two eight-bit components, leaving four bits for flags. Preserve the material normal.
  Check curved shadow receivers and wet slope thresholds in addition to packing round trips.

- **Light has real units.** Colour is linear Rec.709 with a D65 white. The Sun is in lux on a surface facing it, ambient
  light in lux over the hemisphere, lamps in candela, and background and emission in cd/m². A lamp falls off with the
  square of distance, faded to zero at its radius (`synthetic.wgsl`, `local_irradiance`). Heat is a separate quantity
  and is never derived from lux.
- **One surface formula** (`synthetic.wgsl`, `direct_brdf`): Lambert diffuse with GGX, height-correlated Smith and
  Schlick, reflectance 0.04 for non-metals and a roughness floor of 0.045. Factors multiply texels. Energy lost to
  repeated bounces inside a rough surface is not given back. Leaves, cloth and paper add a transmitted lobe on the far
  side and take it from the near side, so a thin surface never returns more light than it receives
  (`synthetic/translucent.rs`).
- **Occlusion darkens ambient light only.** It is the material's factor times the texture's red channel, so a factor of
  0 removes all ambient light. That is the reverse of glTF's `occlusionStrength`, where 0 means no occlusion: convert,
  never copy. Darkening direct light or emission would count a shadow twice
  (`synthetic/forward/material_lighting.wgsl`).
- **Each path from a light to a surface has one owner.** An opaque contribution adds a vertex entry to the scene's
  shader and uses the scene's fragment entry, which ends in `opaque_radiance`, so a new light reaches models, terrain
  and plants together. The far field is asked for through `ambient_irradiance` and `indirect_radiance`. A probe volume
  replaces that answer; it does not add to it. The screen-space bounce adds only light from nearby surfaces.
- **The scene recipe selects the shader operations.** `features/programs.rs` assembles each program from a
  `SceneVariant`. The forward pass (`synthetic/scene_source.rs`) takes one provider for each selected operation.
  A contribution can supply `fetch_material` through `SceneShaderConfig::material_program`. Change an operation's
  signature with its providers and validate every affected variant.
- **Haze and cloud combine near over far:** transmittances multiply, and the far part's light is dimmed by the near part
  (`thrum-clouds/src/layer/transport.wgsl`). That holds only where the parts do not overlap. Where cloud and air share a
  stretch, one march works out both.
- **Atmosphere, cloud and shadow are applied once.** The environment library (`atmosphere/products.rs`) supplies sky,
  haze, Sun light and reflections to every consumer. `EnvironmentFrame` carries both the raw Sun above the air and the
  Sun at the camera, so code that does its own transport starts from the raw one. The usual mistake is to multiply in
  haze the library already applied.
- **Bad numbers stop at the store.** Colour that is negative or not a number becomes zero, and the result, infinity
  included, is held within half-float range as it is written (`synthetic/forward/opaque_store.wgsl`), because one bad
  pixel spreads through every later blur.
- **Tried and failed: reflecting a hidden normal.** A smooth normal can point away from the camera on a visible face.
  Reflecting it about the view flips slopes that face the Sun away from it when you look into the light. It is lifted
  just onto the visible side instead (`material_lighting.wgsl`).

## C09 Environmental fields and physical exchange — E1 with P3

- **Water is shared by its causes, not its samples.** The world holds what makes the water move: the map, the forcing
  and the events. Each machine works out its own surface ([how](../plans/WATERS/DESIGN.md)). Sending heights or saving GPU
  textures lost on size. Two devices' water agrees to the eye and not to the bit, so nothing a match's digest covers may
  depend on a GPU water answer.
- **One map says what water is where** (`thrum-water-model/src/map.rs`): body, level, current, bed and shore. Drawing,
  floating and foam read the same map. Its coordinates are metres in x and z. A river is solved once, before play, into
  a chart the map reads (`thrum-river-model`).
- **A body that floats uses answers from the past.** GPU water answers arrive a tick or more after they were asked for.
  Each names its tick, and one that is too old is dropped (`thrum-water/src/query.rs`). A caller handles "unavailable"
  rather than treating it as dry.
- **Rain is an exchange with a ledger** (`thrum-rain-model/src/interval.rs`). A `RainInterval` covers exactly one tick
  and says how many kilograms fall on a square metre each second. The same interval twice is a harmless duplicate. A
  different one for the same tick, or a gap, is refused with nothing changed. Rain caught by leaves is taken from what
  reaches the ground, so no water is made. A dry interval still advances the cursor.
- **Missing is not zero.** A weather provider that has no answer says so, and only a valid zero means dry
  (`thrum-cloud-model/src/front/precipitation.rs`).

## C10 Persistence, reproducibility and authored operations — P7/F3/T1

- **Four records do four jobs, and none can stand in for another.**

| Record | Holds | Opens in |
|---|---|---|
| Save slot (`thrum-game/src/save.rs`) | what the game chose to keep | later versions of the game |
| World image (`thrum-core/src/sim/runtime/image.rs`) | every component | the same rule set only |
| Recording (`thrum-game/src/game/recording.rs`) | the start and each tick's inputs | a build that still accepts the inputs |
| Published page | what a picture needs | this run only |

- **A save outlives the code that wrote it.** Its 36-byte header is the magic `THRUMSV1`, a version, a layout identity
  and a checksum. A payload is at most 64 KiB unless the type says otherwise. The game reads older versions. A save from
  a newer version is reported as `Newer` and never decoded. Report unreadable data and arrange to
  keep the old bytes aside on replacement where durable storage is available.
- **A save belongs to a confirmed tick.** Capture without changing the world. The native backend
  writes beside the destination, flushes and renames. The browser reports asynchronous completion.
  A newer failed write exposes the last durable version even if success and failure arrived between
  polls. A match guest cannot drain speculative checkpoint requests. Confirm its local profiles against
  the confirmed world.

- **A world image is exact or refused.** It carries the rule set's identity and loads only into a fresh runtime of the
  same rule set. Matches use it for joining and repair. Both the original `THRWIMG1` layout and the compact
  `THRWIMR1` layout retain every generation, structural tick, change tick and the exact stack of free slots.
  With at least 64 empty slots the writer records runs of equal vacant slots and change ticks, the ordered free
  prefix and the gaps between component values. The reader bounds each run by the remaining capacity before
  expanding it into budgeted storage. Live scans can shrink after a despawn without shortening the image or digest.
- **The digest is the test of sameness.** `world_digest` covers the tick, every component, the entity slots and the
  resources the game passes in. A component without a portable encoding makes the digest and the image fail by name.
  One of the engine's own that no entity holds is left out, so the engine can gain it or change it.
  Presentation is not in it.
- **World digest epoch 2 fixes the names of engine data.** The one change from epoch 1 replaces Rust paths and
  declaration text with `thrum::<Item>` or `thrum::__internal::<Subsystem>::<Item>`. An engine derive gives
  `#[thrum_schema]` the stable name and the original module for reading former saves. A game's `Data::SCHEMA`
  keeps its module and semantic shape so two modules can both declare `State`. `SCHEMA_ID` also covers field types.
  SDK steps register their public names before streams and counters are derived. Peers must agree on the epoch.
  A recording start or reload shape carries the epoch. An older one without the tag selects epoch 1 for that
  world, including the column registry, resources, offers and commands. Unknown epochs fail before playback.
  Keep the [digest and slot tests](../../crates/thrum-game/src/data/identity.rs) fixed when moving code.
- **A save uses `SAVED_ID`.** The live schema and the save layout are separate. A game's source module, field
  visibility and comments do not enter the current layout. Only the fallback reader uses the old declarations in
  `FORMER_LAYOUT`. The current `Id<T>` layout is independent of the content type's source path.
  An older layout that included the path can still be read under that path. Migrate it before moving
  the type. The payload, the `THRUMSV1` header format and the image field order stay fixed.
- **A recording replays under changed rules too,** but compares digests only under identical ones.
- **Playback owns its cursor.** A clock step and a tool step consume the same recorded input. Refusal
  or the end of playback holds that position until an explicit transition. A finished headless
  `play_run` hands the game back for live use. Revalidate a carried field edit against the admitting
  world before advancing the cursor. Save the intent while waiting.
- **Authored source lives in ordinary files.** Recheck the accepted source and products before a live
  replacement. A failed trial preserves the active edition. Keep the local control token out of public
  page URLs. Reject a foreign origin. Installation and cleanup of a displaced export are separate outcomes.

## C11 Input, audio and UI lifecycle — P1/A1/U1 with F1

- **Rules read named actions, never keys** (`thrum-game/src/input.rs`). Keyboard, pointer, touch and controller all end in
  the same action, and an online action takes the same route as a local one. Held axes last until they change. An action
  happens once, in the tick that admits its frame.
- **The interface has first refusal** (`thrum-ui/src/input.rs`). A contact belongs to one owner from press to release.
  Hits are tested against the layout of the last submitted frame, so a player clicks what they saw. A modal scope
  releases what the game was holding. Losing focus cancels contacts, or a key sticks.
- **Sound has its own clock.** The output pulls 48 kHz stereo from the mix (`thrum-audio/src/mix.rs`). The game sends
  commands through a queue with a fixed size, and a pull takes no lock and waits for nothing. Samples are pinned by
  leases and freed by the game's side, never during a pull.
- **Listeners share one world sound.** Consider the local listeners before selecting a world occurrence.
  Keep each listener's room and position distinct. Accept a viewer's local feedback for that viewer.
  Repeated presentation of the same event cannot replay it.
- **An interruption does not replay the past.** Each stretch of output is an epoch. A one-shot that had not started when
  its epoch ended is reported as `Interrupted` and is not played late. Emitters and music resume from the current state.
  Every play reports a `Fate`, so a silent sound has a reason.
- **A place's echo is said, not measured.** The game describes it, no scene geometry enters the mix, and a mix without
  one gives the same bits as before ([sound](../SOUND.md)).

## C12 Budgets, evidence and acceptance — T2 with all owners

- **Errors are typed, and a refusal changes nothing.** Each boundary has its own error type that names what was wrong.
  Check everything, then commit. Bad game data is refused where it enters. A bad visual is dropped, counted and drawn
  without, because a missing leaf must not stop a tick.
- **Every queue, pool and message has a limit chosen in advance,** and reaching it is refused or counted, never silent.
  The crate that allocates owns the limit. Also: 128 MiB for a recording (`thrum-game/src/game/recording.rs`), 65,536 bytes
  for a reliable message and 1,000 for a datagram (`thrum-transport/src/link.rs`), and 4 MiB by default for the world
  image a joiner gets (`thrum-network/src/session/protocol.rs`).
- **Unsafe code is denied** across the workspace (`Cargo.toml`). An exception carries its reason where it stands.
- **Watching must not change what is watched.** A capture copies a frame that was submitted in the ordinary way, and
  never advances the world (`thrum-render/src/runtime/submitted_capture.rs`). It records which tick, timeline and
  fraction it shows. A capture proves the picture and not the speed; [capture](../CAPTURE.md) says how to take one.

## C13 Network authority and replication — N1 with F1/W1/P6

- **A match shares inputs, not state.** The host collects each tick's inputs, commits the tick and only then sends the
  set it admitted. Every machine steps the same sets with the same rules (`thrum-network/src/session/protocol.rs`). This works
  because rules are exact (C01), and its cost does not grow with the number of entities. Sending changed state to each
  player lost: it needs a second description of the world and grows with it ([sessions](../plans/SESSION/DESIGN.md)).
- **Joining needs the same rules.** A peer whose protocol or rule set differs is refused before it plays. A joiner gets
  a world image, then the sets since. An edit names a position among the
  [shared settings](../../crates/thrum-game/src/settings.rs). Include their names and schemas in
  declaration order in the match identity. Two games can hold the same resources and give
  different ones controls.
- **A mismatch is repaired whole.** Every 30 ticks, by default, a peer reports its world digest. If it differs, the host
  records which parts did and sends a new image. After three repairs with no steady minute between them the peer is
  closed, because an image will not cure its fault. Limits counted in ticks last as long at every tick rate.
- **What the host does with an input.** The binding of peer, connection and actor is checked before anything else.
  Frames for a tick that has passed are lost. When a frame is missing, axes hold for up to 30 ticks by default and then
  go neutral, and no action is invented. Ordered commands arrive exactly once and in order. The sender learns whether
  each one was committed, refused, not committed or, after a broken link, `Uncertain`. An uncertain command is never
  sent again automatically.
- **An axis crosses as a 16-bit number:** the axis × 32,767, halves rounded away from zero (`quantize`,
  `thrum-network/src/input_batch.rs`). The value it decodes to is the input. Whoever steps ahead of the host uses that value
  and never the raw stick, or every tick disagrees.
- **A slow player is dropped, not waited for.** Each peer has bounded queues and history. One that stays too far behind
  is closed as `UnableToKeepUp`. If the host's own step fails, the match ends.
- **A client plays ahead what it can afford** (`session/client/ahead.rs`). A world that can take its last ticks back is
  stepped whole on the player's own input and on what the others were last known to do, while mending a wrong guess
  takes no more than half of a tick's time. In a dearer one only the player's controller is run ahead
  (`session/prediction.rs`), from a snapshot of everything its step reads. When a confirmed set disagrees in any bit,
  the session goes back to the confirmed state and replays up to 64 ticks. What was guessed may not write a save or
  enter another scene.
- **Order capacity is measured in entries and bytes.** Remove only the prefix admitted by the wire
  codec. Compose fields of the same settings group in order, waiting for confirmation of an earlier
  batch when necessary. Resolve callers on refusal or loss of the connection. For lobby start, decide
  authority and quorum with the roster after the same barrier's arrivals and departures.
- **An order takes effect after the tick its player's screen stood at,** which its header carries, so an answer never
  comes before its question.
- **The link** (`thrum-transport`) is QUIC: Quinn on native and WebTransport in browsers. It has one ordered reliable
  stream and one lossy datagram lane. Every client checks the host's certificate by its hash. A game message has a
  64-byte header with magic `ENG1` and is little-endian (`thrum-network/src/envelope.rs`); an unknown kind is refused. A
  length is checked before anything is allocated for it.
- **Limits today:** sixteen seats, and the host is one of the machines or a headless one. [Sessions](../SESSION.md),
  [transport](../TRANSPORT.md) and [hosting](../MATCH-HOSTING.md) say how to use them.

## Known limits

- The default value can stand in for an unreadable slot during play. A report that old bytes were
  set aside does not mean this build can decode them.

- `thrum-dynamics3d` has joints, and nothing hands a skeleton to physics yet. `thrum-animation/src/ragdoll.rs` only maps
  a pose to shapes and back. Keep one writer when that is built: change it at a tick boundary.
- Baked light can be made and checked, and no renderer reads it yet.
- The same digest on every device is promised for rules in the exact profile only. Pictures, sound and GPU water may
  differ between devices.
