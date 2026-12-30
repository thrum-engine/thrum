# Where things live

Thrum is one Cargo workspace. Find the job in the first column, open the crates in the second, and read the design in the
third when you need the reasons. [The roadmap](ROADMAP.md) says what is being worked on, [CONTRACTS](../design/CONTRACTS.md)
owns the rules shared between crates, and `.config/architecture.toml` says which crate may use which.

## Dependency order

The [crate policy](../../.config/architecture.toml) lists the dependencies each crate can use in
production, during a build and in tests. A build script has its own dependency budget. A test fixture
cannot introduce a shipping dependency. The union of normal and build dependencies must have a
topological order across targets and features.

Inside each engine crate, the [Rust check](../../scripts/rust_imports.py) follows imports to their declarations
and checks both source files and modules for cycles. A companion binary has its own root even when it
shares a file with the library. Game and renderer modules also have an allowed direction between layers.
When reviewing calls through `self`, follow the implementation as well as the import.

| Tier | Responsibility | Start here |
|---|---|---|
| 1 | CPU contracts and validation | `thrum-schema` for sheets and effects, `thrum-shader-check` for Naga, `thrum-asset`, `thrum-scenery`, `thrum-link` and `thrum-build-id` |
| 2A | Deterministic simulation | `thrum-core`, `thrum-sim2d`, `thrum-sim3d`, `thrum-dynamics3d`, `thrum-land`, `thrum-nav` and `thrum-npc` share [one profile](../../scripts/sim2d_profile.py) |
| 2B | CPU pose and environment evaluation | `thrum-animation` and its [rig catalog](../../crates/thrum-animation/src/catalog.rs), `thrum-deformables` and the rain, cloud, water and sea models |
| 3 | Hardware and platform services | `thrum-app`, `thrum-render`, GPU assets, terrain, weather and water, audio, interface and network services |
| 4 | The public SDK and composition | `thrum-game` keeps the public constructors, rules and host entry points in one crate. The headless build omits the GPU, window and audio stacks. |
| 5 | The game dependency | [The thrum shim](../../crates/thrum-engine/src/lib.rs) selects the precompiled SDK for the game's panic strategy. [The build recipes](../../crates/thrum-engine/engine.rs) describe its sets. |

The authoring tools sit beside this stack. `thrum-cli` can validate a shader without a device and
`thrum-review` reads a recording from bytes. `thrum-cook` produces assets outside the player.
The [profile checks](../../scripts/cargo_profiles.py) compare the actual Cargo trees with those sets.
`weather` and `water` are independent. Base 3D includes the cloud sea for `Sky::over_clouds`.
An indoor build needs neither optional feature. The flat web build omits 3D. Check the
[linked module](../../scripts/web_closure.py) too.

## A tick and a picture

Follow the [module order](../../scripts/rust_imports.py) from identifiers and definitions through the
run, session, presentation and host. The host can coordinate two owners without one borrowing the other's
internals. The source of a decision stays in the module with the private fields.

| Lifetime | Owner | What crosses the boundary |
|---|---|---|
| A compiled game | [GameDefinition](../../crates/thrum-game/src/game/definition.rs) | [Game::compile](../../crates/thrum-game/src/game/host/compile.rs) returns shared declarations and separate launch inputs. Each seed starts with fresh state. |
| One simulation | [WorldRun](../../crates/thrum-game/src/run.rs) | Admitted input advances written rules. History, reversible writes and derived caches stay with the world. |
| One way of playing | [RunSession](../../crates/thrum-game/src/game/session.rs) | Solo, replay, trial, match host and match guest share one admission path. A worker borrows the world for one trip. A guest waits for confirmation. |
| The displayed branch | [Presentation](../../crates/thrum-game/src/presentation.rs) | A [frame driver](../../crates/thrum-game/src/presentation/driver.rs) reads publications, advances each local viewer and returns requests. A headless trial can count events without a screen. |
| A running host | [LiveHost](../../crates/thrum-game/src/game/play/hosted/live.rs) | Window events, loading and device work become requests for the owner. The [platform contract](../../crates/thrum-app/src/host.rs) also drives recovery. |

In `thrum-render` the order runs from ABI and capabilities to graph, resources, lighting and atmosphere,
features and the runtime host. [DeviceContext](../../crates/thrum-render/src/capabilities/context.rs)
owns the generation. [RenderWorld](../../crates/thrum-render/src/runtime.rs) shares scene data. Its
`RenderView` retains one camera's history and flight targets. Reuse resources only within the right
generation and lifetime. Keep an unsubmitted picture out of temporal history. The
[device pool](../../crates/thrum-render/src/device/pool.rs) can lend a submitted pipeline to
another scene. The scene keeps its own bindings and a camera keeps its own previous frame.

