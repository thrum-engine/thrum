# Write an engine scene

Use the [public SDK](../book/README.md) to make a game. The [starter](../examples/starter/README.md) builds a game
from the same definition in tests and in play.

An engine scene exercises a renderer or platform contract directly. The sky scenes in
[`tests/scene-kit`](../tests/scene-kit/src/sky.rs) are frozen integration fixtures. Keep that dependency in tests.

## Start from the nearest one

| You want | Start from |
|---|---|
| A lit 3D scene under the sky | [The starter](../examples/starter/README.md): `./dev starter`, then its steps for a scene of your own |
| A small subject with its own material | [The lighthouse](../examples/lighthouse/README.md) or [the stones](../examples/stones/README.md) |
| Water | `tests/water` |
| A reflection or a second camera | `tests/mirror` |
| Sprites in 2D | `tests/crowd-2d-view`, with [the sprite page](SPRITE-SCENES.md) |
| A match between machines, in windows | `tests/match-proof`, with [the session page](SESSION.md) |

`./dev scene <folder>` builds the scene and the cooker, cooks the folder's `assets/`, watches them and opens the window.
For an existing scene, `--web` serves the same source to Chrome. The fixture crate provides
`thrum_scene_kit::sky::FixtureScene` for tests that require a camera, meshes and a particular look.
`tests/v1-game` is a comparison fixture. Preserve its content so the existing checks remain comparable.

## Ask a running scene

`thrum mcp` opens a scene fixture the way it opens a game, off-screen and with no window, so an agent can turn a control, step
the clock, look, and ask why. Build the tool with `./dev cargo build -p thrum-cli` and start `target/debug/thrum mcp` at the
repository root. In a scene's own folder, `start` needs no `folder`.

| Call | What it does |
|---|---|
| `scenes` `{}` | Lists every scene, whether it is `window_only`, which `start` cannot open, and the one running |
| `start` `{"folder": "tests/water"}` | Builds it as `./dev scene` does, cooks its assets, and waits, paused at tick 0. `options` passes the launch options its README names, such as `{"THRUM_WATER_WALK": "reef"}`. `status` in the reply says what each part of the look asked for, what was chosen and why |
| `settings` `{}`, then `{"operation": "set", "key": "sun.elevation", "value": 12}` | Lists and moves the scene's own `Controls`, in the units its panel shows |
| `time` `{"operation": "step", "ticks": 60}` | Moves the clock by whole ticks. `pause` and `resume` work too |
| `picture` `{"step": 1, "costs": true}` | Takes the next tick's picture with what that frame cost. Without `step` it pictures the held moment |
| `pixel` `{"x": 800, "y": 450}` | Says which part of the scene drew that pixel and what is behind it. `parts` adds why it looks as it does |
| `log` `{}`, `stop` `{}` | Says which saves are refused and why, and ends the scene |

A saved mesh, texture, `material.wgsl`, parameter file or engine shader shows in the next picture, which waits until the save
is cooked or compiled, drawn and settled. **Read `refused_saves` in the reply**: it names each save that did not compile, cook
or apply, with its file, line and message, and the picture keeps the last good version of it. The list stands until the file is
right. A saved parameter file sets every value it holds, over what `settings` set. Saved Rust, and a `material.wgsl` or parameter
file that the folder did not have, need `stop` and `start`.

Two tools can open one scene from one checkout, each with its own settings and clock. They share its files, and so its saves.
A scene has no entities, rules, players or past, so tools that ask for them are refused with `not-in-a-scene` and the reason.
A scene without `with_tick_duration` has no clock to step: its picture follows its settings alone.

