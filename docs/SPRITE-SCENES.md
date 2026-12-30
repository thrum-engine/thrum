# Draw sprites without the SDK

Making your own game? Start with [Make a game with Thrum](../book/README.md).

This page is for an engine scene, a tool or a test that gives sprites to `thrum-render` itself. The SDK does everything
here for a game. [The design](plans/RENDER-2D/DESIGN.md) explains drawing order, motion between ticks, colour and light,
and is worth reading before you change how sprites draw.

`tests/crowd-2d-view` is the example. It turns the published bodies of a 2D simulation into sprites and follows a
player.

```sh
./dev cargo run --release -p crowd-2d-view
python3 scripts/render2d.py crowd-still --target mac-metal --output tmp/crowd-still   # one picture, no window
```

The [harness](../tests/crowd-2d-view/src/lib.rs) shows how a low-level scene reports its host requirements and
hands the renderer to the shell. Keep new fixtures in the test workspace.

## Prepare

1. Build a `SpriteScene`: `new` with an `EmbeddedSheet` built into the program, or `empty`, then `add_cooked_sheet` for each
   [cooked sheet](SPRITE-SHEETS.md). Embedded sheets come first. A scene holds eight.
2. Set `world_capacity` to the world's slot capacity, spawns included, and `row_capacity` to the most frame rows one picture
   will carry. Rows past either are dropped and counted.
3. Return a `HostApp` from `Game::host_app`. Set `supports_edr` if bright tints or additive sprites can use
   extended range on the display.
4. In `Game::prepare`, put the render extent and optional surface in `FrameConfig`. Call
   [`RenderWorld::new_2d`](../crates/thrum-render/src/runtime.rs) with the selected device context, queue, world,
   source, sprites and requests. Return `Prepared::inline(host)` for a world that steps on the render thread.

## Give it the world, once a tick

In `SceneSource::extract_sprites`, visit the tick page and call `SpriteSink::push_pair` for each entity, with its slot,
generation, stable identity and `SpriteRow`. Pass the last tick's pose only when the same entity was in the same slot and
generation on the tick before, in the same timeline. The GPU then moves it smoothly between the two. With `None` it appears
at its new place. Choose animation frames from the tick, so that they hold in a pause and repeat in a replay.

## Give it a picture, once a frame

`SceneSource::sprites` returns the view, a centre and pixels per world unit, with X right and Y up, and the frame rows. A
**frame row** belongs to this picture alone: a cursor, a damage number, a mark. It has no identity and no smoothing.

To restyle a moving entity for one picture, implement `sprite_picture` and return `SpriteAppearanceChange`s: another frame,
a tint, a flash, a turn, a mirror, hidden or not. Implement `sprite_view` as well, which gives the camera while the host is
being created or resized. The row must have been marked when it was pushed:

- `allow_picture_appearance` permits those changes.
- `allow_picture_transform` permits scale and offset too. The order band below then treats the row as near every other.

A change lasts one picture, so give it again for as long as it should show. A stale one, or a turn that is not finite, is
dropped and counted.

## Choose order and scale

- Layers draw from low to high. Within one, a lower sprite on the screen is in front, by `-y`, unless you give a sort value,
  such as the foot of a tall sprite.
- In a packed crowd, neighbours flicker as they pass each other. Raise `SpriteScene::order_band` from 0 until it stops: the
  crowd view uses 0.06 units. Put a mark that must cover a body on a higher layer, because a band lets it fall behind.
- For pixel art, make the scale the sheet's density times a whole number, and put texel edges on pixel edges. When the
  drawable has an odd width or height, move the centre half a pixel on that axis. When the window grows, show more world
  rather than a scale between two whole ones.
- Sprites blend in linear light, so a half-transparent white over black looks brighter than in most paint tools.
