# Waters: one water system for every body of water

Water gives a game seas, lakes, rivers, falls and puddles that share one surface, with waves, wakes, foam and spray. It
reflects and refracts the scene, the camera can go below it, and floating things can ask it where it is. A game declares its
bodies of water once. The renderer draws them, and physics reads the same water a tick or two later.

[SEA](../SEA/DESIGN.md) covers the wave field, [RIVERS](../RIVERS/DESIGN.md) how a river's flow is solved, and
[PUDDLES](../PUDDLES/DESIGN.md) rain and wet ground. Clocks, units and shared light follow [the engine
contracts](../../design/CONTRACTS.md). File paths are under `crates/` unless they start with `examples/`, `scripts/` or
`.config/`. A bare file name is in the crate being discussed, usually `thrum-water/src/`.

## The shape

### One water in four parts

1. **The map** says which body covers a place, and gives its level, current, wave gains and bed.
2. **The waves** are ambient waves, which are functions of time, plus the interaction waves that bodies and impacts make.
3. **The carried material** is foam, submerged air and slick, moved by the current, the waves and the wind.
4. **The optics** turn all of that into light, above the surface and below it.

A body of water is a row of data that all four parts read. It never has a renderer of its own. A renderer for each kind of
water lost because every boundary between two of them was a visible seam and a second answer for physics.

### The crates

- `thrum-sea-model` holds the wave spectrum and its exact CPU evaluation.
- `thrum-water-model` holds the map, depth limits, surf, falls, compartments and hull displacement. It is `f64` CPU code
  with no GPU, and the shaders are checked against it.
- `thrum-river-model` solves a river's steady flow ahead of time and writes a river file. `thrum-water-model` reads the
  file, so a game does not link the solver.
- `thrum-sea` evaluates the ambient waves on the GPU. It owns no clock, submission or history.
- `thrum-water` is the renderer contribution. It owns the GPU map, interaction waves, foam, optics, caustics and query.

`.config/architecture.toml` holds the permitted dependencies.

### The main types

- `Map` lives in `thrum-water-model/src/map.rs`. `BodyKind` in `map/body.rs` distinguishes four kinds.
  A `Sea` is open water, a `Basin` a lake or pool found from a seed point, a `Chart` a river reach with its own level
  and current, and `Hollows` a collection of puddles.
- `Water` in `lib.rs` is the render contribution. `Profile` in `profile.rs` describes what it can prepare.
  `Water::mapped` takes a map of any bodies, and `Water::new` a single sea.
- `QueryMailbox` in `query.rs` receives sample points and returns heights, slopes, velocities and depths.
  `query/points.rs` defines the `BodyQuery` and `BodyAnswers` it exchanges.
- `BodyPressure` and `Waterplane` in `interaction.rs` describe the forces bodies put on the water.
  `Impulse` comes from `thrum-water-model/src/fall.rs`.
- `Hull`, `Propeller` and `Waterline` (`foam.rs`): the hull work that makes foam and spray.
- `LiveForcing` (`live_waves.rs`): wind and swell that change while the game runs.

### The system as it runs

**A tick.** The game moves stages and gauges, posts query points, and posts the forces its bodies felt. The body query has
its own tick stage (`encode_tick` in `lib.rs`), so it runs whether or not a view is drawn.

**A frame.** `encode_upload` samples the map and forcing at the display time. Then:

1. `encode_effect` evaluates the ambient waves, steps any new ticks of interaction and foam, and fills the surf cache, rain
   field and caustics.
2. The scene draws its opaque objects, and up to two mirror views of the scenery.
3. The graph in `prepare.rs` and `prepare/passes.rs` filters the mirrors, draws the falls, gathers the scene behind the water, builds the lens cut,
   and draws the shore film, shafts, underwater medium, surface and spray.

**Who owns each kind of state:**

- The game owns bodies, their integration, stages, gauges and the clock. Water supplies the pressure on moving faces
  or a displacement curve for an upright hull. The game applies the load and returns the reaction to the water.
- `Map` owns levels, currents and which water is connected.
- `Water` owns the interaction waves and foam, each as two committed endpoints on the GPU.
- Ambient waves and flow bands are worked out from the time and the map. A changing fall also keeps the paths
  of water that has already left the lip.

## The decisions that bind

### The water map

**River flow is solved ahead of time, and the map is prepared on the CPU.** The draw, query, foam, interaction waves and
model all use the same tables. A live shallow-water solver on the GPU lost. It is hard to keep stable, a stream may not
reach its end, it costs every tick, and the CPU cannot read it without a wait. The river has no live flood front.

**Every place has one body.** Hollows are looked up first, but may not lie in another body's water. Then a chart wins over a
basin, and a basin over the sea.

**Joins belong to the map, not the draw.** A river's row blends into the row of the body it meets, so level, current and
gains agree for every reader, and a rising lake backs up into the river's mouth. A blend in the draw would not reach physics
or foam.

**Bad maps are refused, not repaired.** `Map` refuses overlapping bodies of one kind, a bank that does not hold its water,
and joins that are missing or conflict. It checks both ends of each stage's range. At runtime a stage outside its range is
clamped and counted in `clamped_stages`.

**A sill is a prepared level, so connection is one comparison.** For each bed cell of a moving basin, `map/sills.rs` stores
the lowest level that joins it to the seed, and any tick or drawn level is compared with that. The GPU compares ranks
(`map_gpu/sills.rs`), because a level and a sill can round to the same `f32`. A chart is the exception. Its banks keep the
tick's connection while the drawn level blends, so use `display_stages` for the picture and `sample_stages` for simulation.

**A spillway keeps a water balance across the sill.** For a gauged lake and a neighbouring bowl,
`Map::prepare_with_spillway` floods both seeds together. The watershed divides their cells. The shared cell faces
supply the widths and crest elevations of a broad sill. Each fixed tick, `Spillway::advance` passes critical flow
over each open strip, limited by downstream back pressure and the volume to equilibrium. It returns the signed m³
supplied by the gauge. The bowl's level comes from integrating its wetted area over elevation. When the gauge drops
below the sill, the water below the crest stays in the bowl.

Each strip follows a surveyed downhill path on either side of the divide. A travelling section carries its
volume, launch head and occupied length. A long step intersects travel intervals directly. Coalescing intervals
in one station conserves their volume and mean head. The wide sheet accelerates under gravity with a smooth-bed
Darcy–Weisbach drag estimate. Water joins the bowl when the receiving depth reaches the incoming critical depth
or the path reaches the bottom. This routes a flood front and its reversal without resolving a hydraulic jump.
The gauge's signed volume includes the water still on the way. A return flow leaves the balance on reaching the lake.

Queries and presentation read the same moving inventory. The two sides can carry water simultaneously.
Compact rectangles project their discharge and depth onto bed samples. Where streams converge, their currents
mix over the combined cross section and stay within the available specific energy. Interpolated pool levels
can change the submergence of the displayed sheet without releasing another pulse. Survey at the scale of the
ridge, since a narrower crest can hide a shallow stream below the rendered terrain.

