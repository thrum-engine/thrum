# A courtyard in afternoon sun

A path leads through the wall past a copper pot. Pull the Sun down toward the horizon and watch the shadow of
the doorway cross the paving. Switch on exposure zones to see how much light reaches the picture.

## Run it

From the engine checkout, `./dev starter` runs the Mac game and `./dev starter --web` serves the same game
for Chrome. F1 opens the [tools page](../../book/tools.md). The Sun controls change its elevation and azimuth.
The display toggle changes the lens. Each setting belongs to this screen.

For a 1600 × 900 picture without a window, run this from the checkout.

```sh
python3 scripts/device_lock.py gpu --wait 60m -- env THRUM_CAPTURE_PNG=tmp/courtyard.png ./dev starter
```

## Make your own scene

Start with [your first 3D game](../../book/first3d.md). For a variation in this workspace, copy this folder
under `examples/`, give the package and binary unique names in `Cargo.toml`, and match the crate name in
[src/main.rs](src/main.rs) and [tests/it.rs](tests/it.rs). Use `./dev scene examples/your-folder` to run it.
Use the same [SDK](../../book/run.md) for a standalone game.

1. Choose the sky, ground, camera and lens in [src/lib.rs](src/lib.rs). `Game::scene` registers the scene.
   `scene.each_frame` reads local settings and draws with `f32` values. It cannot change a simulation rule.
2. Place the [models](../../book/models.md) in [src/rules.rs](src/rules.rs). The `on_enter` rule spawns
   each transform with its model. Positions use metres, +Y points up and the ground lies at zero. Use
   `num(-0.3)` for a fractional distance. Rules run in written order.
3. Put your [art](../../book/art.md) under `assets/`. The cooker generates [src/art.rs](src/art.rs)
   and its scenery from those files. In [weathered.wgsl](assets/weathered.wgsl), `shade_surface` changes the
   material before the renderer lights it. The lamp also has a `Light3d` so it casts light on its neighbours.
4. Run `./dev cargo test -p thrum-starter --no-default-features --test it` on this example. Its
   [headless test](tests/it.rs) checks that the display changes while the world digest stays the same.

For a ring of rotated models see [stones](../stones/README.md). For paint on one mesh see
[the lighthouse](../lighthouse/README.md).

## Asset provenance

[generate.py](generate.py) writes every mesh except the rock. Repeating the recipe writes the same bytes.
`assets/meshes/rock.gltf`, `rock.bin` and `assets/textures/white.png` are byte-for-byte copies from
`tests/v1-game/assets/showcase/`. The repository's Python recipe `tests/v1-game/assets/showcase/generate.py`
generated them at commit `a5f29b7` with no third-party content. They are covered by the repository's own terms.
Thrum has no distribution licence yet.
