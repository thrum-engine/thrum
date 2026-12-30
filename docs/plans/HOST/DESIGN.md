# Hosting a game across devices and platform shells

This module is everything between a game and the platform it runs on. It opens the graphics device, runs one game type in a
Mac window, on a web page or off-screen, and gives a new scene its controls, its reload and its profiler. A game maker meets
it as "the same scene opens everywhere, says what went wrong and can be tuned while it runs".

Paths are inside `crates/thrum-app/src/` unless they start with `crates/`. The window's own rules are in
[PLATFORM-RUNTIME-MAC](../PLATFORM-RUNTIME-MAC/DESIGN.md), the page's in [PLATFORM-RUNTIME-WEB](../PLATFORM-RUNTIME-WEB/DESIGN.md)
and the phone's in [PLATFORM-RUNTIME-IOS](../PLATFORM-RUNTIME-IOS/DESIGN.md). [Engine scenes](../../ENGINE-SCENES.md)
explains how the test fixtures use these contracts.

## The shape

| Part | What it does | Where |
|---|---|---|
| `DeviceRecipe` | Opens every device: adapter, features, limits, fault watch | `crates/thrum-render/src/capabilities/device.rs` |
| `Game` | What a game implements to be hosted | `game.rs` |
| Three hosts of a `Game` | The window, the page and `Offscreen<G>` | `app.rs`, `web/page.rs`, `offscreen.rs` |
| `WorldLifecyclePolicy` | Pause, overload and resume | `crates/thrum-core/src/sim/world_lifecycle.rs` |
| `surface_action` | What a surface result means: draw, skip or reconfigure | `surface.rs` |
| `FrameRequest`, `FrameReply` | One frame asked of a render owner, and its answer | `frame.rs` |
| `HostApp` | Declares scene kind, hardware requests, tile preferences and extended range for every open | [`host.rs`](../../../crates/thrum-app/src/host.rs) |
| `FixtureScene` | Exercises a camera, look and contributions in integration tests | [`tests/scene-kit`](../../../tests/scene-kit/src/sky.rs) |
| `Controls` | Typed settings with a panel on the Mac and on the page | `crates/thrum-controls/` |
| The profiler | Rows of frame costs, in the same panel | `profile.rs`, `profile/` |

Both `Game::host_app` and `MobileGame::host_app` return the same `HostApp` description. UIKit drives the phone
loop through [`MobileGame`](../../../crates/thrum-app/src/ios/game.rs). The
[SDK adapter](../../../crates/thrum-game/src/game/play/ios.rs) implements that contract.

### How a frame passes through a `Game`

1. The shell reads `host_app`, opens a device and gives it to `prepare`. The resulting `Prepared` holds a
   `RenderWorld`. After a loss, `replay` supplies the current picture settings for the replacement device.
2. The host takes the game's edits (`take_edits`, `frame_edits`) on the main thread and hands them to the render owner,
   which calls `apply`.
3. The world steps, the frame is drawn, and `readback` collects what the game wants to see of it.
4. `observe` gives that back to the game on the main thread. An answer older than the latest edit is dropped, so it cannot
   undo the edit. `observe_frame` gives the game the finished timings.

`Prepared::inline` lets the render owner step the world. The SDK and the sky fixture use this path.
`tests/v1-game` runs its world on a thread of its own.

### Who owns each kind of state

| State | Owner |
|---|---|
| Device limits, features and timestamp capacity | `DeviceContext` for one device generation |
| First device loss and first error | `DeviceWatch`, one for each device |
| Shared scene and camera histories | `RenderWorld` owns the shared scene. Each `RenderView` keeps its own history. |
| Whether time is running | `WorldLifecyclePolicy`, called by each shell |
| The value of a control | `Controls`. The panel, the page and the game read it and keep no copy |
| Timings | `RenderWorld` in `thrum-render`. The profiler displays them |
| The look, and what became of it | `Look` in `thrum-render`, and [`RenderWorld::resolved_look`](../../../crates/thrum-render/src/runtime/account.rs) |