An interior hollow behind another sill needs its own water balance and is refused. Unlinked basins keep the direct
level comparison and allocate no channel layer.

**Dry, washed and wet are different answers.** The film on washed sand writes no depth, and the query calls that sand dry.

### Waves on a body: gains

Every body uses the same wave field, scaled by four gains: one for the long waves and one for each shorter band.

- **Shelter.** `shelter` in `waves.rs` compares the energy a lake's own fetch can raise with the energy of the exposed sea.
  Swell counts only in the denominator, so sheltering never creates swell.
- **Depth.** `limit` holds each band's significant height, taken alone, to 0.6 of the depth plus swash. Energy it removes
  feeds foam.
- **Swash depth is worked out at each place, never kept per body.** A value per body left steps at shallow river mouths.
- **Live wind blends power, not amplitude.** Wave vectors and phases never change, so a change of wind is not a jump
  (`Transition` in `thrum-sea-model`).

### Carriage by the current

A river has to carry ripples without stretching them for ever. The ripples are read at two carried places whose ages restart
at different times, and the weights cross-fade so a restart is not seen (`carriage.wgsl`, `flow/renewal.wgsl`). Flow bands
stagger their restarts across the river, because restarting everywhere at once dims a whole reach. Where the current runs
straight along a channel, a travel-time coordinate carries the phase instead (`map_gpu/current_track.rs`).

Cross-fading two samples of one wave lowers it, so fade no more than the restart needs. The query must use the draw's
carriage.

Two flow bands add the chop a rough bed makes, from 0.125 m to 3.25 m long (`thrum-water-model/src/flow.rs`). Their gains
come from the river file. If a surveyed river looks glassy, `surveyed_flow.rs` reports why.

### Surf: the shore transform and the breaker

Surf is an option on the map (`SurfProfile`), for seas and basins only.

- **Waves turn towards the shore because each long wave's delay is solved over the bed.** `ShoreTransform` prepares it for 8
  directions, 6 wavelengths and stages every 0.5 m. A single wave train that follows distance from the shore cannot carry a
  real sea. Working out the wavelength point by point tears the crests.
- **The breaker is a profile bent onto the wave.** Wave height against depth chooses it, with a ratio of 0.78, so the wave
  steepens, throws forward and becomes a bore (`section.rs`).
- **One steady swell on one beach can have a real solution.** `BreakerSection::from_swell` solves a plunging wave and
  `from_beach` adds the run-up. They are prepared once and played by phase, so the draw and query see the same curling
  sheet. A baked simulation drawn on wave fronts lost, and so did a live wave solver round the camera.
- **First contact traps a pocket of air.** The incoming contour supplies signed liquid area and flux to the bore.
  The two material stations that meet bound a loop. The remaining air sets its size and position as the outer wave
  advances. Its panels return to the outer surface over a gravity time. Otherwise the crest jumps when the last
  column vents. The loop approximates a single pocket and the vertical correction keeps the signed water area fixed.
- **Foam belongs to the lower surface under a curl.** Test the signed distance below the drawn surface for an air gap.
  Refracted light sees bubbles only up to the exit. A widening cone in the hollow estimates how much sky the roof hides.
  At impact one of three spray lanes joins adjacent launches in a moving sheet. The others carry drops and mist.
- **The surf cache reads the shore tables once for the nodes in view** (`surf/cache.rs`). Reading them again in each draw
  was far too slow to ship.

### Time: content, functions and state

- **Content** is prepared: the bed, river files, shore transforms and the breaker section.
- **Functions of time** are evaluated for the time on display: ambient waves, flow bands and carriage. That time is `(tick −
  1 + α)` ticks (`display_seconds` in `thrum-sea`).
- **State** is stepped by whole ticks and blended between two endpoints: interaction waves and foam.

State advances only with a submitted frame. A capture, a repeated or a discarded frame advances nothing. After a hitch,
interaction and foam catch up by at most 8 ticks. On every interaction level each half of a strike advances by its own
age. The fine level keeps two spectral steps. The first takes older sources to the penultimate tick.
The last tick stays separate for interpolation.
Both steps use the latest wet support. Ticks older than the eight retained are dropped and counted. A
new timeline or a clock that goes backwards starts history again.

### The surface and the frame contract

**The sheet is drawn forward from its rest places.** Each vertex starts at rest and is moved by the waves. Storing waves on
a world grid and inverting them rounded the crests heavily and cost more. To save work, skip triangles and never move
vertices, because physics, the lens and history rely on the rest lattice (`prepare/support.rs`).

**Waves too small for a pixel become roughness.** Their slope variance goes into the reflection, so distant water keeps its
glitter without shimmer. Fading a slope without adding its variance makes the far sea too smooth. Filter by both axes of the
pixel's footprint, because fading by its long side leaves a smooth belt across the view.

**Water writes depth, motion and reactive coverage.** Crossing the lens rejects history only for the pixels that changed.

**A breaking sea can hide much of its own surface.** On the Apple tile recipe and on integrated Metal with
stored targets prepared for at least 960 × 540 pixels, replay each index range for opaque depth before shading it.
Both draws use invariant vertex positions. The depth draw skips uncertain coverage near a hull or a shallow bed.
Keep range order for translucent edges. This applies to a cached, mapped sea with a breaker and optical gather.
Mixed shore grids, rivers and falls keep a single draw. `drawn_depth_indices` reports the extra work.

**Waves must not fold.** Total horizontal squeeze stays below 0.9 (`LONG_WAVE_CONTRACTION_LIMIT` in `thrum-sea`), and
preparation refuses more. Overturning is the breaker section's job.

**River depth is refined in the pixel** (`map_gpu/river_depth_refine.wgsl`), because a coarse triangle cuts through a steep
reach. The lens cut calls the same height function, so the views from above and below agree. It
stops a tenth of a pixel from the place, whatever the lens, because nobody sees less and each step reads every wave again.
Near the camera both views correct vertex heights before clipping. Shallow triangles keep enough clearance
to cover the bed, but a refined trough uses the same limited wind and flow gains as the query.
A pass that writes its own depth is tested against the scene only after it is shaded, so the shader leaves out water behind
the ground itself. In a waterfall view the opaque ledge can hide water above the camera too. The river tests the
height difference along the ray before refinement and the distance to the chosen hit before lighting.

**The wet film looks for the shore first.** It is a pass over the whole picture for a band a few steps wide. `film_reaches`
in `foam/film.wgsl` answers most pixels from the texels of the bed, with the same level and swash as the lookup it saves. A
new rule for how far the film goes has to widen that test too.

**Water that nobody sees is not worked out.** The Sun's net is drawn only where the view has water over the ground around the
eye (`sight.rs`), and a band of waves only when some body has a gain for it (`Raised` in `wave_quality.rs`).

**A quality change keeps the simulation.** The map, surf, ambient waves, interaction waves, foam, query ring and body
records move into the replacement (`prepare/carried.rs`). New state that is not added there is lost at each change.

