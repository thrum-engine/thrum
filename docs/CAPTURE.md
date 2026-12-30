# Seeing the engine

This page is how you look at what Thrum draws, as pictures and as motion, with nobody at the screen. The capture takes
its pictures from inside the renderer, so what you review is the frame the player would have been shown, and no window,
screen recording permission or person is needed.

| You want to see | Use |
|---|---|
| One picture of a game | `thrum shot frame.png`, or `thrum run --offscreen` ([the SDK's guide](../book/run.md)) |
| A turn of a game, kept and compared | `thrum takes` ([takes and markers](plans/PLAY-REVIEW/DESIGN.md)) |
| Whether the whole engine looks right in motion | [The visual battery](#visual-battery) |
| A storm, mist or front passing over the water scene | [Weather passages](#weather-passages) |
| The proving ground in one exact case | [Mac](#mac-engine-capture), [Chrome](#chrome-webgpu) or [simulator](#ios-simulator) capture |
| What weather costs at play speed | [Weather in play](#weather-in-play). For two versions of anything, use [paired timing](PAIRED-TIMING.md) |
| A real Mac window | [Unattended AppKit windows](#unattended-appkit-windows) |

Judge motion in motion. A still cannot show a flicker, a swim or a late shadow, and a capture that is technically
complete says nothing about whether the scene looks good.

## How a frame is taken

1. A **driver** offers the renderer a chance to draw. On the Mac this is `Offscreen` in
   `crates/thrum-app/src/offscreen.rs`, which stands in for the display and nothing else: the world thread, the frame
   limits, interpolation and overload are the ones a player gets.
2. The renderer draws, and the **tap** in `crates/thrum-render/src/runtime/submitted_capture.rs` copies the finished
   image in the same submission. With the tap off it creates nothing.
3. The copy arrives with its own record: its tick, how far it sits between ticks, when it was submitted, and which
   device and presenter drew it.
4. The **writer** (`crates/thrum-app/src/capture_writer.rs`) hashes each original frame, then compresses the difference
   from the frame before, on threads of its own.
5. A script checks that every frame arrived, in order and with the right hash, and packages pictures and a movie.

The renderer owns the tap and its buffers, `thrum-app` the clock, the driver and the writer, the game its scenario, and
the script the verdict. The Chrome and simulator captures read the same tap.

## Decisions that bind

- **Copy the submitted frame, never draw it again.** A second drawing has other histories, exposure and timing, so it
  can look right when the player's frame did not.
- **The tap never blocks the renderer.** When its buffers are full it submits the frame without a copy and counts an
  **omission**. A sequence with an omission is incomplete, because the lost frame may be the faulty one. A larger buffer
  only puts the loss off.
- **`--admission wait` holds the next frame back instead**, until a buffer is free. Every submitted frame then has a
  picture and load shows as wider gaps. Such a run can say nothing about frame rate, so `omit` stays the default.
- **Time is real or declared, and labelled.** `realtime` runs on the clock and keeps every stall. `fixed` steps a
  declared schedule and is smooth however slow the drawing was, so it proves how a frame looks and never how the game
  runs.
- **A captured run is not a timing.** Reading back 1920 × 1080 at 120 frames a second moves about a gigabyte a second.
  Time with the capture off (`--observer-only`).
- **An incomplete Mac capture answers 75 and is not tried again by itself.** A crash or a wrong hash is a failure. The
  Chrome and simulator captures have no such answer: whatever stops them is a failure.
- **No screen permission.** The Chrome and simulator captures refuse to run unless macOS denies them screen recording,
  and the Mac capture records whether it was denied. This proves that the pixels came from the engine and not from the
  desktop.
- **The supervisor ends Chrome.** Chrome starts through a small launcher app, which gives it an identity macOS can deny
  permission to. `scripts/browser_capture_shutdown.mjs` asks that launcher to stop it, because the exit of the command
  that opened the app does not prove that Chrome has gone.

What is captured is the engine's image. AppKit and UIKit controls, page elements, the compositor and the panel are not
in it.

## Mac engine capture

Build first, then hold the GPU only for the capture. Compilers and cookers beside a capture slow its disk.

```sh
./dev cargo build --locked --offline --release -p v1-game
./dev cargo build --locked --offline -p thrum-cook
target/debug/thrum-cook cook tests/v1-game/assets/showcase tmp/my-look/valley
python3 scripts/device_lock.py gpu -- \
  python3 scripts/capture_v1_runtime.py --binary target/release/v1-game \
    --store tmp/my-look/valley --output tmp/my-look/pan --case pan --mode realtime
```

It needs FFmpeg, `zstd` and Swift, and 16 GiB free. The output holds `manifest.json` (what was built, asked for and
seen), `runtime.json` (one row a frame), `preview-1x.mp4`, `contact.png` and the lossless frames.

- `--mode realtime`, `fixed` or `still`, one settled frame.
- `--case` chooses the scenario, and `--help` lists them. `pan`, `route --route FILE`, `checkpoint --params FILE` and
  `clouds-inspect --cloud-take FILE` cover most looks. `render-stall`, `input-stall` and `writer-slow` are faults on
  purpose.
- `--source sdr` is the displayed image. `scene-linear` is the light before exposure and the display curve, as 16-bit
  floats.
- `--extent`, `--render-scale`, `--recipe` and `--reconstruction` choose the size and the drawing path.
- `--defer` records several runs back to back. Finish each with `--finalize`, and add `--verify-only` to check the
  hashes without writing pictures.
- `--profile` samples the processor, in a run of its own. `THRUM_CAPTURE_PACING=active` spins between frames in place of
  sleeping, for comparing capture on with capture off.

Scenes read their conditions from variables. In the proving ground these are `THRUM_CLOUDS`, `THRUM_CLOUD_PRESET`,
`THRUM_CLOUD_WIND`, `THRUM_CLOUD_TIME_SCALE`, `THRUM_PARAMS` and the interface scene's
`THRUM_INTERFACE_TEXT=status|menu` (`tests/v1-game/src/content.rs`). The water scene has `THRUM_WATER_CLOUDS`,
`THRUM_WATER_WALK=lake|sea|river` and `THRUM_WATER_QUALITY` (`tests/water/src/settings.rs`). Two more runners build
on this one for the interface: `scripts/review_interface_status.py` and `scripts/review_interface_menu.py`.

## Chrome WebGPU

```sh
sh tests/v1-game/web/build.sh
./dev cargo build --locked --offline -p thrum-cook
python3 scripts/device_lock.py gpu -- \
  node scripts/capture_v1_browser.mjs --mode realtime --output tmp/my-look/chrome
python3 scripts/package_v1_browser.py --output tmp/my-look/chrome
```

It needs Node 24, Chrome, `wasm-bindgen` at the version in `Cargo.lock`, and a real GPU: a software one is refused.
`--control stall|resize|saturation|slow|loss` breaks the run on purpose, and then passes when the capture reports itself
incomplete.

## iOS simulator

```sh
python3 scripts/device_lock.py simulator -- \
  python3 scripts/capture_v1_simulator.py --case all --output tmp/my-look/simulator
python3 scripts/package_v1_simulator.py --session tmp/my-look/simulator/01-pan
```

It installs the app fresh through [the shared simulator lifecycle](../scripts/simulator_lifecycle.py) and needs 20 GiB
free. `--no-build` uses the app and cooker already built. The simulator shows that touch, rotation and going to the
background work. It says nothing about an iPhone's speed.

## Visual battery

The battery walks a player through the engine's scenes on Metal and in Chrome, so that the faults a player would notice
most are found and fixed first. `python3 scripts/visual_battery.py list` prints the visits. The default suite has 13
journeys, `transition` adds two controls, `engine` leaves out the external River Bend, and `original` and `classic` are
the older, shorter sets.

```sh
out="$PWD/.evidence/CLOUDS/visual-rounds/<new round>"
export THRUM_SCENE_OUTPUT="$PWD/tmp/visual-rounds/web"
python3 scripts/river_bend.py prepare ../valley-showcase
python3 scripts/device_lock.py gpu -- python3 scripts/visual_battery.py capture "$out" --target metal
python3 scripts/device_lock.py chrome -- python3 scripts/visual_battery.py capture "$out" --target chrome
python3 scripts/visual_battery.py build "$out" --previous "<the round before>"
```

`capture` refuses a checkout with uncommitted changes, so that the round can be drawn again.

1. **Watch first.** Open `watch.html` before you read any earlier finding, and give the same unlabelled movies to
   somebody who has not seen them. Watch every journey at normal speed. `B` changes the device, the arrows step, and `N`
   marks the moment. Check a suspected fault at the same tick on both devices.
2. **Write down what a player sees.** The page exports `review-<agent>.json` for you to save in the round. It holds
   `reviewer`, `round` (the value in `round.json`), `watched` (views such as `bend/metal`) and a list `issues` of `key`,
   `view`, `tick`, `impact`, `seen` and `expect`. `rank` refuses a review that did not watch every scene on at least one
   device. An impact of 5 breaks the illusion, 4 distracts at once, 3 is plain on replay,
   2 distracts in one place, and 1 takes a close look. Reuse the keys of earlier findings.
3. **Rank.** `python3 scripts/visual_battery.py rank "$out" --shared` orders the faults by median impact, then by how
   many reviewers saw them, then by how many scenes show them, and updates the shared `FINDINGS.md` beside the rounds.
   `aliases.json` joins two names for one fault, and `fixture-notes.json` sets aside faults of the scene's own assets.
4. **Fix the top three, if fixes were asked for.** Capture both devices into a fresh folder, compare with `--previous`,
   and walk the whole battery again, because a fix can move the fault. Otherwise stop at the ranked list.

Rank faults of the engine. Change a scene's assets only when that helps to show an engine fault.

### Water

Use `--suite water` on `list`, both `capture` calls and `build`. This round uses only the engine checkout. It
travels from ocean swells into the surf, below the waterline, through rivers and lakes and into a flooding
boat, a barrel, a cup and rain puddles. Cross a launch's wake on calm water and in driving rain. At the waterfall keep the original view, vary the spring discharge
and walk beside the receiving pool. Follow the runoff over a boulder up close as the flow rises and
retreats. Rise above the edge to see what feeds it, then follow the rougher river through the gorge.
Walk downstream past the rock in Cinder Reach (`split`). Look at the upstream face, both arms and where they rejoin.
Repeat the lake pan with the driven launch (`passage`). Compare the waterline at the start and a second in.
Orbit the same boat from rest through acceleration and braking (`departure`). Watch the reflected hull bend,
the bow wave form and the longer crests pass the stern as the boat slows.
Watch the lake spill into the neighbouring bowl from above and from the bank. The lake clock
advances 90 seconds of spill for each second on screen. Two SDK journeys follow ice forming on the lake and the change of
season. Keep the six-second bank shot for comparison. Follow the heavy stone up close through the delayed
Worthington jet. Watch that entry again from the lake bed, from the first shadow to the stone coming to rest.
Compare it with the same drop farther out in the lake (`stone=deep`). Follow the neck of air and the bubbles
that rise after the stone settles. Follow the full twelve-second throw from higher up, including the late
crossings of the first rings.
Try it once across still water (`stone=ready`) and again in the wave from the drop (`stone=1`).
Look across the first glancing contact from water level. On the same lake drop four sealed boxes
(`stone=ballast`). Watch them interact with the bed and settle at different depths.
The rain yard speeds up storage only. Watch the two impacts from above and beside the surface, then
follow heel and toe contact from the side. The close camera shows the same foot poses that drive the first-person walk.
The valley accelerates the weather. Watch every journey
before ranking the five most disruptive defects. Keep the same camera tracks, quality and resolution for
the next comparison.

#### Water frame budget

Time all the same journeys without film or pixel readback. The first path keeps release programs for paired
comparisons, the second keeps timings. Use a fresh first path when the code changes. Build before asking
for the device.

```sh
python3 scripts/water_rates.py tmp/water/base .evidence/WATER/01/cost --build-only
python3 scripts/device_lock.py gpu -- python3 scripts/water_rates.py tmp/water/base .evidence/WATER/01/cost --hz 30
```

Default to 1920 × 1080, the water scene's high preset and the SDK valley's standard look. Keep every
submission, including the first after the assets arrive. Compare the CPU time to submit with the GPU
timestamp span, using the slower of the two as the throughput estimate. The two can overlap in play.
For each frame take the median of three visits to the same moment, then check the 95th percentile and
the slowest rolling second in **every** journey. The report keeps peaks and over-budget counts too.
One visit with `--repeats 1` is diagnostic only. This estimates offscreen Metal work. It does not measure
display swaps, Chrome or time to load. After a pass raise `--hz` by ten for the next round with a new output path.

To check a gain use `--only turn --before tmp/water/base` on a new build with the same inputs.
This runs [paired timing](PAIRED-TIMING.md) including its noise control.

To estimate what drawing water adds to a frame, use `--only ledge --water-cost` with the same program in
both arms. This works for water-scene journeys. It checks the first submission for a water surface only
in the full arm, then alternates the same track with and without the water contributions, including local
liquid at the dock. The CPU and GPU differences include changed workloads in the rest of the scene, such
as reflections, visibility and the loss of water query replies. The world still ticks and the controls
still run. This comparison measures the effect of enabling water, and cannot earn a budget pass.

Use `python3 scripts/device_lock.py quiet --` for paired comparisons. A whole-battery run can show where
time goes, but separate runs on a shared machine cannot establish a speedup.

## Weather passages

A passage is a named stretch of weather in the water scene that plays the same way each time. See one live with
`THRUM_WEATHER_PASSAGE=squall ./dev scene tests/water`, or with `?passage=squall` in its page. The names are in
`tests/water/src/clouds/passage.rs`: `tower`, `squall`, `veil`, `winds`, `closing`, `lifting`, `streets`, `ridge`,
`clear`, `overcast`, `mist`, `hollow`, `drift` and `crossing`. Options follow with dots: `squall.at1270.rate8.walk`
starts 1,270 seconds in, runs at eight times speed and follows somebody walking.

```sh
python3 scripts/device_lock.py gpu -- \
  python3 scripts/capture_weather.py squall.at1270.walk --target metal --seconds 20 --output tmp/weather/rain
python3 scripts/device_lock.py gpu -- \
  python3 scripts/weather_battery.py --output tmp/sky --event ridge --target metal    # then --target chrome
python3 scripts/weather_battery.py --output tmp/sky --event ridge --review
```

`capture_weather.py` records one passage, uncommitted edits included. `weather_battery.py` records a set on both devices,
from a clean commit, and checks each picture's
record against the same storm worked out on the processor. `--review` also builds a side-by-side `watch.html`. To print
the storm alone, with no GPU, run `./dev cargo run --release -p water-scene --example weather_survey -- squall 1800 30`.
[The clouds design](plans/CLOUDS/DESIGN.md) explains the weather.

### Weather in play

`python3 scripts/weather_budget.py --target metal --output tmp/sky/live` measures weather at play speed with the capture
off. Start it with `python3 scripts/device_lock.py quiet --`, so that nothing else draws. `--mode cadence` gives the
frame rate with no GPU timestamps, and `--mode passes` the cost of each pass. Never add the passes up: Apple's GPU runs
them side by side, so their times overlap. Give each configuration a folder of its own.

## Reproduce a display decision

Use a fresh scratch directory for each run. These checks use a device lock and can run
off screen. For an unexplained texture upload, check the selected profile, the matching
product after recovery and the total resident bytes separately.

```sh
mkdir -p tmp
folder=$(mktemp -d tmp/display.XXXXXX)
python3 scripts/check_draw_residency.py cpu
python3 scripts/device_lock.py gpu --wait 60m -- python3 scripts/check_draw_residency.py mac
python3 scripts/device_lock.py gpu --wait 60m -- python3 scripts/check_texture_profiles.py selection
python3 scripts/device_lock.py gpu --wait 60m -- python3 scripts/check_texture_profiles.py recovery
python3 scripts/device_lock.py gpu --wait 60m -- python3 scripts/check_texture_profiles.py errors
```

On a Mac with hardware WebGPU, the Chrome runs open a private headless profile. The
first two check the texture count and file choice on the device. The third exercises
the page that loads those files. The last follows the original scene fixture through
an edit. Use the SDK book to change a new game.

```sh
python3 scripts/device_lock.py gpu --wait 60m -- python3 scripts/check_draw_residency.py chrome --output "$folder/resident"
python3 scripts/device_lock.py gpu --wait 60m -- python3 scripts/check_texture_profiles.py chrome --output "$folder/choice"
python3 scripts/device_lock.py gpu --wait 60m -- python3 scripts/check_web_profile_choice.py --output "$folder/page"
python3 scripts/device_lock.py gpu --wait 60m -- node scripts/check_starter_browser.mjs --case journey
```

For a haze seam, compare the two sides of the ridge in the same take. The
[sky references](provenance/CLOUDS.md#check-the-inputs-to-a-sky-picture) check the
lighting inputs independently.

```sh
python3 scripts/device_lock.py gpu --wait 60m -- python3 scripts/view_volume.py inspect --scene haze --group ridge --target mac-metal
```

## Navigation selection

`THRUM_SCENE=forest THRUM_NAVIGATION=1` draws paths and walkers over the forest, `THRUM_NAVIGATION=routes` shows two
walkers and a gate, and `THRUM_WILDLIFE=1` a herd and a flock. Chrome has `--navigation on` and `--wildlife on`.
`python3 scripts/nav_valley_routes.py BINDING OUTPUT` writes the camera routes, for `--case forest-route`, and its
`--help` says what happens at which tick. Cook the tile store with
`./dev cargo run --release -p v1-game --example nav_valley_store -- cook BINDING STORE`, and check it with
`python3 scripts/nav_conformance.py store --output RECORD`.

## Unattended AppKit windows

A run that does not test its window runs off-screen, and needs no display at all. One that needs a real Mac window takes
a **lease** on a hidden display that every checkout shares, so that nothing opens in front of the owner. Build before
the lease, never inside:

```sh
./dev cargo build --locked -p v1-game
python3 scripts/background_launch.py -- target/debug/v1-game
# `thrum run` and MCP's `start` build the game themselves, so build it for them first:
(cd /path/to/game && python3 /path/to/thrum/scripts/lease_build.py prebuild -- thrum run)
python3 scripts/background_launch.py -- sh -c 'cd /path/to/game && exec thrum run'
```

A script that leases calls `lease_build.prebuild` before and `lease_build.guard` inside, which stops a compile, and is
listed in `tests/fixtures/platform-runtime-mac/lease-sites.json`. `scripts/test_background_launch.py` looks for
sentences of this section, so run it after rewording one. [The Mac platform
design](plans/PLATFORM-RUNTIME-MAC/DESIGN.md) says why there is a shared display and what was tried first.

### Shared virtual display, pointer guard, and display sleeper

**What a lease gives you.** One of four areas of 1728 × 1117 points on one display that stays until logout or restart.
When all are taken, a lease waits five minutes and then exits 75. It ends with its command, when the program that
started it exits, or after 30 minutes, with exit 124 (`--limit SECONDS` for less).

**When a lease is refused.** Each creation of the display leaves work behind in macOS until the next restart. So a start
of the Mac may create it five times, and none is made while the system's colour service is overloaded. The lease then
exits 75 and names the reason. Restart the Mac: another try cannot help. Leases can only tighten a running host, never
loosen its limits.

**The pointer.** `scripts/pointer_guard.py` places the hidden display so that it meets the owner's displays at one
corner point, and a pointer that still gets there is moved to the nearest point of the owner's screens within a second.
In every other case a pointer on an owner's screen is never moved.

**Sleep.** A window stops presenting when the built-in panel sleeps, so a lease holds the panel awake while it runs
(`tests/fixtures/platform-runtime-mac/lease-sleep-measurement.json`). `scripts/display_sleeper.py` puts the panel back
to sleep once nothing holds it, the owner's last input is older than the owner-away time, and both have held for the
sleep margin of 30 seconds. The owner-away time is macOS's own sleep setting unless one is given.

**Waking.** A run wakes nothing itself: its lease does. A lease that finds the panel asleep waits for the gather time,
60 seconds, or until four are waiting, so that they start on one wake. Add that to your own deadline. The wake gate, a
lock that leases and the sleeper share, keeps the panel from going dark under a lease that is starting. `margin_s`,
`gather_s` and `owner_away_s` are in `display-sleeper/settings.json`, inside
`~/Library/Application Support/Thrum/virtual-display/`.

**By hand, only for work that shows on the built-in panel or a run that stalled because it slept:**
`caffeinate -u -t 3`. The Mac never locks. `CGSSessionScreenIsLocked` reads true while the display sleeps; if it stays
true, run `pmset displaysleepnow`, wait three seconds and wake it again. Let it sleep afterwards.

**Asking the display host:**

- `python3 scripts/display_host.py status` shows the areas and what is left of the creation budget. Its `pointer_guard`
  part says whether a pointer guard is running. Its `display_sleeper` part says whether a display sleeper is running,
  and lists `leases_waiting`.
- `python3 scripts/display_host.py stop` ends the display, when no lease is held.
- `python3 scripts/display_host.py audit` finds checkouts too old to share it: the audit compares each one's limits with
  this checkout's, names a checkout whose leases start no pointer guard, and one whose leases start no display sleeper.
  A checkout it names takes `main` before it opens a window.

**On the owner's own screen.**
`THRUM_BACKGROUND=1 THRUM_DISPLAY=2 python3 scripts/background_launch.py --existing -- <command>` uses a screen that
exists; `THRUM_DISPLAY=0` lists them. Work on the panel's own cadence, or on full screen, runs outside a lease with
somebody there:
`env -u THRUM_DISPLAY -u THRUM_VIRTUAL_DISPLAY_ID THRUM_BACKGROUND=0 THRUM_REQUIRE_BUILTIN_DISPLAY=1 <command>`.
`scripts/qualify_mac_m2.py --preflight-display ID` checks the panel first. For the rate of a game made with the SDK, run
`thrum check` in its folder, since a program whose rules no check has passed refuses to start (T0211). Then build it for
release and give it `--thrum-full-screen 60`:
`THRUM_BACKGROUND=0 THRUM_REQUIRE_BUILTIN_DISPLAY=1 python3 scripts/background_launch.py --existing -- <game> --thrum-full-screen 60`.
It covers the panel for just over a minute, prints every refresh that got no new picture and exits with 1 if one did not. A
window kept behind the owner's windows is no way out: AppKit stops presenting a covered window, and the measurement's
outcome is `keep`
(`tests/fixtures/platform-runtime-mac/covered-window-measurement.json`).

## Known limits

- The tap gives colour and exposure only. The renderer can say [which surface won a
  pixel](plans/APPLE-TILE/DESIGN.md#winning-depth-and-identity), but no capture asks it.
- `wait` works in the Mac's real-time capture alone. Chrome and the simulator decide themselves when to draw.
- `scripts/t2_writer_probe.py` is no spare probe: it holds the PNG packer that the captures import.
- A capture holds a set number of frames: 1,024, or more for the long routes and weather (`record_limit` in
  `scripts/capture_v1_runtime.py`).
- A change that makes a capture incomplete every time shows as unjudged, not as a failure. Read the reason in the
  manifest.

Captures stay out of Git, in `tmp/`, and the bulky ones go once they have been judged ([storage](ASSET-LIFECYCLE.md)).
