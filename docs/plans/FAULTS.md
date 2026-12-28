# Known faults

What is wrong in Thrum today and nobody is mending, so that nobody has to find it twice. What somebody has begun to mend is
[in hand](ROADMAP.md#in-hand), and the slow first visit to the website's two scenes with water is there. The change that mends
a fault deletes its entry, and a new fault that nobody mends at once is written here.

Each area begins with what a player or a maker notices first. The word at the end says how a fault is known:

- **Seen**: somebody met it in a running game or a test. **Measured**: with a number.
- **Read**: found in the code and still there on 26 December 2026, but never made to happen. Write a failing test first.
- **Older**: seen on 24 or 25 December 2026, before later changes to the same part. Look again before you work on it.

What was never built is not a fault: that is in [what is not built](../../book/not-built.md) and [the roadmap](ROADMAP.md).
Paths that begin with `game/` or `frame/` are in `crates/thrum-game/src/`.

The [review findings at `822bd8f`](FAULTS/822bd8f/README.md) include a searchable catalogue of reports to
check against today's code. One change may settle more than one report.

## Saved games

- A save can replace a good checkpoint with one the same game refuses to open. In
  `crates/thrum-game/tests/save_profile.rs`, advancing from 99 to 102 crosses the validator's limit of 100.
  The writer checks the byte limit, but the validator runs only on reading (`crates/thrum-game/src/save.rs`,
  `SlotBytes::encode_at` and `read_at`). Try opening the replacement before giving up the old slot. Read.
- A capture of 80 unparented `Kept<()>` rows sharing the name `coin` fits in a 1 KiB slot at 896 bytes.
  Reading them needs more than the 4 KiB allocation allowance (`crates/thrum-game/src/save/kept.rs`).
  Check that every accepted capture can be opened within the reader's limits. Read.
- A write already in progress can clear a newer request to keep a backup. In
  `crates/thrum-game/src/save/disk.rs`, `Shared::drain` drops the lock while it writes, then clears the
  request for that path even when it did not use it. Request the backup while the first write is waiting. Read.
- In two browser tabs the same backup name can be chosen from different snapshots. The second tab's
  `slots.put` can replace the first tab's only copy of an unreadable save. Reserve an unused name inside
  the transaction that makes the backup (`crates/thrum-game/src/save/browser.rs`). Read.

## Light and sky

- On an M3 Max, `./dev pictures doorway gunsmoke template-first-person clearing` differs from six references
  at `fbb78c0`. The room in `doorway` is much darker on both recipes, by 43 of 255 on average.
  The other four differences are smaller. Measured.
- Two atmosphere reference pictures differ on the M2 Pro with macOS 27.2.1, also at `8d79207`.
  `above_ground_bytes_preserved` reads 9119 where the fixture has 9117 at h3 pitch0 (4,10,1).
  `light_modes_match_the_pre_split_pixels` first differs at byte 2245. Measured.
- A scene with no weather is far too bright after the game has been in a scene with `Weather::storm()`: 37 of 255 off, and
  still so 150 pictures later. Go from the first to the second and back to see it. Measured.
- A cut under a storm sky takes 62 ms, where it took 31 before clouds were lit whole in their first picture. What the view sees
  could be lit first and the rest after (`crates/thrum-clouds/src/layer/light_cache.rs`). Measured.
- In Chrome a lamp shines through the hills of a `Terrain`: the ground draws nothing into a lamp's shadow map
  (`crates/thrum-land-gpu/src/lib.rs` has no `draw_lamp_shadow`). Read, and [the book says so](../../book/light3d.md).
- Rock and grass on a steep slope far away are drawn out into streaks down the slope, because far ground is painted from
  above. `examples/dale` from 60 m up shows it. Older.
- Far trees slide at the foot in a strong wind, since the whole picture of the tree moves, and they go dull against the Sun,
  since no light comes through their leaves (`crates/thrum-asset-gpu/src/draw/foliage/impostor.wgsl`). Read.
- Cooked ground changes its level of detail at once, with no margin and no blending, so far ground can pop when the camera
  moves to and fro or the picture's scale changes (`crates/thrum-asset-gpu/src/lod.rs`). Read.
- A model with cut-out leaves or bars throws the shadow of its whole cards where rays are traced: every ray mesh is marked
  opaque (`crates/thrum-asset-gpu/src/ray_mesh.rs`). Read.
- A dim room shows soft blotches of bounced light in its first second, and a closed room by day is a little blue. Older.

More about clouds is under [their known limits](CLOUDS/DESIGN.md#known-limits).

## Water

- At a spring supply of 1.5 m³/s the middle of the sheet leaves at 1.06 m/s between stored flows, against
  1.67 m/s in a fresh solve. It falls 44 cm short on the way to a level pool at 12 m. `mix_fall` blends
  speed, depth and discharge separately, so speed times depth need not give the discharge. Measured.
- Change `spring.stage` from zero to 0.4 in a single tick. The whole approach to the brink wets at once,
  then dries just as suddenly on closing. The last water over the lip still runs its course. At high flow
  the turn over the rock is much the same from bank to bank. Seen.
- At 2.77 s in `player.spill` the current stops at the first wet cells instead of spreading into the receiving pond.
  From above the fall at low sun, the bubbles in its pool also thin out along a straight line at the lake. Seen.
- On climbing out of the ford at 5.5–5.8 s and 11.87–12.13 s in `player.ford`, the waterline looks like a
  thick blue-grey sheet. There is little broken reflection of the trees in it. Seen on Metal and Chrome.
- The puddle reflects the posts but picks up little colour from the orange float in `player.ripples` at 5.5 s or the
  yellow boots in `player.tread` at 4 s. Seen.
- At 5.13 s in `player.ledge` a rectangular fan of runoff slides over the rock. Some thin streams break into bright
  beads and lose their splash at the pool. Seen.
- The reef breaker has an even rim at 8.33 s in `player.break`. A few dark pixels blink at the far bank in
  `player.crossing` at 3.70 s. Seen.
- In calm water the first crest of a launch's wake can catch the sun in a ruler-straight line to the edge of the
  picture. From the quarter on a lake at 5 m/s the stern throws spray in regular puffs. The opening estimate
  assumes a straight approach for up to 3.6 s. At 5–5.6 s in `player.crossing` the bow pitches but throws
  little extra spray as it meets the other boat's crest. Seen.
- Leaves that settle on a lake come to rest as one thin arc about 9 m wide. Older.
- Even rain leans the same way in any wind: its streaks have a fixed one (`crates/thrum-water/src/rain.rs`). Read.
- Ground wetted by even rain cannot be saved: `GroundStores` and `RainExchange` have no encoding
  (`crates/thrum-rain-model/src/ground.rs`, `interval.rs`). Read.

## Bodies and people

- One body that falls out of the level ends the whole game with T0252 after a minute or so. [The book tells makers to despawn
  it](../../book/bodies.md#when-a-step-is-refused), but a player whose maker forgot loses the game (`physics.rs`). Read.
- In 2D a pile that sleeps stays on the floor when a rule turns gravity round, while bodies that are awake rise. Nothing wakes
  it, as the 3D step does (`crates/thrum-sim2d/src/bodies/solver.rs`). Read.
- A 2D crate may catch or hop where two solid rectangles lie side by side, or down a wall of tiles. The 3D step handles such
  joins (`crates/thrum-dynamics3d/src/step/seams.rs`) and the 2D step does not. Read.
- In 3D the distance from a box or a capsule to a box is wrong for about 1 pair in 10,000 random ones, and a box that is
  swept misses an overlap in up to 1 of 100 (`crates/thrum-sim3d/src/hull.rs`, `sweep.rs`). Mending it moves kept digests.
  Measured.
- A long shot or sight line over a terrain looks at every cell of the box round it, not only those along it
  (`crates/thrum-sim3d/src/fixed/piece.rs` gives the heightfield the whole bounds). Read.
- In a development build each pair of 3D shapes that a quick test ruled out is tested again in full, so collision looks far
  slower than it ships (`debug_assert!` in `crates/thrum-sim3d/src/pair.rs` and `sweep.rs`). Read.
- In `crates/thrum-npc` some steps do nothing and say nothing when they run beside another step, such as a noise beside a
  walk: the step never ends (`_ => None` in `src/routine/side.rs`). Read.

## 2D and menus

- A button that is being hammered as a menu opens can choose something the player has not seen: the menu takes presses at
  once, though the router can wait (`router.open` in `game/play/hosted/interface.rs`). Read.
- With more lamps than a scene's limit, one beside the player can stay dark while lamps far off the screen are lit: the limit
  is spent in the order of the entities, before anything asks what is in view (`frame/light.rs`). Read.
- Sprites of a crowd at nearly the same height can swap places from tick to tick. `SpriteScene::order_band` stops that, and
  games never get it (`game/play/hosted/shapes.rs`, with `allow_picture_transform` in `extraction.rs`). Read.
- A large circle or triangle on an entity shows steps, as it is a picture of 16 by 16. `Draw2d::circle` is smooth
  (`game/play/hosted/shapes.rs`). Read.
- Light above white is cut off in a 2D game on a Mac screen that can show it: no game made with the public crate says that it
  supports it (`supports_edr` in `crates/thrum-app/src/game.rs`). Read.
- One lit scene makes every scene of the game pay for the light passes, and sharp ones if any is sharp (`scene_lighting` in
  `game/play/hosted/flat.rs`). Read.
- Each picture walks through every sprite and tile of the level, also those out of view, so a large level costs processor
  time (`crates/thrum-render/src/sprite/pass.rs`). Read, and not measured.
- `TestScreen` moves a menu's focus by a rule of its own and not by the router that games use (`Interface::key` in
  `frame/ui.rs`), so a test of a menu with columns can pass where the real one goes elsewhere. Read.

## Content

- A typing error in one `*.sheet.ron`, saved while the game runs, takes that sheet's sprites away until it is mended. The last
  good sheet is looked for under the wrong name (`plan` in `crates/thrum-cook/src/cooker.rs`). Read.
- A good save that is still on its way to the graphics chip is thrown away when a save that is refused follows it
  (`mailbox.refuse` in `crates/thrum-asset-gpu/src/load.rs`, `live.pending` in `lib.rs`). Read.
- `sword.png` and `sword.linear.png` in one folder are both refused, "several sources map to one logical name", though anybody
  would name a colour map and its data map so (`classify` in `crates/thrum-cook/src/cooker.rs`). Read.
- A clip whose length is a hair over a whole number of steps gets one step more and drifts up to 3 mm from its keys, and a
  STEP key becomes a slide (`steps` in `crates/thrum-cook/src/rig.rs`). Mending it changes cooked bytes. Measured.
- While a game is being written, a scene with hundreds of copies of one rock opens and checks that rock once for each copy. In
  Chrome this is on the page's own thread (`open` in `crates/thrum-asset-gpu/src/load.rs`). Read.

## Online

- When a rule fails on a host who plays in a window, the guests read "The host ended the match." A host without a window says
  that it was an error (`game/multiplayer/closing.rs`). Older.
- A guest whose line dropped just before the host left reads "Returning to the match" for a minute, though every try fails.
  Older.
- A guest who joined with a pasted ticket and quits keeps their seat for the whole grace, though they cannot come back. Older.

## Tools

- Export can delete a maker's own files. `Staging::new` accepts a folder with an export marker without
  checking its owner or contents. `Staging::publish` removes the folder even if a file arrived during
  the build (`crates/thrum-cli/src/export.rs`). Check both cases in a disposable folder and preserve the
  old export until the replacement succeeds. Read.

- `thrum shot` says nothing when the game's `main` does nothing. Seen.
- While a save is taken over, an agent that asked for a picture waits up to 8 s and is not told why
  (`crates/thrum-cli/src/mcp.rs`). Measured.
- When a page is replaced during a call, only `status` is asked again, and other calls can come back with no answer (the same
  file). Read, and not met in 139 pictures.
- `thrum listen --only` with a name that is spelt wrong started the game five times and printed its error ten times. Older.
- `thrum-cook release-folder` deletes the old folder before it renames the new one, so a rename that fails loses both. It also
  deletes files that somebody put inside `data/`, `scene/`, `page/` or `store/` without a word
  (`crates/thrum-cook/src/release.rs`). Read.

## Chrome

- When the browser takes the graphics device away, a game's picture freezes while its rules and sound go on, with no message.
  Only a reload helps. The shell can recover (`request_graphics_recovery` in `crates/thrum-app/src/web.rs`), but neither
  `game/play/web.rs` nor the pages in `crates/thrum-cli/support/` ask it to. Read.
- The thin lines of the view of what is solid are broken: the picture is rebuilt over time after they are drawn, and nothing
  tells that pass to keep them (`game/play/hosted/overlay.rs`). Seen.
- A 2D game full of sprites may lose milliseconds: two functions return from inside a `switch`, a form that cost 3D surfaces
  4 ms (`crates/thrum-render/src/sprite/pass.wgsl`). Read, and not timed.
- An exported page is optimised as one program, which takes 88 s in place of 5 and makes it 3 % larger. Measure that apart
  from the rest and probably turn it off (`as_one` in `crates/thrum-cli/src/engine.rs`). Measured.

## The Mac and the iPhone

- A lost graphics device stops the world of a game until a new one is ready. On the Mac, if the first try fails, it stays
  stopped until somebody presses R, which only the window's title says (`crates/thrum-app/src/app.rs`). Read.
- On the iPhone three failed tries in a row, with no pause between them, end the app, and the message says the world is still
  running (`RECOVER_ATTEMPTS` in `crates/thrum-app/src/ios.rs`). Read.
- On the Mac a game that draws no interface never sees the key L: the window takes it to reload files (`set_key` in
  `crates/thrum-app/src/app.rs`). Chrome gives it to the game. Read.
- A closed window can leave its process running for up to 25 s when a graphics call is stuck (`finish` in the same file). Read.
- A refresh rate changed in System Settings is not noticed until the window moves, except by a scene that shows light above
  white (`crates/thrum-app/src/app/display_link.rs`). Read.
- The iPhone's threads that make pictures ask for no higher priority, as the Mac's do, so a busy phone may drop pictures
  (`crates/thrum-app/src/ios/render.rs`). Read. No phone has run it.
- On a phone the prompts show keys until the first touch. Older.

## The tests and the build

- In the same `thrum-game` test process, run `a_game_goes_on_without_what_will_not_come` followed by
  `a_slot_the_game_cannot_read_is_kept_beside_the_new_one` on one test thread. Both pass alone. Together
  the second fails with T0210 because `game/play/hosted/loading.rs` registers `BOULDER` for later games
  as well as its own. Isolate that declaration in the fixture. Seen.

- These can fail on a busy Mac and pass alone: `a_long_play_forgets_its_beginning_and_no_more_than_that` and
  `live_buffer_forgets_its_beginning_and_exports_from_an_image`. Seen.
- These came near their limit of 30 s on a busy Mac: `two_traces_started_together…`, `a_layer_comes_in…`,
  `the_herd_takes_turns…` and `both_boats…`. `sea_reads_the_overlaid_reflection…` came near its 60 s. Older.
- `match-proof prediction long a0` stopped at `assert!(!view.predicted)`
  (`tests/match-proof/src/memory/faults/prediction.rs`). Nobody has looked into it. Older.
- No check links a game to the engine's shared library as `thrum run` does. The compiler once crashed there on code that every
  other check had passed, so run `scripts/iteration_bench.py` before a push that changes the public crate's macros. Seen.
- No test notices when a link is no longer woken as the game makes room for reliable messages (`receive` in
  `crates/thrum-transport/src/link.rs`). In Chrome a match would then hang. Read.
- `shadow_parity` in `tests/v1-game/tests/mesh_stage_gpu/valley.rs` saves pictures of two ways of drawing and never compares
  them. Read.
- `every_hook_reaches_a_member_behind_the_list` tries about ten of some 65 hooks, so a new one that a list of effects
  forgets passes (`crates/thrum-render/src/contribution/list.rs`). Read.
- `tests/v1-game/web/build.sh` without `--proving` did not compile: `weather` was not found
  in `tests/v1-game/src/browser.rs`. Older.