**A new wave or height layer has many readers:** the surface vertex and pixel, the lens cut and its bound, the query, the
caustic rays and the foam births. Search for `wake_at(` in the shaders to find them. The surface pass is also close to
WebGPU's limits on textures and uniform buffers, so check a new binding in Chrome (`prepare/portable.rs`).

### Bodies and the query

Floating things ask the GPU, because only the GPU holds the whole surface. The game never waits for an answer.

- **The query runs in its own tick submission.** Running it in the frame made too many answers late.
- **An answer names its tick.** `drain` gives each live body one new answer per tick. With none ready it returns the held
  answer, carried forward by its height rate, until the profile's age limit.
- **The short bands and the wake come from the last submitted view.** They are carried forward at most 5 ticks
  (`CARRY_TICKS` in `query/gpu.rs`), and then the answer marks them unsupported.
- **A new world or timeline clears every answer.** None comes until its first view is submitted, so the game needs a CPU
  fallback (`live_fallback`, or the model and `report_unavailable`).
- **Everything shares one GPU queue, so a long pass anywhere delays answers.** Reordering passes or allowing older answers
  did not help. Shorten the pass.
- **The query differs from the drawn sheet on purpose.** It adds the short bands and wake at the world point, on top of the
  long waves. The draw and lens move every layer from its rest place. They sit a few centimetres apart in open sea.
- **A body is admitted whole or refused.** Over capacity, bodies are refused in ID order and counted.
- **It finds the highest sheet over a point.** In surf there can be several. The query cuts the sheet from coarse cells to
  fine ones (`thrum-water-model/src/cut.rs`). Following the crest direction, or iterating to a fixed point, picked the wrong
  sheet. The search margin grows with how much the sheet bends, because a fixed 0.5 m missed overhanging lips.
  Even one foot can need many fine cells. The GPU evaluates the selected tiles in parallel and shares them among
  stations on the same sheet. Bed and throw bounds limit the space reserved for tiles. A cut too large for that
  space evaluates the same nodes locally (`query/gpu/coarse.rs`, `surf/cut.wgsl`).
- **Forces may ignore short waves.** `smallest_force_wavelength_m` leaves whole short bands for display only.
- **A body does not sink into its own dent.** The query adds back the dent of the body that asks, and only for it
  (`interaction/static_dent.rs`).

#### Displacement from the loaded shell

`DisplacementCurve` (`thrum-water-model/src/displacement.rs`) turns a closed hull mesh into 256 bands of volume against
water level. Buoyancy and stored energy come from the same curve, so a body does not gain energy by bobbing. The example's
launch uses one shell for drawing and displacement (`tests/water/src/floating/section/shell.rs`), so its draught follows
from its shape and load.