## Making games

| Job | Crates | Design |
|---|---|---|
| The public Game SDK: scenes, rules, input, levels, looks, sound, saves, online play | `thrum-game`, `thrum-derive`; a game names `crates/thrum-engine` | [GAME-SDK](GAME-SDK/DESIGN.md), [the book](../../book/README.md) |
| The `thrum` tool: new, run, check, shot, view, takes, export, `thrum mcp`, the review page | `crates/thrum-cli` | [GAME-SDK](GAME-SDK/DESIGN.md), [PLAY-REVIEW](PLAY-REVIEW/DESIGN.md) |
| Device selection, host lifecycle, controls and profiler | `thrum-app`, `thrum-controls` | [HOST](HOST/DESIGN.md) |
| Frozen sky and cooked-model fixtures | `tests/scene-kit` | [Engine scenes](../ENGINE-SCENES.md) |
| The Mac window, the browser page and the iPhone shell | `thrum-app`, `crates/thrum-app/web` | [PLATFORM-RUNTIME-MAC](PLATFORM-RUNTIME-MAC/DESIGN.md), [-WEB](PLATFORM-RUNTIME-WEB/DESIGN.md), [-IOS](PLATFORM-RUNTIME-IOS/DESIGN.md) |
| What `thrum mcp` asks a running game or engine scene, and how it answers | `thrum-link`, `thrum-app` (`dev-link`), `crates/thrum-cli` | [HOST](HOST/DESIGN.md#the-tools-reach-a-scene-through-one-link), [GAME-SDK](GAME-SDK/DESIGN.md#the-dev-link) |
| Interface and text | `thrum-ui` | [GAME-UI](GAME-UI/DESIGN.md) |
| Sound and music | `thrum-audio`, `thrum-audio-format`, `thrum-hearing` | [AUDIO](AUDIO/DESIGN.md) |

## The world and its rules

| Job | Crates | Design |
|---|---|---|
| Entities, ticks, publication, digests and numbers that agree on every device | `thrum-core`, `thrum-build-id` | [CONTRACTS](../design/CONTRACTS.md), [world storage](../design/decisions/WORLD-STORAGE.md) |
| 2D collision and bodies | `thrum-sim2d` | [SIM-2D](SIM-2D/DESIGN.md) |
| 3D collision, queries and the walking move | `thrum-sim3d` | [SIM-3D](SIM-3D/DESIGN.md) |
| 3D rigid bodies | `thrum-dynamics3d` | [DYNAMICS-3D](DYNAMICS-3D/DESIGN.md) |
| Cloth on people | `thrum-deformables` | [DEFORMABLES](DEFORMABLES/DESIGN.md) |
| Finding a way | `thrum-nav`, `thrum-nav-overlay`, `thrum-nav-fixtures` | [NAVIGATION](NAVIGATION/DESIGN.md) |
| Characters that notice, choose and act, and crowds that keep apart | `thrum-npc` | [NPC](NPC/DESIGN.md) |
| Poses, gaits and planted feet, and drawing animated bodies | `thrum-animation`, `thrum-asset-gpu` | [ANIMATION](ANIMATION/DESIGN.md) |
| Sessions, prediction, sockets and invite codes | `thrum-network`, `thrum-transport`, `thrum-matches` | [SESSION](SESSION/DESIGN.md), [TRANSPORT](TRANSPORT/DESIGN.md), [MATCH-HOSTING](MATCH-HOSTING/DESIGN.md) |

## The picture

| Job | Crates | Design |
|---|---|---|
| Frame recipes, reconstruction and frame rate | `thrum-render` | [APPLE-TILE](APPLE-TILE/DESIGN.md), [APPLE-PRESENTATION](APPLE-PRESENTATION/DESIGN.md) |
| Bounced light, reflections, lamps and leaves | `thrum-render` | [LIGHTING](LIGHTING/DESIGN.md), [RAY-TRACING](RAY-TRACING/DESIGN.md) |
| Bloom, exposure and the display curve | `thrum-render` | [POST-PROCESS](POST-PROCESS/DESIGN.md) |
| Sprites, 2D light and particles | `thrum-render` | [RENDER-2D](RENDER-2D/DESIGN.md) |
| Effects that add their own passes to a frame | `thrum-render` | [EFFECT-GRAPH](EFFECT-GRAPH/DESIGN.md), [SCENE-VIEWS](SCENE-VIEWS/DESIGN.md) |
| Drawing only what can be seen | `thrum-render`, `thrum-asset-gpu` | [CULLING](CULLING/DESIGN.md), [MESH-SHADING](MESH-SHADING/DESIGN.md) |
| Cooking assets and reloading them live | `thrum-cook`, `thrum-asset` | [CONTENT-LOOP](CONTENT-LOOP/DESIGN.md) |
| How solid a model is, and what a level file holds | `thrum-cook` works it out, `thrum-scenery` keeps it | [CONTENT-LOOP](CONTENT-LOOP/DESIGN.md#what-the-rules-know-of-the-files) |
| Drawing cooked meshes, plants and terrain | `thrum-asset-gpu` | [COOKED-DRAW](COOKED-DRAW/DESIGN.md), [VEGETATION](VEGETATION/DESIGN.md), [TERRAIN](TERRAIN/DESIGN.md) |
| Hills with soils: heights, where soils lie, the grass on them, and their picture | `thrum-land`, `thrum-land-gpu` | [TERRAIN](TERRAIN/DESIGN.md#layered-ground) |
| Baked light, made outside the game | `thrum-lightbake` | [LIGHT-BAKING](LIGHT-BAKING/DESIGN.md) |

## Sky, weather and water

| Job | Crates | Design |
|---|---|---|
| Sky, Sun, haze, night and contact shade | `thrum-render` | [ATMOSPHERE](ATMOSPHERE/DESIGN.md) |
| Clouds and mist | `thrum-clouds`, `thrum-cloud-model` | [CLOUDS](CLOUDS/DESIGN.md) |
| Waves on open water | `thrum-sea`, `thrum-sea-model` | [SEA](SEA/DESIGN.md) |
| Every body of water: drawn, floated on, foaming, seen from beneath | `thrum-water`, `thrum-water-model` | [WATERS](WATERS/DESIGN.md) |
| Lakes and rivers that a game pours into a level: where they stand and run | `thrum-game` keeps [the request](../../crates/thrum-game/src/level3d/water.rs) and [the survey](../../crates/thrum-game/src/level3d/survey.rs) | [the world outside](next/world.md#water) |
| Rivers | `thrum-river-model`, `thrum-water` | [RIVERS](RIVERS/DESIGN.md) |
| Rain, wet ground and puddles | `thrum-rain-model`, `thrum-water` | [PUDDLES](PUDDLES/DESIGN.md) |

## Seeing and proving

| Job | Crates | Design |
|---|---|---|
| Takes, markers and comparison | `thrum-review` | [PLAY-REVIEW](PLAY-REVIEW/DESIGN.md) |
| Thousands of plays with no window | [`thrum-game` trial worker](../../crates/thrum-game/src/game/host/playtest/worker.rs), `thrum-cli`, `thrum-playtest` | [headless trials](PLAY-REVIEW/DESIGN.md#headless-trials) |
| Pictures and motion with nobody at the screen | `thrum-render`, `thrum-app` | [CAPTURE](../CAPTURE.md) |
| Costs and paired timing | `thrum-bench`, `scripts/paired_timing.py` | [PAIRED-TIMING](../PAIRED-TIMING.md) |
| Writing a test, and running the checks | `thrum-test-support`, `thrum-fixtures`, `tools/xtask` | [CONTRIBUTING](../../CONTRIBUTING.md), [GATE-TIME](GATE-TIME/DESIGN.md) |
| Rules on how the repository is laid out | `scripts/repo_check.py` | [the repository rules](GATE-TIME/DESIGN.md#the-guard-rules) |
| Reference pictures that must go on looking the same | `./dev pictures`, in `tools/xtask/src/pictures.rs` | [reference pictures](GATE-TIME/DESIGN.md#reference-pictures) |
| Whole scenes that test everything at once | `tests/v1-game`, `tests/v1-game-ios` | [SHOWCASE](SHOWCASE/DESIGN.md) |

## Examples

`examples/starter` builds a 3D courtyard through the public SDK. Its program and tests start from the same `game()`.
`examples/skylark` is a whole 2D game on that SDK. `tests/v1-game`, `tests/water` and `tests/lighting` exercise the
renderer on whole pictures. The
folders ending in `-run` drive a simulation without a window, for the checks on each target.

**`tests/v1-game` is not the V1 game.** It is test content that is kept from changing, so that a changed picture means a
changed engine. The game lives in the games repository, and no engine crate or example holds a type of it.

`site/` is [the website](../../site/README.md): its pages, the scripts that build and serve it, and in `site/games` three
games that no check of the engine builds. After a change to the public SDK run `thrum check --cook` in each.
If you have the games repository, `python3 scripts/game_gate.py v1-game test` builds and tests a copy against this
checkout. It leaves the game untouched and writes its record in `tmp/game-gate/`
([where it looks for the game](GATE-TIME/DESIGN.md#games-outside-the-repository)).

## Where two modules meet

[CONTRACTS](../design/CONTRACTS.md) owns the rules that crates share and says who owns each kind of state. These are the
places where the renderer's own modules share one file or one frame, and which of them decides.

| Meeting place | Who decides what |
|---|---|
| Sun shadow maps | [ATMOSPHERE](ATMOSPHERE/DESIGN.md) owns the maps and how they are read. Models, plants and scene objects supply what casts into them |
| Contact shade and bounced light | One pass gathers both from the screen. ATMOSPHERE owns the shade and [LIGHTING](LIGHTING/DESIGN.md) the bounce. A traced version of the shade is [RAY-TRACING](RAY-TRACING/DESIGN.md)'s |
| Rays for the light probes | RAY-TRACING traces them in one batch, with hardware ray queries or [in a shader](RAY-TRACING/DESIGN.md#without-the-hardware-two-trees-in-a-shader) where there are none, and LIGHTING uses the answers |
| The last pass to the screen | [POST-PROCESS](POST-PROCESS/DESIGN.md) owns the curve, [APPLE-TILE](APPLE-TILE/DESIGN.md) the pass and [APPLE-PRESENTATION](APPLE-PRESENTATION/DESIGN.md) the brightness the display has to spare |
| Waves | [SEA](SEA/DESIGN.md) makes one field and does not know where water is. [WATERS](WATERS/DESIGN.md) scales, draws and floats things on it |
| A recorded turn of play | The SDK owns saves and recordings. [PLAY-REVIEW](PLAY-REVIEW/DESIGN.md) stores and points at them and has no format of its own |

## Reference pictures

A few scenes have reference pictures that a new drawing must look the same as. `./dev pictures` draws and compares them
([how](GATE-TIME/DESIGN.md#reference-pictures), [how to accept a change](../../CONTRIBUTING.md#reference-pictures)). Two
rules decide when a reference may change:

- **A new default never moves the proving ground's.** Its scenes name every setting they depend on. If a change to the
  standard look moves one, give the scene the missing setting and leave its reference alone. The pictures of Lamplight and
  of the templates are the standard look, and move with it.
- **A reference changes for a named reason.** Somebody looks at what moved, and the commit that accepts it says why it was
  meant. Otherwise the change is the fault.

## Thought through

Two shapes that are built and one that is not. [The roadmap](ROADMAP.md#next) says what comes next, and
[`next/`](next/) holds the designs that are settled.

**Particles in 3D** have no simulation to step. A particle's place is worked out from its birth and its age when it is drawn, as
2D particles do. So a pause, a hitch, a capture and a replay need no special case, and only births are kept. Its colour comes
from the light where it is. A lower quality draws fewer of the same births and never moves one. What this gives up is a
particle that bounces. A simulated pool would add two copies, a blend and a rule for catching up, for something no game has
asked for.

**Something held in the hands.** It is an ordinary model in the same scene and light, drawn with its own field of view and pulled
toward the eye, so a wall cannot cut it ([`frame/held.rs`](../../crates/thrum-game/src/frame/held.rs)). A second camera for it would
need its own light, shadow and motion. A `Spot3d` says where a point on it is seen in the world, so that a shot leaves from the
muzzle the player sees.

**Cheaper Sun shadows,** not built. Reading the shadow maps was the dearest part of drawing opaque surfaces: 2.2 ms in the valley scene
and about 4 ms in the exit scene, drawn at 1158 × 749 on an M3 Max in November 2026. Commit `474f1d82a` skips many of those
reads with a small map of the farthest depths. It was never merged and no branch holds it. Its reported gain, 8.77 to 7.08 ms,
came from runs that did not take turns, and in that work the order of the runs moved the result more than most changes did. So
time it with [paired runs](../PAIRED-TIMING.md) first. Keep it to Metal: it adds a texture to the forward shader, and Chrome's
fullest scenes already use all 16. Drawing the maps no longer costs much: they are kept between pictures
([the Sun's cascades](ATMOSPHERE/DESIGN.md#the-suns-cascades-round-the-camera)).