**What a frame cost** is [the report a game gives](../book/why.md#read-what-a-frame-cost), with the sections of a 3D frame:
GPU time by `systems`, what `culling` kept, `choices` with their reasons, and `memory` by owner. For the greatest pass, sort
`gpu.passes` by `ns`; for the system that holds most, read the first of `memory.owners`. A number nobody has is missing with
a `reason`, never zero. Give your own contribution `pass_owners` and `memory`, or its time and bytes count as unowned.

**What a pixel is** comes back as `identity`: the `things` there, the front one first, down to the first one that is solid. A
row of the scene's own table is an `object` with its `instance`. Everything else is `scenery` with the `system` that drew it,
named as its passes are in a frame's costs, and a `piece` where that system numbers its things. A contribution numbers them by
drawing each through [`PickPass::thing`](../crates/thrum-render/src/pick.rs) in `draw_picked`; one that does not is named whole.

**Why a pixel looks as it does** is asked for with `"parts": false`, and comes back as `says`, one sentence, and the numbers behind it: the `displayed` colour, the
`light` in cd/m² before exposure, the `exposure`, and the `surface` with its depth, distance and `world` position. With
`"parts": true`, `parts` then has the same pixel with the Sun's shadows, contact shading, bounced light, reflections, lamp shadows and bloom each left
out in turn, and what that did to the light: the part `darkens` it, `brightens` it, or does `nothing`, which is any change of
2 percent or less. `uncertain` is a larger change that is still too close to `drift`, how far the pixel moves with nothing left
out. It draws the scene again for each part until it settles, which takes half a minute or more with the whole look on a
busy Mac. Two limits:

- Depth is the nearest opaque surface. Water, cloud and glass in front of it are not in it, and sky has none.
- Water, clouds, air and the lights cannot be left out on their own. Leaving another part out prepares the scene again,
  so foam and other effects that build up start over.

## Exercise the platform directly

In a low-level harness, implement [`thrum_app::Game`](../crates/thrum-app/src/game.rs). Its `host_app` declares
the scene kind, hardware requests, recipe preferences and display capability before the platform opens a device.
Use the selected `DeviceContext` and matching queue in `prepare`. The resulting `Prepared` contains a `RenderWorld`.
Each camera has its own `RenderView` and history.

- For the standard 3D look, use `Look::request` for the scene, `Look::dress` for each view and `Look::light` for
  the atmosphere. Copy the look's hardware requests and tile preferences into the same `HostApp`.
- For sprites, follow the [2D example](SPRITE-SCENES.md). For world timing, follow the
  [match fixture](../tests/match-proof/src/windowed.rs).

## Draw cooked assets

- **Placed models.** Build a `CookedConfig::new(source, meshes)` with `MeshPlacement::model(name)` for a glTF that wears its
  own materials, or `MeshPlacement::new(mesh, texture)` for one you dress. Names are paths under the source folder without
  extensions, and transforms are in metres. Attach one `CookedAssets` to the host as a contribution.
- **Meshes on moving entities.** Prepare a `CookedRows` with one name for each entity slot, give its `selection` to the
  scene, and pass the same rows to `CookedAssets::with_rows`.
  [How cooked rows work](plans/CONTENT-LOOP/DESIGN.md#entity-geometry-lives-in-an-arena-that-never-moves)
- **A texture or volume for a pass of your own.** Name it in `CookedConfig::leased`, and hand `CookedAssets::lease()` to the
  contribution that reads it. [The rules of a lease](plans/CONTENT-LOOP/DESIGN.md#a-borrowed-texture-is-a-lease)
- **Your own GPU work.** [Write a scene effect](EFFECTS.md).

## Edit the proving ground's valley while it runs

The valley's assets do not go through `./dev scene`. Watch a copy, so that the frozen ones stay as they are:

```sh
mkdir -p tmp/my-valley
cp -R tests/v1-game/assets/showcase tmp/my-valley/source
./dev cargo run -p thrum-cook -- watch tmp/my-valley/source tmp/my-valley/store --serve 127.0.0.1:7878
```

When the watcher reports its first publication, open the valley from a second terminal:

```sh
THRUM_ASSET_STORE=tmp/my-valley/store THRUM_SCENE=valley THRUM_VALLEY_MESHES=on \
  THRUM_RECONSTRUCTION=taau ./dev cargo run --release -p v1-game
```

For Chrome, run `sh tests/v1-game/web/build.sh`, serve `target/v1-game-web` on `127.0.0.1:8765`, and open
`http://127.0.0.1:8765/?assets=http%3A%2F%2F127.0.0.1%3A7878&meshes=on&reconstruction=taau`.

Save `ground.png` or `rock.gltf` in the copy, and the running valley changes. A bad file is named in the watcher's terminal,
and the last good version stays on screen. An edit saved as several files can show a mixture until the last one arrives.
