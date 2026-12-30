# Ready to build

Pieces of [the roadmap](../ROADMAP.md) that somebody has thought through far enough to start tomorrow, in the roadmap's order.
Each says what a player or a maker gets, what cost time to find out, what must not get worse and how it is known to be done. The
other pages of this folder are whole designs. A piece leaves this page when it lands.

The numbers were measured on an M3 Max that other builds kept busy, unless a line says otherwise. Compare the two sides of a
pair, not a number with one from another day, and measure again before you choose. Files are under `crates/`.

# A designer and an agent at one running game (item 1)

## A number shows at once

A save that changed nothing but numbers, colours, vectors or text shows in a tenth of a second, however busy the Mac is.

- **Today** it goes the way of every other save, through the compiler: half a second in a small 2D game, a second in the 3D
  template, 2 to 6 s in Chrome, where the page starts anew. The other direction is built: [a value tuned in the running game is
  written into the source](../../../book/tools.md#undo-or-keep-what-you-changed).
- **The idea:** the running game takes the new values at once, in a rule, a frame function, a look or a constant. The compile
  that follows confirms them without a word, and corrects the picture if the two disagree.
- **What must be exact:** a constant in a type or an array's length, a match arm, a const function, a literal in a macro. Leave
  those to the compiler, with no wrong picture in between.
- **It may not be worth its weight** in the maker's build time or in the engine's code. Then show the measurement and take the
  slice off the roadmap.
- **Done when** `scripts/iteration_bench.py` says so before and after, on the Mac and in Chrome.

# What an ambitious 3D game misses (item 2)

## Glass

A window, a bottle, a visor, ice, a ghost and a wall that fades are drawn as what they are, by day and by lamplight.

- **Today** a glTF material that blends is cut out at half its alpha, and a fainter one is a hole (`thrum-cook/src/material.rs`,
  `thrum-asset/src/material.rs`). A shown model has no alpha.
- **What others do:** Unreal, Unity, Godot and Bevy all bend what is behind from the finished opaque picture. glTF says it in
  `alphaMode`, `KHR_materials_transmission`, `volume` and `ior`. A built-in shape should say it in one word.
- **What is there:** `thrum-render/src/synthetic/after_opaque.rs` already gives late effects one picture to refract, and water
  uses it. `translucent.rs` beside it is for leaves and cloth, not for this.
- **The hard part is one order** for panes behind one another, smoke before and behind a pane, water beyond it and the thing
  held in first person. The rebuilt edges smear what is behind a moving pane unless the pass that keeps history knows of it. A
  model that fades must not show its inside. A game without glass pays nothing.
- **Done when** these hold in motion on the Mac and in Chrome, with the cost of each pass: a lit room seen from outside at dusk,
  a bottle before a lamp, a fading wall, hair cards, and 200 panes on a street. `thrum view` and [What is not
  built](../../../book/not-built.md) then stop saying that it is missing.

# The full rate, for a game somebody makes (item 3)

## Cheaper plant shadows

The forest walk gives back 5 ms or more of the graphics chip's time, and leaf shadows look as good or better in motion.

- **Measured on 23 December 2026** with paired runs of the forest walk on the portable recipe: all plant shadows 12.5 ms of 38,
  far plants drawn as cards 6.6, near plants in the three nearest maps and their outline copies 7.0, the cut-out test on solid
  trunks 4.8. The parts overlap. The Sun's maps are kept between pictures since then, so only what wind moves is left.
- **Where it goes:** `thrum-asset-gpu/src/draw/foliage/impostor_shadow.wgsl` draws quads 1.35 times too large and reads the
  full-size atlas three times a pixel with no mips. Trunks share the leaves' caster, with its fragment stage.
- **To try, in this order:** mips and one view for a card, with a tight quad; trunks with no fragment stage; near plants left
  out of the outline copies (`drawing_layers` in `thrum-render/src/synthetic/shadow.rs`); far maps drawn in turn.
- **Traps:** the sway formula stands in three files that must agree, and cards cast only if both batches list the same plants in
  the same order ([why](../VEGETATION/DESIGN.md#near-crowns-cast-with-geometry-far-ones-with-impostors)). [Shader edits can be
  timed without a build](../../PAIRED-TIMING.md#time-shader-edits-without-a-build).
- **Done when** `scripts/paired_timing.py time --walk forest` says so on both recipes, and the 25 seconds at full speed show no
  popping, swimming or leaking light, at noon and at a low Sun.

## Rules beside the picture

A heavy tick, a save or a level load never drops a picture. [The design](lane.md) is settled, with its slices and proofs. It
lacks:

- **It names lines of an older commit.** Since then a session is kept across a code reload, a rule that hangs is watched, plays
  are kept as takes, the world can be held for a blow, and tools read late pictures (`thrum-game/src/game/play/hosted/late.rs`,
  `tools.rs`). Check each against "one owner at every moment" and correct the page before slice 2.
- **Slice 2 moves most of `thrum-game/src/game`,** so nobody else should be in there. Land slice 1 by itself first.
- **Why it matters:** 1,000 mixed bodies in contact take 7.7 ms a tick and 10,000 walkers 15, on the thread that draws. A game
  uses about one core of the processor.
- **Must not change:** any digest, recording, save or trace, except the lines the design adds to a recording, and how fast an
  agent's tools answer (`scripts/agent_bench.py`).

## A first picture in a second

A game made with Thrum shows its first picture in about a second the first time it is ever started on a Mac, exported or not.

- **Measured on 24 December 2026:** 4.7 s for the 3D template with an empty shader cache, 5 to 6 with weather, and 1.8 in Chrome
  on the same Mac. Nearly all of it is Metal compiling the standard look.
- **The machinery is there and no game gets it.** A game asks its device for ready-made shaders and for an archive of machine
  code (`thrum-game/src/game/play/hosted.rs`), but `play/mac.rs` never sets `Config::metal_preparation`. Only `tests/v1-game`
  does. [How the two work](../APPLE-PRESENTATION/DESIGN.md#pipelines-are-cooked-and-an-archive-only-saves-time).
- **To measure a true first start,** run with `DIRHELPER_USER_DIR_SUFFIX=<a name of yours>` and delete that folder under
  `getconf DARWIN_USER_CACHE_DIR` before each start. Without it Metal's cache answers and every number is too good.
- **To choose from:** shaders cooked once with the compiled engine, pipelines made side by side as pages do, what the first
  picture does not need made after it, and a scene with weather prepared once.
- **Must not get worse:** a saved engine shader still shows in under a second. A cooked shader is never stale without a word:
  another macOS, chip or shader falls back and says so. No late picture appears in the first ten seconds.
- **Done when** five first starts each of the templates, the valley and one exported game are timed before and after, with how
  many shaders the player's machine compiled and what this adds to a download.

## Coarser versions of a maker's model

Any model can go into a game, a scan or a pack with a million triangles, and it costs what it shows, with nothing to set.

- **Today** a model from a file is drawn with every triangle at any distance and stays in memory as long as the scene. [A
  wood](../VEGETATION/DESIGN.md) is the exception: its far trees are cards made from the model.
- **What is there:** `thrum-cook` already links `meshopt` for people (`src/rig.rs`), and that library simplifies meshes too,
  which is how Godot does it on import. The renderer draws hand-made levels (`MeshLod`, `thrum-asset-gpu/src/lod.rs`), which
  only grounds use. Culling already runs on the graphics chip and picks no level.
- **To hold on to:** outlines, texture seams, materials and the skin of a person, whose walk looks the same in each level.
  Leaves, railings and hair are where simplifying goes wrong: say what is done with them. Choose by the error on the screen, for
  the picture, for shadows and for what rays meet.
- **Traps:** levels are refused together with mesh stages, in words that blame the levels. Packs often come with
  `KHR_mesh_quantization`, which the cooker refuses, so a maker may never get as far as this.
- **Done when** 200 copies of a model of 500,000 triangles in a valley draw under 5 million, a film past them and past a crowd
  shows no change of level, and a saved model still shows about as soon as now.

## A 3D world costs what is awake

A 3D world costs what is awake and what is asked, as a 2D one does since [its costs were tied to what it
holds](../../design/decisions/WORLD-STORAGE.md).

- **Signs, from 24 December 2026 and from reading:** a hundred leaves and one walker on a river took 1.8 ms a tick in a test
  build. The step visits every body to gather it and to write it back, asleep or not (`thrum-game/src/physics3d.rs`). Each car
  finds its body by a search from the last one found (`physics3d/cars.rs`).
- **Profile these shapes first:** 300 crates at rest with ten that move, 5,000 asleep, 200 walkers in a town, 100 leaves on a
  river, 2,000 movers with three queries each.
- **The pattern to copy** is `thrum-game/tests/capacity.rs`, which counts what is looked at instead of the time. It has no 3D
  case.
- **Must not change:** answers, digests, recordings and saves (`scripts/dynamics3d_conformance.py`, on the Mac and in Chrome).
- **Done when** a table of the five shapes in release is better, and a count fails when the old cost is put back.

# Hand it over ready to use (item 4)

## A finished game to give away

A maker says once what the game is called, its icon, version and identifier, and it looks like a game wherever it arrives.

- **Today** (`thrum-cli/src/export.rs`, `export/ios.rs`): the Mac app has no icon, its identifier is always
  `org.thrum.sdk.<package>`, its build number is always 1, and only an ad-hoc signature seals it, so macOS stops a friend who
  downloads it. The iPhone project has no icon, which the App Store refuses, and the page none, nor a picture for a link.
- **Cheap and worth it at once:** the game category and Game Mode keys in the Mac's `Info.plist`. macOS then gives a game in
  full screen priority over background work.
- **To build:** one place for the name, icon and identifier, in the manifest or on `Game`. With nothing said, a picture the
  engine takes of the game. A build number that rises by itself. `thrum export` signing and notarising through Apple's tools,
  with keys that stay in the maker's keychain and are never read, printed or stored. Say first that a first export compiles the
  shipping engine, six minutes on a busy Mac.
- **Done when** exports of three templates are opened as a stranger would find them, each missing thing is refused in plain
  words, and [the shipping chapter](../../../book/ship.md) takes somebody who never shipped anything the whole way. Signing with
  a real identity needs a maker who has one.

# Good to look at with nothing set (item 7)

## The first picture of a new game

Somebody who runs `thrum new` with `3d`, `first-person` or `stealth` sees a place they want to walk into.

- **Today** `tests/fixtures/pictures/template-3d.png` shows strong light on plain blocks, with cones for trees.
- **Far better pictures use the same public calls:** `examples/woods`, `meadow`, `dale` and `valley`. The templates were written
  before hills with soils, grass, woods, lakes, weather and [shapes from numbers](../../../book/shapes.md) existed.
- **Three small places with one idea each:** something near, a way in, something far that pulls, one strong light, few colours,
  and things that move. The same goals, lessons and tests of the rules stay.
- **Only what is made in code or lies in the repository.** New models and sounds [wait for the
  owner](../ROADMAP.md#waiting-for-the-owner).
- **The code is the lesson.** If a picture takes forty lines where one call should do, the public crate lacks that call.
- **Must not get worse:** the time to the first picture, 60 pictures a second in full screen and in Chrome at 1920 by 1080, and
  an exported page by more than a megabyte.
- **Done when** each place holds at noon, at a low Sun and at night, from the start and from the worst corner a player can
  reach, on the Mac and in Chrome, and nobody who is shown it calls it a prototype.

# Next

## What meets what, and 2D bodies

A maker decides which layers meet, and a 2D game has the bodies that a 3D game has.

- **Today** every body meets every other ([what is not built](../../../book/bodies.md#what-is-not-built)). So bullets that are
  bodies hit friends, and no body is a ghost. A 2D body has one shape, no joints, no sensors, and no sweep, so two small fast
  ones pass through each other. A 3D body takes [the hulls of a model](../../../book/models.md) already.
- **One line for a scene** that says which layers pass each other, read by both steps where pairs are found. It holds for
  bodies, walkers, sweeps, sensors and joints, and may change in play, so it is part of the world: in digests, saves and
  matches.
- **2D takes the words of [3D joints](../../../book/joints.md).** `thrum-dynamics3d/src/step/` has the sweep (`fast.rs`), the
  joints and the smoothed seams that 2D lacks. [Ropes in 3D](joints.md) are a design of their own.
- **Done when** a pinball table and a rope bridge in 2D, a rockslide in 3D and a team game's bullets each give one digest on the
  Mac, in Chrome and on the simulator, with what each costs a tick, and plays recorded before are unchanged.

## Shots

An agent or a designer writes a scene as a shot list, and it plays in the game, can be skipped, and looks like film.

- **Today** a rule moves the camera and people by hand, with `PhaseClock`, `Camera3d::ease_to` and springs.
- **The sequence is a content file** that shows as it is saved: shots with an eye, what it looks at, a lens in millimetres,
  focus, a move and a cut or a blend; people who walk to marks and play clips; sounds, words, and events that a rule hears.
- **It runs by the world's clock,** so that saves, replays, rewinds, guests and tests hold. What a skipped scene would have done
  is done. The camera goes back to the player without a jump.
- **Focus and blur by motion** come with it. [Their order among the other camera effects is
  settled](../POST-PROCESS/DESIGN.md#known-limits). Blur is a player's choice.
- **Done when** somebody who did not build it writes half a minute with two people, a door and a lamp at dusk from the book. It
  plays into play and out of it, and is skipped, saved in the middle and replayed.

## Rooms without walls for the maker

A world has room for what is put in it, a component can hold a name or a list, and a place is written one way.

- **Today** the 257th entity stops a game that says nothing (T0302, `DEFAULT_MAX_ENTITIES`). A component refuses `String` and
  `Vec` (T0101); it holds `Text` and `List` of a fixed size. A frame function gets places as three bare floats, a rule as a
  vector of `Num`, and a plain `0.5` in a rule needs `num(0.5)`.
- **Room costs the rules almost nothing:** 1.9 µs a tick with room for 256 entities and for 16,000 (25 December 2026).
- **The host is what stands in the way.** It sizes its rows on the graphics chip from the declared capacity when a scene is
  prepared (`thrum-game/src/game/play/hosted/prepare.rs`), so a world that grows needs a larger set made without a late picture.
  The capacity is also part of a match's identity (`game/host/matches/identity.rs`), so two sides must grow alike.
- **Done when** the templates and outside games lose their `max_entities` lines, 20,000 entities come one at a time with no late
  picture, and an inventory kept as a list goes through a save, a replay, a match and a live edit. No inexact number enters the
  world unseen, and a game that uses none of this digests as before.

## 2D from an artist's files

A 2D game is made from the files its artist has: a level drawn in LDtk, characters from Aseprite, a sky in layers behind.

- **Today** levels are rows of characters, sheets are PNG files with a small text file, and nothing scrolls by depth. Two
  outside games wrote parallax by hand and merged sheets that had nothing to do with one another.
- **LDtk:** layers, automatic tiles as drawn, solids by value, entities with their fields as prefabs and marks, several levels
  in one world. **Aseprite:** clips by tag, frame times, slices as anchors. Both formats are openly documented. Make the test
  files with a script, and take nothing from share-alike code.
- **Seven sheet slots** is the limit people meet. [Sheets of one kind and unit share a
  slot](../../../book/sprites.md#how-sheets-share-a-scenes-slots), so it is met by art of many sizes. Other engines page sheets
  into a texture array.
- **People who find their way in 2D** are [slice 6 of the minds' design](minds.md#slices). A level seen from the side needs
  ledges and jumps besides.
- **Done when** a small platformer and a small game seen from above each come from one `.ldtk` and one `.aseprite` file with
  under a hundred lines of rules, and a saved file shows in the running game with the player where they stood, on the Mac and in
  Chrome.

## A game at rest costs nothing

A title page, a pause menu or a puzzle that waits makes no new picture, and a battery or a small phone is spared.

- **Today** a still scene is drawn at the display's full rate, and nothing reads Low Power Mode, a phone's memory warning or how
  much graphics memory the device recommends. The governor hears heat, but only once the machine is hot.
- **A picture may be left out** when the world, the camera, the interface, the effects and the sky's clock stand still and what
  gathers over several pictures has settled. The first key, touch or change shows as soon as it does now.
- **Memory, 25 December 2026:** the 3D template drawn at 960 by 540 held 443 MB before a game has any art. 212 were the Sun's
  shadow maps, which have one size whatever the picture's, and 84 had no owner in the account (`thrum-render/src/memory.rs`,
  `synthetic/shadow.rs`). MetalFX keeps the histories of its stand-in too ([why](../APPLE-TILE/DESIGN.md#known-limits)).
- **Done when** a paused 2D game sends under two pictures a second, the power that macOS reports falls by more than half on a 3D
  title page, and the template holds under 350 MB with a phone's budget and a picture judged the same.

## When something fails for a player

When the graphics device is lost, a window closes or a game crashes, the player keeps their game and is told what happened.

- **Worst first: a page freezes for good.** The engine can recover (`request_graphics_recovery` in `thrum-app/src/web.rs`), but
  `thrum-game/src/game/play/web.rs` never tells the page of the loss, and `play.html` and `export.html` never ask. Methods are
  handed to a page one by one in `publish`, so a new one must be added there and called in both pages.
- **The shells differ.** An SDK game's world stands still during a loss on the Mac and the iPhone and runs on in Chrome. Choose
  one rule. The iPhone app ends itself after three failed tries with no pause between them.
- **A crash leaves nothing.** A window opened from the Finder just vanishes. Every game can already be recorded as its inputs,
  so keep a rolling recording in finished games, write it beside the saves with the error, and offer it at the next start. It
  opens on the tick that failed. Send it nowhere.
- **Done when** a browser check that destroys the device in play sees a new picture within two seconds with the same digest, and
  an exported template with a planted panic leaves a file from which `thrum trace` reaches the same tick and error.

# Three sweeps of small faults

They have no roadmap item, but a defect that a player would notice goes before features. [Known faults](../FAULTS.md) lists them
one by one. Most were found by reading and never run, so begin each with a test that fails, and mend a group in one go.

- **Bodies never stop without a word.** One body past the edge of the numbers is named today (T0252) and still stops every
  other. What falls off a level gets there in about 80 seconds in 3D. The rest of the world should carry on. For a crate that
  catches between two boxes in 2D, copy `thrum-dynamics3d/src/step/seams.rs`. *Done when* digests move only where the old answer
  was wrong, recorded again with `scripts/sim2d_conformance.py` and `scripts/dynamics3d_conformance.py`.
- **Saved art always ends in the right picture.** [A bad source keeps its last good
  product](../CONTENT-LOOP/DESIGN.md#a-bad-source-keeps-its-last-good-product), except a sprite sheet: its group is packed
  without it, so its sprites vanish (`plan` in `thrum-cook/src/cooker.rs`, where the group's name hides the sheet's). *Done
  when* that holds, and a scene with hundreds of copies of a rock opens it once, by count, on the first load and on a reload.
- **A 2D level costs what is in view.** Every row of the world is visited and sent for each picture (`SpritePass::upload` in
  `thrum-render/src/sprite/pass.rs`). Cull the drawn list and not the kept order. [The
  design](../RENDER-2D/DESIGN.md#known-limits) gives the causes of crowds that flicker, circles with steps and lamps that stay
  dark. *Done when* 100,000 tiles with 200 movers cost what a small level does, with the same picture at the view's edges.