## Decisions that bind

### One recipe opens every device

Each shell once asked for its own features and limits. The iPhone then had no compressed textures and no sea, and one GPU
error closed the Mac window but not the phone's. The rule `device-request` in `scripts/shape_matchers.py` now refuses a device
request anywhere else.

- **`Native` asks for the adapter's own limits and every timing and content feature it offers. `Portable` asks for WebGPU's
  default limits.** A page uses `Page`, which is `Portable` with as many images and buffers for a shader stage as the browser
  offers. A light step that has only WebGPU's 16 gives up the bounce of near surfaces first and then its reflections
  (`fit_lights`). A game may add compressed textures. If the browser refuses them, the device is opened once more without them.
- **Ray queries and mesh shaders are in neither profile.** A game includes them in `HostApp::hardware`.
  The Mac window and the offscreen Mac runner request them when opening the device. An optional effect can fall back.
- **A `DeviceRestriction` may lower a profile and never raise it.** That is how a test proves an effect refuses a small device.
  A shell uses one only for a deliberate fault or to open a replacement device with fewer features.
- **A GPU error is recorded and the game lives.** wgpu's own default is to abort. `DeviceWatch` keeps the first loss and the
  first uncaptured error. When a command buffer fails after it was submitted, the Mac and iPhone shells treat the device as
  lost and open another.

### Time belongs to one policy

Whether a pause or an overload loses time is a rule about the world, so it is in `thrum-core` and has no platform in it. An
overload counts once however long it lasts. Work already accepted drains before a resume. Four copies of this used to
disagree.

A shell that steps the world inline may stop after a slice of real time and finish the due ticks on a later callback
(`ClockedWorld::with_tick_work_slice`). **A fixed capture must clear the slice** (`clear_tick_work_slice`). Otherwise a slow
machine records a different tick for the same picture.

### One contract for every host

A scene's source is the same file on the Mac, in Chrome and off-screen. A separate web starter lost, because every scene
would then be written twice. `examples/starter` has no code for one target.

**A wrapper around another `Game` forwards `host_app` as a whole.** The trait requires that method. When adding a
platform hook with a default, test that the wrapper forwards it too. Compare the selected recipe in a window and in
an offscreen run with the same device capabilities.

`Offscreen<G>` draws into a texture. It shows what the game draws and proves nothing about windows, display timing or
colour on a panel.

### The tools reach a scene through one link