For a moving or tilted shape, sum `WaterLoad::add_face` over outward triangles of a coarse shell. Each triangle takes
a nearby `Surface` answer. Split large faces across changes in flow or wet support. Give all faces the same
`BodyMotion` about one world centre. The water plane clips each triangle. Three pressure samples on each wet triangle
integrate buoyancy and its moment exactly for that plane. Relative velocity includes rotation and the water's motion.
The dynamic pressure approaches the [planing estimate](https://physicstoday.aip.org/quick-study/water-skipping-stones-and-spheres)
near the surface and the normal momentum flux at depth. The blend by pressure head is approximate. It omits skin
friction, added mass and the history of trapped air.

Integrate the force and torque once. Pass the vertical reaction to `BodyPressure` and only the power lost to relative
motion to foam. The wader (`tests/water/src/shore/stride/body.rs`) prescribes the motion and returns both loads.
A flat hull with an existing displacement curve can keep the cheaper curve. Adding both estimates would count
buoyancy twice.

`WaterEntry::from_touch` integrates a short contact for a translating shell with a fixed orientation. Start when
its lowest support first reaches the incident plane. The prescribed orientation must hold through the crossing.
The midpoint steps follow the surface's motion and slope, bound the momentum change on light bodies and find the
time the shell clears the surface or submerges. `EntryEnd::Wet` hands an unresolved contact back for continuing
force integration. This standalone solve uses an unobstructed crossing. The host owns the bed, attitude,
solid collisions and changes in incident water along a large hull.

`WaterEntry::loads` reports intervals of the reaction, their centres and horizontal pressure covariance. The
impulse includes buoyancy. The loss is the dynamic impulse's work against relative motion. The optional cavity
uses the [contact-line threshold measured on spheres](https://arxiv.org/pdf/cond-mat/0701093) with the advancing
contact angle in radians. Applying it to the equivalent projected radius, allowing a transition band and
reducing the opening for lateral travel are estimates. A coherent central collapse needs full immersion and
room below the interface.

Post the solved path once with `Mailbox::post_entry`, using a unique crossing ID and first-touch clock. On
a sliding contact the mailbox combines the measurements in each tick into an ellipse. Its centre, time and
covariance include movement between the samples. A rapid plunge with a central opening gives one concentrated
pulse from which the returning jet is reserved. The wave calculation uses the vertical impulse. The burst
uses the net momentum direction and receives half the relative loss once. A Gaussian core bounds the wave
estimate from the other half, even with constructive interference. These are isolated deep-water estimates.
This model does not resolve the submerged flow or carry horizontal momentum away as a bulk current.

For a small rigid body integrated elsewhere, prepare a `WaterHull` from its outward triangles relative
to the centre of mass and its mass in kg. At each step pass the three rotated unit axes, angular and
linear velocity, mass centre and local sample to `load`. Apply its force at the mass centre and its
torque in world axes. The rigid-body solver still owns gravity, inertia and solid contacts. The
free-heave approximation below acts through the mass centre. The changing pose changes pressure on
every face and the lever arm of each force. Large hulls spanning different waves need several local
samples and `WaterLoad::add_face`.

On first contact, `load_with_waterline` can also return the segments where that same plane cuts
the shell. Give them and the load at the start of the step to `Mailbox::post_hull_entry`. The impulse
stays at the centre of pressure. The splash starts at the wet outline. To fit the existing travel
data, bound the cut in axes along its longest segment and trim its corners at the furthest diagonal
in those coordinates. This represents a rectangular section exactly. It can span gaps in a concave
or divided section. An empty cut uses the radial estimate. Half the lost work feeds the splash.
Use `post_displacement` for subsequent wet steps.

For a small free object with fixed attitude, `TranslatingSolid` joins those steps. Supply a closed shell in
world axes relative to its centre or use `ellipsoid` with three half-axes. Advance it against a local `Surface`
at the tick endpoint and an optional horizontal bed. The bed cuts the pressure history short on a shallow
entry. Bed support is unilateral. Recheck the load at rest and resume motion if the water lifts the solid,
including a rise partway through a tick. A grounded floater still needs water queries.
Each crossing uses the incident water until its endpoint. The caller posts each new path from
`entries()` once. For continuing free motion send each `displacements()` result through
`Mailbox::post_displacement`. Driven bodies can take those volumes directly from `WaterLoad`.
Each wet face sweeps its area times its relative normal velocity
([Yuksel, House and Keyser, equation 12](https://www.cemyuksel.com/research/waveparticles/waveparticles.pdf)).
Accumulate the outward and inward volumes separately through a tick. Apply each to height at its mean
time and place. A wider footprint at depth preserves the volume and attenuates shorter waves. At rest
the weight displaces water without leaving a static depression in the free surface around a floater.

For pressure-driven wakes, `BodyPressure::from_solid` gives the continuing vertical reaction at its own
centre and spread. Side drag contributes to the moving pressure and the torque without shifting the vertical
reaction. Use one coupling per interval. A fully submerged shell feels buoyancy and drag. Draw at the
presentation fraction with `at` and `wet_height`. The latter is a horizontal high-water mark.

A floating shell estimates free heave near its natural frequency. Solve for displaced weight at rest, then
estimate added mass from an equivalent disk weighted by the underside's vertical normals. Outgoing waves
damp the relative vertical motion. For a small oscillating volume source in deep water the estimate is
½ ρ ω k A² with waterplane area A and wavenumber k = ω²/g. Attenuating the source power at the keel and
filtering by a disk's second moment approximate finite depth of immersion and size. This single-frequency
model omits the full radiation history. The [OES Task 10.1 comparison](https://tethys-engineering.pnnl.gov/sites/default/files/publications/Nielsenetal2018.pdf)
gives an independent period and decay rate for small oscillations of a half-submerged sphere.

`Compartment` and the slosh types hold water inside a vessel and pass it through openings. `liquid.rs` draws the skin the
game gives it for jets, drops and tanks, and keeps no water of its own. With scene paths enabled, a refracted ray
through the free surface can disappear behind the vessel wall. At this edge it takes the last visible texel before
the obstruction. This can stretch a hidden detail at the bottom. Without a depth copy the free surface samples
the opaque scene at the entry pixel. Both routes use the moving normal for reflection.

### Free-flowing water

`JetInlet` takes the accepted area (flow divided by mouth speed), the speed and an optional slot width.
The fixed tick integrates `label_rate` and stores that distance with each release. Labels count half hydraulic
diameters. The first pressure mode moves the centre when allowed. The next five corrugate the boundary.
The stream optics filter the higher modes over a pixel and the exposure. Every polygon is centred and
scaled so its area times its speed carries exactly the accepted flow.

For a free slot, the head at the sill gives the greatest speed. Inverting the effective area from
`Compartment::slot` gives the speed at the top. Estimate transverse mixing from one third of the
flux-weighted variance between them, in addition to the turbulent pipe intensity. This approximates a
partly drowned opening by an equivalent free one. Let each edge retreat at the
[Taylor–Culick speed](https://www.cambridge.org/core/journals/journal-of-fluid-mechanics/article/taylorculick-retractions-and-the-influence-of-the-surroundings/8F245EC9BB4BC42D887271686136D59A).
A shoulder collects liquid as the sheet narrows. This short-flight approximation stops contraction
at the round section and omits the subsequent oscillation of the axes.

`liquid::FreeJet` samples the falling sections and the lengthwise tangent at material labels. A slot has
two approximately parallel faces between rounded edges. A `Droplet` has a spherical exit surface.
When the centre lands, intersect the whole section with the pool and continue the upper edge to that
contact. The normal momentum flux per unit width gives a length scale for the raised rim.
The [plunge-pool observations](https://www.frontiersin.org/journals/environmental-science/articles/10.3389/fenvs.2023.1096960/full)
inform the downstream bias and the attenuation with depth. `JetImpact` reconstructs spray from the
current inflow, an approximation for slowly changing jets. These droplets depict the arriving volume
and carry no additional inventory. The caller clips them at solid walls.

### Interaction waves

Wakes and splashes run on a dispersive wave solver, stepped in frequency space. Long waves outrun short ones, which gives a
wake its V and its cross waves. The constant-speed wave equation gives the wrong angle and no cross waves. A fixed wake
pattern forgets what the boat did, and a decal lifts nothing.

- **Two windows of 256² cells follow the body the game names** in `post_bodies`, or else the latest impulse. They are near
  at 0.25 m and far at 2 m. `Profile::fine_interaction` adds a third at 2 cm. Each window owns its own wavelengths, split at
  12 m and 1 m. Windows that shared wavelengths were badly wrong. For a small, fixed play area set
  `Profile::ripple_focus` to a world point. This pins the windows and spends the same near cells on a 16 m square
  at 6.25 cm. The far spacing stays at 2 m. All entries use the same height and potential, so successive strikes
  reinforce and cancel as their rings cross. `Witness::cell_metres` gives the actual spacing. On a
  half-metre basin mesh the focus also refines the geometry near the source. Three nested grids match at
  the edges, including the spacing used to filter displacement. The lens visits the same triangles.
- **Each stretch of connected water is solved apart** (`interaction/regions.rs`). One transform over the whole window sent
  waves through a sand bar.
- **Depth is a ladder of solves blended cell by cell**: 0.25–8 m near, 1–128 m far, 5–320 mm fine. The deepest rung stands
  for deep water. The finite-depth term belongs in both halves of the step. Using it in one alone makes waves grow.
- **Current is up to four carriage currents per region.** The report gives the largest error left.
- **Regions are labelled ahead, in small slices** (`regions/schedule.rs`). A changed hollow or a jump relabels at once.
  After any other change of level, newly wetted cells hold no waves until the next set of labels.
- **The source is the force the water put on the body.** The game posts it after its own force step, so a wake cannot
  disagree with the boat. For a submerged rectangular footprint, `Mailbox::post_hulls` also takes the hydrostatic
  reaction at rest. The wave coordinate excludes that reference volume. A change in the actual force accelerates
  the water without an instantaneous change of measured height. The solver converts coordinates at the two ends of
  a step and integrates every intervening pressure. `post_loads` uses each instantaneous load as its own reference
  for a prescribed waterplane.
- **When the first hull is already moving**, `post_moving_hulls` also takes the velocity in world metres per
  second. Integrate the material derivative of the translating reference pressure over its recent wet course.
  Each frequency sees the boat relative to the local current. Use the same finite-depth dispersion, damping
  per tick, tent and wavelength splits as the live solve. Ease in the oldest quarter to avoid a starting ring.
  The first endpoint holds both height and velocity potential, including at a second hull's query. Both banks
  point at that one result until the boat moves. No extra impulse, body step or clock advance is posted.
  The estimate assumes straight travel at constant load and stops at the window boundary. Subsequent
  forcing always comes from the actual endpoints.

For a query radius above 0.25 m, the wake uses a disk after subtracting the base footprint in quadrature.
One centre and six equally spaced samples on a ring integrate the second and fourth moments. The same
average applies to orbital velocity and to the asking body's own pressure correction.

An impulse has a stable ID and acts once, at its named tick. When a frame spans several ticks, strikes on a tick share
one spatial sum. The solver can reuse that sum across depths and currents, applying the travel and dispersion at each
depth for that tick's age. Hull pressure takes priority for the same scratch space. Sources over the limits are
refused and counted.

### Whitewater

Foam is four stocks in a camera-following field: submerged air, fresh foam, aged foam and slick (`foam.rs`,
`foam/step.wgsl`). There are two levels of up to 256² cells, at 0.25 m and 2 m.

**Foam is born where something loses power, and only there:** breaking and depth-limited waves, hull drag, propellers,
falls, impacts and a river's own losses. Then it ages and travels. Foam drawn from the shape of the wave on display lost,
because it blinks with the crest and leaves nothing behind.

- A river's loss is a power per square metre. It feeds foam at `CHART_LOSS_BIRTH_RATE`.
- The first view of a running fall has a history of arrivals in its pool. At the start of a timeline,
  `foam/plunge.wgsl` estimates this once on both levels. Integrate the last three air rise times (7.2 s)
  in eight intervals, shortest near the strike. Spread the bounded Gaussian supply with the local current,
  wind drift and a fixed estimate of mixing. The film and air age separately as in transport. Keep only
  wet cells on the body that receives the fall. This assumes steady discharge and locally uniform drift.
  It advances no clock and gives no impulse. A camera cut keeps the stocks. A stream opened during play
  has to reach the pool before it feeds either level.
- In the pool, pockets of rising air concentrate the light returned through gaps in the film. As the
  air disperses, reduce the contrast of these pockets by the fraction of light scattered through the
  column. Holding their full contrast made the pool look covered in bright rafts even with the
  surface film switched off. The air stock and its transport stay the same.
- `Mailbox::post_impact` takes the downward impulse for the waves and the kinetic energy lost to water in joules.
  Split a stream by the mass that lands during each tick. The two transport levels spread the same work around the
  cavity at their own spacing. `post_impulse` estimates work from a hemisphere of water when only momentum is known.
  For a glancing strike, `post_oblique_impact` takes the lost horizontal momentum too. The ratio of horizontal
  to total impulse splits the available launch speed between forward spray and lift. The foot of the crown
  stays at the point of entry as the rim travels with the spray.
- When the game knows where during a tick an object made contact, `post_collision` takes the fraction from the
  previous endpoint to the current one. At contact the potential jumps. The height, spray and returning jet take
  their age from that instant. Transport admits the foam in the following interval, so a frame spanning several
  ticks cannot blend new whitewater into the approach. Use the whole-tick methods for continuous discharge.
- Use `post_sphere_entry` for a sphere that takes air below the surface with room for the cavity to close.
  A wetting entry without a pocket uses `post_impact`. Supply the solid radius separately from the pressure width.
  The rim rolls in as the cavity closes. Its time scale is the square root of radius over gravity.
  The delayed Worthington jet uses the same spray budget. Each successive ring leaves more slowly and narrows
  as it stretches. For a resolved flight the interaction solver reserves the returning share of the impulse,
  then integrates the arriving column between ticks. Only a submitted, admitted entry can leave a later
  pressure pulse. The tip lands last. Compressed air is not simulated.
- A wet lens draws recent impacts after the free surface has set depth. `interaction/air.rs` keeps
  up to sixteen admitted contacts. These are parts of the air stock seen close up. They add no
  second source to the transport grid. Limit each volume by the work to lift it and the available
  swept volume. Recheck depth and water body as the plume moves with the sampled current.
  A resolved compact opening follows the solid. Between immersion and pinch-off, continue
  its motion with quadratic drag fitted to the entry. A wetted crossing can rule out the pocket.
  Other contacts use the normal part of the launch speed and the spray footprint.
  In `underwater/impact.wgsl` the two lips separate as the return jet starts. Individual bubbles use
  the [Wellek aspect ratio](https://pure.tue.nl/ws/files/2968170/693280.pdf#page=165) and a rise
  speed from gravity and surface tension. The shape during collapse, the spread around the path
  and the split into bubble sizes are estimates. Plunging surf already integrates the unresolved
  cloud along the wet ray. Elsewhere each cluster scatters its remaining volume over its footprint.
- A driven bow turns a surface layer out and up. Estimate where it returns from the entry shape, relative
  velocity and yaw. Integrate the vertical work across the bow, capped at a third of drag power. The lower
  sheet supplies the mean trajectory. Air breakup shortens its coherent reach. This is a steady estimate of
  where the stream mixes, so a sudden turn can move the source ahead of spray already in flight.
  The returning momentum spreads the two trails. The transport grid carries them away.
- At the stern the drop into the pressure trough and the convergence of the two runs limit the work available
  to aerate the wake. A deeper trough keeps more of that air below the surface. The shaft jet spends its own
  slip power on air. Only the exposed part of the propeller disk makes immediate froth. Submerged air rises
  over time. Skin friction leaves a slick where passing waves can roughen a clear reflection.
- **Coming upon a powered hull already under way.** The first contact includes its immersed shape, drag and
  shaft thrust even though no body has stepped yet. With interaction waves, integrate the same sources
  over at most 3.6 seconds or 28 m of straight travel. Stop at a change of water body or a dry bed.
  Check the width of the trail against land as well. Carry and age these bubbles once, at the local current
  with wind drift and an estimate of diffusion. Both grids receive them. A held picture, camera cut or
  edit to the spray budget adds nothing. Subsequent turns leave this trail behind like any other.
  A departure from rest starts clear. The estimate cannot know an earlier turn.
- A narrow hull wake can cover a fraction of a coarse cell. In the overlap, a coarse cell carrying a slick starts
  from the area average of the last submitted fine cells, with room for their transport stencil. As the view returns,
  fine cells entering the older trail inherit its coarse stocks. The transfer reads the previous bank both ways.
- While a slick holds air, some of the fine grid's lateral diffusion resolves into counter-rotating currents.
  The same velocity carries the pattern and the entrained air past the hull. A dilute cloud occupies only part of
  a patch. Compute scattering in the denser part first, then average the light over the whole patch.
- A wake displaces the surface vertically. On a positive crest, its height times the negative Laplacian gives
  squared steepness for a sinusoid. This drives the crest light even when the wind spectrum is flat. The change
  in refracted beam area with depth also changes the direct light returned by the water below the wake.
- In open water the wind band nearest 44 m steepens the advancing face. Its moving phases drive both the
  horizontal squeeze and the test for breaking. The extra height of a drawn crest grows from half the wave
  number times the squared positive elevation. It approaches a ceiling of twice the RMS wave height.
  This is a visual approximation. It fades out around floating bodies so the hull meets the water it samples.
  The pressure footprints locate the hulls. Without interaction waves, `QueryMailbox::post_floating` uses each
  body's buoyancy stations for that tick. Ordinary measurements leave the shape of the water alone.
  At a hull the short waves use the column already displaced by the long wave, as they do in the query.
  Their own sideways drift returns gradually outside the hull. The accepted frame keeps its own hulls
  for motion vectors, and the same short-wave coordinates feed the surface normals.
- The whitecap film and submerged bubbles travel on the same displaced surface. As the clusters thin, blend their
  occupied area before computing the local air density. Blending the two separately brightens the transition.
- Beyond the coarse level, an estimate continues from what the field last held, so there is no edge.
- **A tick with no hull posted gives no hull foam.** The game posts its contacts every tick.

**Spray** takes its launch velocity from the displaced water. The vertex shader flies the parcels without a readback.
The foam step emits gale spray above 12 m/s of wind, bow sheets, impact crowns and shore spray
(`foam/contact_spray.wgsl`, `crest_spray.wgsl`). For still water with interactions, `Water::enable_impact_spray`
keeps only the latest 16 wet strikes. One uniform records their positions, ages, loads, tracks and wind. On both paths
`foam/impact_launch.wgsl` derives the crown radius and speed from the energy and momentum delivered to the water.
Enabling transported foam selects the full path and leaves the small bank unallocated.

- Each impact has 64 sectors with six quads each. Four rows follow the foot, curved wall and
  overturned lip (`foam/crown.wgsl`). The foot follows the local wave. With an air pocket the wall
  narrows under the rim, then folds into the cavity. Three rows become available to the returning
  jet. These curves approximate the sheet shape and breakup. They do not solve the flow of air.
  Two drops per sector leave from the moving lip. Estimate drag at launch and integrate it with
  gravity and wind. Share a fixed volume between a pair before limiting drop size. Spread the
  projected area over the exposure to resolve small fast drops. The refracted chord through a
  sphere gives the inverted sky inside a drop. The lower hemisphere uses a diffuse estimate.
- When the centre of pressure travels more than 1.3 radii during a resolved entry, `foam/entry.wgsl`
  raises a sheet on either side of the track. Fit a straight path between the first and last upward
  loads before grouping them into ticks. Their time centroid sets the position of strongest lift.
  Each section opens at its own time and shares the available work across the length of the track.
  Thin film, torn edges and detached drops share the crown's existing 64 sectors.
- A breaking wind wave gives its spray the water velocity at release, with part of the crest head converted to a
  forward and upward kick. The same six drop classes as the shore spray then separate in the wind.
- The connected bow sheet breaks up as air crosses the stream at the speed set by the air to water density
  ratio. The drops follow the sheet until release, then their drag depends on diameter.
- A bow sheet's launch adds hull speed and wave rise as signed squares. Adding the speeds threw absurdly high sheets when a
  crest met the stem.
- Keep posting the propeller and the measured `Waterline` while the hub is briefly dry. The bow is usually still in the
  water, and clearing its samples for one tick makes the whole sheet blink.

**A puddle** draws its surveyed tiles at the current fill plus the rain waves and the interaction height sampled at each
corner. The last submitted interaction field gives the old height for motion. Small changes of slope move the reflected
scene and shift the view of the paving along the refracted ray. Where the bed is close, the change in area of a narrow
refracted sunbeam concentrates or spreads the direct light on the bed. The estimate uses the slope differences already
available to the pixel. It leaves skylight and the shadowed bed alone.

**A fall** follows the path the river file stores from each piece of the lip (`thrum-water-model/src/fall.rs`). Thickness is
discharge per metre of lip divided by speed. Coverage breaks up locally below the profile's tear thickness. The patterns
travel by time since departure, stretching as the water accelerates. The pool's current level sets the foot of the fall.
Only the unsteady part of the push makes waves. The sheet and the pool use the same eight travelling waves, evaluated
at the time that water left the lip. Plunge power is spread over the receiving cells before the air and film
shares are converted to their separate stocks. The surface groups the film and submerged bubbles into moving patches.
The bubbles change the light transmitted by the water. Reflection still follows the local wave normal.

The rolling approach starts in the last supported water of the upper reach. For each vertex on the shelf,
follow its velocity back to that cross-section and read the foam there. Looking straight down instead can
pick up air from the pool below. Carry the fresh film and submerged air into the roll with the same moving
grain, renewal period and exposure limit as the river. Stop the bubble column at the local sheet thickness.
This estimates the supply from the current stock at the head of the roll. It does not keep a second history
of individual bubbles. Capillary slopes follow the release, even when the supply of foam is small.

The two surfaces overlap. Where the roll is continuous, it writes depth like the solid core below it.
The gather keeps the lower half of its reflection confidence for the approach and the upper half for
airborne cores. Inside a registered source, when both hits lie in the same wet column, the river lets
the approach supply the colour. Refracting a second time there cut black holes in the stream.

A game can give `Water::set_fall_obstacles` the triangles of static ledges in world metres. A tree built once answers
sweeps of the stored flight at 13 stations across each segment. At a hit the stream loses normal momentum, runs along the
surface and falls under gravity to the next contact. The impact on the pool uses the remaining head and downward momentum
integrated over up to three parts of each segment. The width of each part and the normal momentum flux set its footprint.
When player impacts and returning jets need room, one integral covers each segment. A stream still trapped after 128
steps adds nothing to the pool. This approximation does not store a
pool on the shelf or erode the rock. Use `FallContacts::wet_points` with the same map to wet the rock, then let the game's
surface film dry on fixed ticks.

A change in gauge, receiving level or path spacing gives a new route. The steady mesh has 12 cells across a segment and
at most 35 along it. A hit anywhere on a continuous lip makes the whole lip use the 32 swept stations below the brink. Each shared
edge then has identical vertices as the sheet folds. The departure waves give both the displacement and its derivatives
along the lip and down the flow. Two sweeps across each free vertex limit the folds near rock. Separate paths open a gap.

As the sheet thins it transfers coverage to falling drops. The first flight ends at the swept contact or pool. At the rock,
overlapping footprints shade the visible solid at its actual depth. Each strike has its own normal speed for spray and its
own time for the bubbles draining from the film. A share of the redirected speed spreads the outgoing water across the
rock, decaying between strikes. The four longest flights after contact on each path have a 4 by 16 grid drawn from the
stored chord. The discharge and speed set the cross section, with the edges drawing in by surface tension. Growth of an
aerated layer from both sides follows the [rectangular jet estimate](https://www.mdpi.com/2073-4441/12/6/1773) (equations
1–3) with the local departure speed. Applying it after impact and using it to fade the clear core are approximations.
The display adjusts the end of an arc for the wave at the foot, within a quarter of the flight time.

The same flights shed parcels, sized by the discharge per release. The release clock stays fixed as the river rises.
Longer flights transfer volume to alternate releases before doubling the interval. Five local planes limit the fan and
spray near rock. A wet footprint fades as its supporting face turns away from the viewer.

When the river changes stage, each route has an interval of release times. At a point reached after time `t`,
the water comes from the interval containing `now - t`. The first observation represents a river already running.
A new stream grows from its lip. After the lip dries, the tail keeps travelling. At each column the curtain meets
its neighbour at the age of the change, except where a rock splits their paths. A short pulse keeps its middle even
when both its edges fall between two stations. The shader follows each spray drop back to a live strike.

A gauge measures a whole section. To estimate how a change crosses the uneven roll at the lip, use the spatial
pressure pattern to hold each column for up to one short period (0.20 s). Keep the same delay for both edges
of a pulse, for the downstream droplets and for the arrival at the pool. This approximation preserves the
duration at each column. The response of a wide footprint combines three points across its width.

The display uses the interpolated map. The waves and foam use the committed map on fixed ticks. A contact turns on
smoothly over 60 ms from arrival. Its integral over each foam step gives the same amount at different cadences.
The response in flight lasts 80 ms, and the film on rock drains over 214 ms. These widths approximate spreading.
`FallContacts::wet_points` still reports the steady route at the supplied gauge.

Both histories sample changing paths at up to 15 Hz and retain up to 32 releases. If the records or the triangles
would overflow their prepared space, combine the closest measurements first, preserving changes between wet and dry
where possible. A new timeline starts at steady flow. A camera cut leaves the journey intact. Only a submitted frame
that advances history changes the stored releases.

The contact step count bounds the footprints. The last swept hit also fixes where a returning splash can start.
A trapped column contributes no spray to the pool. At a split, each side gets its share of the strip, with both dense
bursts and fine droplets. For discharge per width `q` and downward speed `v`, the scale of the boil is `sqrt(q v / g)`,
limited to a metre. This balances momentum flux against the pressure over the disturbed depth. The incoming velocity
and the pressure wave at release set the direction and speed of the throw. Both rock and pool spray fly under gravity
with linear drag in a fraction of the free wind. Drag rates, entrainment and the spread of each group are estimates.
These are visual samples of the impact already charged to the pool. Individual returning drops add no second impulse.

The solid sheet and the wet rock feed the gather. Draw the pool spray with other airborne water after the surface,
so a droplet in front of the wave remains visible while one behind it is hidden. Each of the 96 release sites per
segment stores one instance. The GPU expands each into a group of four quads. Including spray, the capacity per segment
is 2,628 records of 80 bytes in free fall and 6,732 with obstacles.
A steady fall uploads 144 bytes for time, the river's carriage clock, wind, solar radius and wave bands each frame.
Depth and colour use the same departures.
All the spray is drawn without particle readback.

### Optics

One equation covers water of any depth. Its settings are coefficients per metre (`Optics` in `optics.rs`), not colours.

- **The air, the water and the exposure are each applied once.** The gather takes the air back out of the stored colour
  before water uses it (`optics/gather.wgsl`).
- **A shallow stream still has a surface.** Short waves respond to velocity head over the bed. The wet fraction at the
  waterline uses the projected depth change. The first return from river and lake beds uses the squared index ratio
  on exit. The film rolling off a ledge keeps the reflected light separate from attenuation and shares the stream's solar disc.
- **Reflections are layers with weights, never switches.** Bodies, scene trace, mirror view and sky fade into each other at
  their limits (`optics/surface_paths.wgsl`). Special cases there have each made a new seam.
- **Where scenery shows through, water thickness comes from the drawn depth**, not the map's bed, so a hull or rock is as
  wet as it looks.
- **The gather may be half size, but its distances may not.** Colour comes from the furthest of the four pixels, and all
  four distances are kept. Taking one sample made a crawling dotted rim round rocks.
- **The gather runs where shallow water, bodies, scene reflections or the lens need it.** A full-frame gather admits
  every pixel directly. The sign of the copied distance marks points inside a registered body. The fall still tests
  film coverage at the hit. The ray march reconstructs a point only when its depth can bracket a hit, except where
  a hull poking through the surface needs the nearest air-side sample.

### Mirror views: scenery the camera cannot see

A lake reflects hills that are off the screen. Up to two extra views draw the scenery mirrored in the water plane, at up to
half size (`optics/mirror.rs`). The ripple's tilt bends the lookup and roughness widens it. The screen trace alone loses
reflections at the screen's edge. A cube probe at the camera puts nearby banks in the wrong place.

- Planes go to the water that covers most of the screen and is not hidden (`optics/mirror/bands.rs`).
- A sheet up to 1 m from a plane can share it, and the share fades with distance.
- On a sloping river the selector estimates how far a height error would move the image. Each visible sample
  contributes the square of the change in viewing angle per metre. Reaches of the same river share their weighted
  mean height while the root mean square movement across the selector is below a quarter of a cell. They separate
  smoothly up to half a cell. A distant bend coming into view used to turn a second mirror on for a single frame.
- For a sloping reach the lookup also fades towards local reflections when the height error is large for the
  viewing distance. The 1 m limit alone let the reflected sky show through the nearby bank.
- Where the mirror cuts through a bank, a covered texel close to the waterline still stands for solid
  ground. Letting sky into the cut left short bright lines along a distant shore. A wave facing down
  reflects the neighbouring water. Approximate the second reflection in the mean plane. Near grazing,
  the flatter view can still supply the part of the horizon hidden behind the bank. If the water is deep at
  the sample, a solid neighbour at the waterline can still cover the missing fraction. Locate the neighbour
  using the projected vertical at the reflected ray. A higher skyline stays open.
- At sea the last mesh ring extends to infinity. A grazing ray can jump tens of kilometres under a small
  change of pitch. The haze estimate uses the angular middle of the water in that pixel.
- The camera and the water set a plane's height. A delayed read of the scene must not, or the reflection swims.

### Under water

Each pixel asks whether its own point on the lens is in water, against a cut of the displaced sheet built round the near
plane (`underwater/cut_gpu.rs`). The waterline across the lens is then the surface itself. Tinting the whole screen when the
camera's centre is under lost. So did a simpler height function for the lens, which left a wedge where the two differed.
**Never give the lens its own idea of the surface.**

On a river, three intervals span the distance to the near plane. The next intervals widen
quadratically until they meet the ordinary grid. A vertex can move ten cells. The cut therefore
takes indices from that far away, but the waves at those vertices are read after the move.
The radial stretch stays below two and even a diagonal then spans less than three cells.
The height bound includes that distance and the swell displacement for the corrected column.

**Skipping the pass has to be proved.** `underwater.rs` works out a ceiling for all the water that could reach the near
plane. Leave two capillary lengths for a camera behind glass, 3 mm for a river's rim, and no extra distance for
a bare lens over still water. A doubtful case then costs time and never a hole. A new source of height
needs a term in that bound. A live wake near the lens always runs the cut. For a river the GPU compares the lens with
both the displaced triangles and a bound on the refined water column. On an untransformed river the column uses
the near plane's world coordinates. Take all the bilinear bed taps there and the same possible owners and upstream
or downstream joins as the shader. This keeps the open sea's waves out of an inland pool without losing them at a
mouth. A hollow has its own lattice and stays in the test. The mesh still tests every displaced face, including
a vertex carried in from outside that footprint.

The GPU adds the highest supporting wake nodes over the near plane to the column's wind, current and rain
ceiling. Both clocks blend between two endpoints. If the bound is unavailable, the lens is wide or either
surface might reach it, each pixel tests the complete cut as before.

The cut keeps a flag beside each coverage page. A face reaching the near plane, a possible intersection with a
refined column or an overflowing list marks the current page. Two clear pages skip the per-pixel comparison of
optical paths. On surfacing, the previous page still requests it. Recording clears just the side being written,
so a cancelled frame leaves the accepted page and its flag together.

For a camera behind glass, `Profile::wet_lens` keeps a separate contact history at 64 × 36 points. Each point
reads the same signed depth as the lens. Time since crossing controls a thin refracting film and beads that
drain in the projected direction of gravity. They bend the completed image and leave motion, depth and the
waterline untouched. A pause holds the film, a cut clears it and only a submitted view takes the next page.
A 256 × 144 image holds the defocused light. A dry camera outside the admission bound drops both passes
after the last possible bead drains. Within the bound the GPU skips refraction when the glass has settled.

Automatic exposure reads light at the lens through `meter_light_factor` (`thrum-water-model/src/meter.rs`), which spreads
the crossing over 10 cm so exposure does not jump.

### Light under water: caustics, shafts and the meter

Refracted Sun rays travel from the real surface to up to 13 depths and add up where they meet (`caustics.rs`), so
bright lines and dark gaps share the same light. A looping texture ignores the waves above. A single plane cannot sharpen
and blur with depth. Searching back from the bed misses folded light.

- **Scene materials read this field through the Sun-path provider**, so the bed and a hull share one net. It also moves the
  shadow lookup to where the ray left the water. A column carries the height and the two components of the change in
  ray slope. A bounded inverse step gives one representative exit where the wave folds the image. Direct and scattered
  light sample separate cones. A submerged obstruction limits their width by its distance above the receiver.
- **The light field only needs depths a receiver can reach.** On a surveyed level sheet the highest water level and
  lowest bed sample under the window bound those depths. The upper interpolation neighbour stays active. Shafts,
  diagnostic taps, charts, hollows and windows beyond the survey keep every requested depth.
- **A focused ripple can fold the incident light into a line narrower than one cell.** The automatic projection then
  distributes energy across cells if the device has room. The local curvature estimate on the bed runs only when the
  scene has no projected field. The volumetric estimate stays active.
- **At night the field sleeps with a gain of one, but receivers stay submerged.** Switching them to a path through air made
  the bed flash.
- **Shafts march the difference from even light and keep its sign.** The even part is already in the water's colour, so
  clamping at zero would add light that is not there.

## Rules and numbers

### Capabilities, recipes, limits and knobs

A capability is chosen in `Profile` at preparation. `configure` in `lib.rs` refuses a set that cannot work: an underwater
view needs see-through optics, mirrors need scene reflection, and caustics need waves. Shafts are not refused. Without
caustics or the Sun-path provider they are silently left out (`prepare.rs`).

**Physical settings are never quality settings.** The map, waves, interaction, surf and what a query returns are the same at
every quality level.

- 16 bodies in a map (`map_gpu/lattice.rs`), 16 hulls (`foam.rs`), 16 impacts for foam (`foam/gpu/settings.rs`)
  and 16 opaque bodies in the optics (`optics.rs`).
- 192 long wave components of at least 20 m, and three shorter 256² bands, repeating every 1,024 seconds
  (`thrum-sea-model`).
- A query names a tick from 3 before to 2 after the one it is posted on (`query/points.rs`).
- Interaction defaults to 16 bodies, 32 impulses and 16 solves a level. The most is 64, 64 and 16.
- A river solve must reach level changes under 10⁻⁵ m/s and discharge balanced to 0.2 per cent, or it writes nothing
  (`thrum-river-model/src/declare.rs`). Raise `SOLVER_VERSION` in `store.rs` with any change that can move its output, or
  old river files pass as current.

### Quality settings and presets

`quality.rs` holds seven settings and four presets: Low, Medium, High (the default) and Ultra. An expensive look becomes a
level instead of being deleted. The governor starts at the preset's value and never goes above it.

- Ultra differs from High only in shaft steps, 32 against 16.
- No preset draws caustics less than every frame, because a net that updates every other frame twinkles.
- No preset's foam field is under 192 cells. At 128 it ended 16 m from the camera and showed as a slab.
- **The governor takes only what a player does not see go.** Each module's `quality()` lists its steps and `shape` caps
  them. The net of light gets coarser cells and a smaller window, and never fewer pictures or depths. How far a shore is
  reflected and how far down the water is clear are not governed, because both change while somebody looks at them. The
  mirror views go with the scene's other reflections, last of all (`GivesWay` in `thrum-render/src/governor.rs`). A
  prepared mirror can lose the second plane and shrink the first to a quarter of the render size on each axis. Keep the
  first plane. Replacing a whole reflected hillside with sky made the lake flash when a frame ran late. Low still
  prepares no mirrors, and the explicit view count can still be set to zero.

### Checks

`thrum-water/tests/` compares GPU results with the CPU model, one file for each area. When they disagree, find out which is
wrong before changing a tolerance. Whole-scene checks are in `tests/water/tests/`. `scripts/water_cost.py` records paired
frame costs. Its timings are warnings, not pass marks. `scripts/check_water_browser.mjs` reads the last 32 bytes of the foam
`Settings`, so `window` and `hold` stay last in `foam/gpu.rs`.

## Tried and failed

- **Finer caustic grids.** Grids two and four times finer did not join the net on a hull, a sunk float or the deeper beds.
- **More shaft steps at a quarter size.** 64 steps showed separate beams in still frames and lost them in motion.
- **Changing foam width to fix beach surf.** Each change moved the wave's abrupt end or thinned the wave.
- **Hiding a dark band at a river's mouth** by moving the reflected ray's start, which left the band, or by fading on wave
  height, which erased the bank's reflection.
- **Hiding unused spray vertices at a blank point.** It stretched triangles across the lens. Let the hardware clip them.
- **A swash sill at the higher of two cell centres.** It stopped thin backwash from draining.

## Known limits

- One body covers each place, so there is no water above other water, such as a flooded cave under a lake.
- Interaction windows follow one body. A second boat outside them makes no wake. Waves shorter than 12 m live only in the
  near window, about 30 m each way. Land too thin for the cells leaks a little.
- The solved run-up is for one steady swell on a fixed beach.
- `with_live_waves` refuses surf, hollows, flow bands, rain and interaction waves.
- The mapped surface reflects opaque scenery and sky, not other water. There is no ray-traced reflection.
- Seen from below, the surface shows only scenery the camera's own view holds.
- Only the Sun makes caustics and shafts.
- Gravity is 9.80665 in the sea model and 9.81 in the interaction and river code. Water density is 1,025 kg/m³ for
  interaction waves and 1,000 for falls and rivers. An exact comparison across them has to allow for that.