`link::serve` answers `thrum mcp` for any `LinkedScene` drawing into an `Offscreen<G>`, in the messages an SDK game already
speaks (`crates/thrum-link` holds the framing, the picture's encoding and the cost report that both share). A scene that asks for
its window instead is refused when the tools started it, so an agent's run can never open one. Only the `dev-link` feature
builds the link, and no scene selects that feature itself.

The clock is held until a request moves it. **A picture first draws until what builds up over frames has settled**, or it
would show a half-lit scene and blame the setting that was just changed. The frame that a picture shows is the frame its costs
describe, so a picture that steps draws the settling frames before the last tick.

**A request that shows the scene takes every save first.** A held scene draws nothing in between, so a watcher would only make
"the next picture" a race. `thrum mcp` cooks the assets when it is asked for a picture and names the generation it published,
and the scene draws until it shows that generation or refuses it. It also reads its parameters, its own files and the engine's
shaders then, and waits for what became of each. New content, a new shader or a new device starts the settling again. A refused
save does not refuse the picture, which would hide the last good one: it is named in the reply, and stands there until the file
is right. The store is locked only while it is cooked, so two tools can open one scene.

A pixel is explained by drawing the scene again without one part at a time. The scene is prepared again for each part and
once more at the end, and that last reading is what the parts are compared with, because it settled as they did. Nothing is
drawn until the scene has its own materials back (`contribution_restored`): on a busy Mac the plain one that stands in for
them moved three readings in a row by 5 percent. Each frame samples the pixel at one of 32 positions, which moves an edge or
a shaded corner by several percent, so a reading averages one full sequence: eight frames named effects that were not there,
and in a different direction each time. What still moves between readings of the whole picture is the noise. An effect under
three times that is `uncertain`, and one under 2 percent is nothing. Parts that would change what the scene is, such as the
water or the Sun, are not left out.

### How a fixture chooses a look

`FixtureScene::new(controls, camera, update)` starts with `Look::standard()`. Use `with_look` to replace it.
The fixture prints each selection and any fallback reason at preparation. Read that line when an effect is missing.
Positive Y is up, north is negative Z, east is positive X and distances are in metres.

`FixtureScene::headless_device` uses the same preferences as the window. `HostApp::recipe` describes the request,
and `HostApp::resolve` applies preferences to the device that opened.

### Controls have one model

One declaration gives a slider, toggle, text field, readout or table on both platforms. A person's edit is clamped and
counted, because a slider dragged too far should stop at its end. A value from code or a parameter file is refused by name when
it is wrong, and the file's other values still apply (`Controls::apply_file`).

A reloaded game may declare different controls, so **the whole set is replaced at once** (`replace_declarations`). Old
handles then name nothing, and an edit not yet taken is dropped, never given to the control that took its place. Merging by
key lost, because it needs a rule for every kind of change. The Mac panel rebuilds its rows inside the same window. A page
reloads.

### The profiler measures nothing itself

It shows the timings the frame host already collects. A second timer would disagree with the first.

- **Timestamps are read back in a later submission,** after the frame has finished (`resolve_if_ready` in
  `crates/thrum-render/src/timing.rs`). Reading them in the frame's own submission would save one, but Metal then returned
  stale or zero times (M3 Max, November 2026).
- **Off costs nothing.** [`RenderWorld::set_timing_requested(false)`](../../../crates/thrum-render/src/runtime/frame_timing.rs) stops the GPU timestamps. Hiding the rows alone would go on
  paying for them. A run that writes a report keeps timing on.
- **A missing number shows its reason, never zero.** The causes are no timestamp support, timing off, a faulted batch, or no
  recent frame. Chrome rounds to 0.1 ms, so a cheaper pass reads "< 0.1 ms".
- **Rows are medians of the last 120 frames,** refreshed four times a second, and go stale after 2 s (`profile/window.rs`).
  The window empties when the profiler is switched or the device replaced.
- **"Callback interval" is when the shell was asked for a frame.** It is not the display's rate.
- **Shared work is shown as shared** (`profile/system_costs.rs`). A pass names its owners. Overlapping time of two systems
  goes to the pair, and time with an unknown owner stays unassigned. Splitting it between them would invent a number.

## Known limits

- **`with_apple_quality_governor` can do nothing.** It and `with_recipe_temporal_sampling` choose MetalFX only where the Apple
  tile recipe is already running. Only a look with rays, or one that is governed, asks for that recipe
  (`Look::prefer_apple_tile_with` in `crates/thrum-render/src/look.rs`), and only on a Mac that has them. The standard look
  has rays, for its light probes, and so does a governed one. Any other Mac scene gets the portable recipe. The line printed at
  the start names the recipe. Check `DeviceContext::preferred_recipe_declined` to explain a fallback and compare the
  [window](../../../crates/thrum-app/src/app/device.rs) and [fixture](../../../tests/scene-kit/src/sky/capture.rs) paths.
- `Game` holds several methods that only the Mac window calls, such as `window_device_fault`.
- A still scene is drawn at the display's full rate. Nothing idles the host.
- The shells print faults and keep nothing for the next start, so a crash leaves no report.
- A low-level scene that implements only `Game` still needs a `MobileGame` adapter for UIKit.
