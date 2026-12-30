# Patterns


Copy the current owner and its tests. The checks in `scripts/shape_rules.py` compare sites against
`.config/shape-baseline.json` and the minimum in Git history. Use `python3 scripts/shape_rules.py tighten`
after removing a site. Inspect any new path even if a different one disappeared.

Contents: [Errors](#errors) · [Data shared with WGSL](#data-shared-with-wgsl) · [Shader source](#shader-source) ·
[Naming GPU work](#naming-gpu-work) · [Device setup](#device-setup) · [Tests](#tests) · [Configuration](#configuration) ·
[Crossing crate boundaries](#crossing-crate-boundaries) · [Runtime ownership](#runtime-ownership) · [Renderer layering](#renderer-layering) ·
[Platform shells](#platform-shells) · [Scripts and benches](#scripts-and-benches) · [Names](#names)

## Errors

Rule: `string-errors` refuses `Result<_, String>` on public functions and on methods of public traits.

Each public boundary has one error enum, as `crates/thrum-asset/src/error.rs` does. A variant names the decision the
caller has to make (reject the input, retry, treat it as a fault), not where the error happened. `Display` writes a
message a person can act on, and `source()` returns any wrapped error. A `String` can't be matched, so callers guess.

Don't copy: `Result<_, String>`, an enum with no `Display` or `Error`, or `Box<dyn Error>` outside binaries and tools.
Convert a boundary you are already changing.

## Data shared with WGSL

- The renderer declares [`ViewRecord`](../../../../crates/thrum-render/src/records.rs) with `#[repr(C)]`,
  `bytemuck::Pod` and `Zeroable`. [The writer](../../../../crates/thrum-render/src/synthetic/view_uniform.rs)
  uploads the whole record with `bytemuck::bytes_of`.
- [The packing test](../../../../crates/thrum-render/src/synthetic/view.rs) checks the bytes against
  [the WGSL declaration](../../../../crates/thrum-render/src/records/view.wgsl) using
  [`records::packed`](../../../../crates/thrum-test-support/src/records.rs).
- A WGSL struct that several shaders use is declared once and included.
- Each buffer has one writer.
- A constant both sides use is generated into a prelude from the Rust value, as `Profile::shader` does in
  `crates/thrum-render/src/atmosphere/spectrum.rs`.

A layout that drifts doesn't fail; it shades wrongly and says nothing. Don't copy
`put(data, offset, value.to_le_bytes())` or `[u8; N]` records packed at literal offsets.

## Shader source

Use the records in `thrum_render::abi`. The `shader-record` rule rejects a second shader declaration in WGSL or a Rust string. Use `VIEW_BINDINGS_WGSL` for the whole camera group.

Sprite and presentation paths import `FlatShader`. Its catalog is the complete set of shaders in a 2D
export. The `flat-shader` check refuses 3D shader imports there, including renamed imports.

Rules: `shader-text-edit` counts `.replace(` and `.replacen(` in non-test files that mention WGSL, and
`shader-brackets` counts a shift, `&`, `|` or `^` beside another operator with no brackets, a comparison too for the
last three, and `&&` beside `||`. Only Chrome refuses such a shader.

A `.wgsl` file sits beside the module that owns it and is loaded with `include_str!`. A variant is a separate entry point
or a generated constant. Don't copy variants made with `String::replace`, WGSL cut from another module's file at comment
markers, or tests that rebuild a production shader list by hand. A text edit fails at run time, on the device, the
first time somebody renames what it matched.

## Naming GPU work

A pass name is a `const PASS: &str` in the module that owns the pass, and the graph, the timing buckets and the benches
use that constant. Pipelines, stages and resources inside a module have typed keys or named fields, as `GpuMesh` and
`Pipelines` in `thrum-asset-gpu`. Don't copy role integers, hex tags, or a `Vec<wgpu::Buffer>` indexed by literals: when
two tables drift, the graph drops a barrier the shader needs.

## Device setup

Rule: `device-request` counts adapter and device requests outside the capabilities module and the test-support package.

`DeviceRecipe` selects features and limits by profile and returns the device, queue, capabilities and fault watch.
Use [PipelineDevice::render and compute](../../../../crates/thrum-render/src/device/pipeline.rs). Each goes through
the [generation’s pipeline creation code](../../../../crates/thrum-render/src/device/creation.rs).

## Tests

- Keep small unit tests beside their owner. When they grow, declare `#[cfg(test)] mod tests;`
  in the parent and put the cases in its private child. See [the device](../../../../crates/thrum-render/src/capabilities/device.rs)
  and [the loss cases](../../../../crates/thrum-render/src/capabilities/device/tests.rs). Exercise the public API
  from `tests/` and share setup in `tests/support/`.
- In `thrum-game`, `prefabs!` and `ids!` run at program startup, even when written inside one test.
  The `shared-test-declaration` check directs those fixtures to a separate game or a
  [scoped declaration](../../../../crates/thrum-game/tests/save_compat.rs). Run an unrelated game in the same
  test executable too. A single filtered test can pass while every other game sees its missing prefab.
- When a recording fixture grows, move its whole module to a child file. Keep its module name and the
  parent’s test gate. [Recorded commands](../../../../crates/thrum-game/src/game/recording/tests/command_identity.rs)
  use the module path for rule identity. Run the same fully qualified test name before and after the move.
- For a save change, keep a [slot written by the earlier SDK](../../../../crates/thrum-game/tests/save_compat.rs)
  with its version and recipe. Restore it, count the live entities and save again. Compare the payload across
  versions. A new writer and reader can agree while both lose an older slot. Include an absent nested field
  near the allocation limit and a larger control that must fail before replacing the slot.
- Production code carries no test-only function, field or branch. To inject a fault, pass a trait whose production
  implementation costs nothing.
- Rules: `path-attribute` refuses `#[path]`. `whole-file-gpu-gate` refuses an OS condition that removes tests from a
  harness; use `cfg(any(test, target_os = "..."))`, or a `// platform-only tests: <reason>` comment above a platform
  shell's module. `test-readback` and `test-deadline` count hand-written readbacks and deadlines: use the kit below.
  `test-crate-edges` keeps the test-support crate a dev-dependency.

## The smallest world

Use the smallest grid, store, or count of ticks and frames where the behaviour appears and every
assertion could still fail. Build it once in the test. Rule: `limit-exempt` counts the tests that `.config/nextest.toml`
excuses from the limit on one test; make a slow test fast instead.

## Logic without a device

Test layout, arithmetic, scheduling and refusal on the CPU. Register a device test when only a GPU can
answer the question. The [lamp filter test](../../../../crates/thrum-render/src/synthetic/tests/lamp_filter_gpu.rs)
opens a portable device with the shared kit.

```rust
// From crates/thrum-render/src/synthetic/tests/lamp_filter_gpu.rs
let Some(gpu) = thrum_test_support::gpu("lamp filter bounds", None) else {
    return;
};
let (device, queue) = gpu.portable(None);
```

The [target test](../../../../crates/thrum-test-support/src/target.rs) draws one picture and checks both
halves. Check the untouched pixels as well as the ones you expect to change.

```rust
// From crates/thrum-test-support/src/target.rs
let target = super::new(&device, Depth::Without);
assert!(target.depth.is_none());
assert_eq!(target.colour.texture.size(), EXTENT);
assert_eq!(target.colour.texture.format(), FORMAT);
draw(&device, &queue, &target);
assert_halves("colour", &target.read(&device, &queue), RED, CLEAR);
```

In a different crate, import `thrum_test_support::target` and use `target::new`. The kit's `gpu` reports a skip,
fails under `THRUM_REQUIRE_GPU=1` and stops a CPU run with the command that lists the test in
[.config/device-tests.tsv](../../../../.config/device-tests.tsv). Pass `Some(wgpu::Backend::Metal)` for a Metal
claim. The `device-tests` rule catches stale manifest entries. After moving a case, run
`python3 scripts/device_tests.py tidy` and review the manifest.

A helper that only Metal tests call carries `#[cfg(target_os = "macos")]` itself, with its imports, because
`macos_gpu_test!` gates only the test's body. `./dev slow cross-target` finds one that doesn't.

**The kit**, `thrum-test-support`:
- `open(test, backend, profile, &restriction)`: the recipe's device, queue and capabilities, or a reported skip.
- `readback::buffer`, `readback::texture`, and `Readback` with `wait` for a read inside the encoder under test.
- `target::new`, the one small render target, with `read`.
- `wait::until(what, limit, || -> Option<T>)`, which fails at its deadline.
- `Scratch::new(name)`, `ppm::write`, and `CountingAllocator` with `allocations::count`.

## Simulated time

The clock takes time as an argument, so a test passes the times it wants: `TickClock::new(config,
Duration::ZERO)`, `ClockedWorld::advance(now)`, or a fixed number of ticks. It never sleeps or reads `Instant::now()` to
make time pass. For a resident world, start a `clock::ResidentClock` at the prepared time and acknowledge each due tick
before drawing. To wait on a submission, use `progress::Pending::new(operation, identity).wait(...)`.

## An existing test binary

Each test target links the whole package again after every edit, and is one more program
for macOS to scan. Add the test to a module's unit tests, or as a module of the package's `it` target: a file in `tests/`
and `mod <file>;` in `tests/it.rs`, with `#[cfg(feature = "…")]` above it if it needs a Cargo feature. Nextest runs each case
in its own process. An isolated package run can put several cases in one process. Keep prefab fixtures within
[a library load scope](../../../../crates/thrum-game/src/library.rs) so that one game cannot declare names in
the next. `it.rs` owns the package's counting allocator where a test counts allocations.

A target that truly cannot share the program, such as a wasm32 page, says why above its `[[test]]`:
`# Apart: <reason>`. Rule: `test-binary` refuses one that does not. A library or program with no unit test says
`test = false`, and a library with no doc example `doctest = false`, or every check builds and starts an empty one; rule
`test-flags`.

## A doc example

Rustdoc compiles a library's examples as one program, so the SDK's two thousand take half a minute. One
that cannot join it, and still compiles alone, makes rustdoc compile every example alone, a quarter of an hour, and
nothing says so. An example that names its own crate root, as `rules_module!(crate::rules)` does, opens with
` ```standalone_crate `. Rule: `doc-example`.

## A long test

When only a full-size run shows the fault, mark it `#[ignore = "long: <why this length>"]`, name its
module in `.config/long-tests.txt`, and keep a small test of the behaviour itself. `./dev slow long-tests` runs it.

## Starting child programs

macOS scans every new executable file once, through one queue for the whole Mac, and under
load a test waits many seconds for it. Never write or copy an executable for a test to run:

- pass a written script to `/bin/sh` or `python3` as an argument;
- where a path must be executed, such as a `PATH` shim, symlink it to a tracked script and vary it by environment;
- warm a Cargo-built binary once in a setup script in `.config/nextest.toml`.

## Configuration

Rule: `library-env` refuses `std::env::var`, `var_os` and `vars` in a library's non-test source.

A host parses its settings once, at startup, into a typed struct and passes the values down. The variable's name is a
public constant, as [`REPORT_VARIABLE`](../../../../crates/thrum-app/src/app/background.rs) in `thrum-app`. A setting read deep
in a library can't be found, typed or tested.

## Crossing crate boundaries

Rule: `package-reach` refuses an `include` or `#[path]` that leaves its package, and any dependency of an engine crate on
an example. `game-names` refuses the showcase's names in the engine.

An engine crate depends only on what `.config/architecture.toml` allows. A fixture two crates need lives in the crate
that owns the data, behind its API, or in a registered dev-only crate. Diagnostics for the engine belong
to the engine, not to a game's public library.

## Runtime ownership

Classify new top-level modules of `thrum-game` and `thrum-render` in
[the layer map](../../../../scripts/rust_imports.py). In `thrum-game`, also give each direct child of `game` its
own entry, such as `game::screen`. Descendants inherit that layer. The
[screen recipe](../../../../crates/thrum-game/src/game/screen/recipe.rs) can hold
[`MakeModels`](../../../../crates/thrum-game/src/game/adapters.rs). A session cannot. Rust makes this
`pub(super)` constructor visible to both siblings, so `module-direction` checks who uses it.

When two files implement the same type, also follow calls on `self`. The import graph sees the type
declaration. A caller in each file can still reach back into the other. If both need the same fact,
put that query beside its data and give each caller just the value it needs.

When a move creates a cycle, follow the shared operation to its data. The live query and the
solid inspector both walk committed slots. Their [iterator](../../../../crates/thrum-game/src/game/dev/entities.rs)
lives with the queries. Neither reader has to call the request dispatcher for it.

Use named re-exports (`module-reexport`). Keep test fixtures behind
`#[cfg(test)]` at their declaration. A filename ending in `_tests.rs` can still ship in a player.
Run `python3 scripts/rust_imports.py game` or `python3 scripts/rust_imports.py render` to see refused edges.
For a smaller example, run `python3 scripts/rust_imports.py network --all`. The
[replica](../../../../crates/thrum-network/src/session/client/replica.rs) needs the roster in
[protocol](../../../../crates/thrum-network/src/session/protocol.rs). The protocol needs no connection.
Check the reverse direction by asking whether changing the roster now requires a client.

`module-cycle` checks production source files and modules across engine crates. A binary beside the library
has its own root. After a move, review the paths that `python3 scripts/shape_rules.py tighten` reports.
The historical minimum applies separately to each crate and to the total.

[RunSession](../../../../crates/thrum-game/src/game/session.rs) checks the tick's input and supplies the output
buffers. [WorldRun](../../../../crates/thrum-game/src/run.rs) advances only admitted input. Follow that cut when
adding a rule. The recording, save backend and future requests stay with the session.

```rust
// From crates/thrum-game/src/game/session.rs
pub(super) fn step(&mut self, digest: bool) -> crate::Result<thrum_core::sim::RuntimeEndpoint> {
    let policy = self.local_policy(digest);
    let input = crate::run::input::AdmittedInput::check(&self.controls.inputs)?;
    self.world
        .attached_mut()
        .advance(input, self.mode.has_viewer(), policy, &mut self.outputs)
}
```

The caller asks for a digest. The session decides whether the tick may take a checkpoint. To check a new
way to advance time, have a rule save 40 while a guest already holds 20. Step the guest through
[`TestMatch::peer`](../../../../crates/thrum-game/src/game/host/matches/tests/saves.rs), rewind and replay.
The host saves 40. The guest keeps 20. On a [replacement link](../../../../crates/thrum-game/src/game/host/matches/tests/live.rs),
`my_player()` must wait for the confirmed stay, even if the seat number is unchanged.

For a playtest bot, use [the turn adapter](../../../../crates/thrum-game/src/game/host/playtest/turn.rs). A [BotTurn](../../../../crates/thrum-game/src/game/queries.rs)
reads the world and supplies controls. A trial that only counts events can run without a viewer. Add an
event at scene entry and have the bot read its inbox. The [counter case](../../../../crates/thrum-game/src/game/host/playtest/worker.rs)
should still count the event once. A recording that runs in a window also needs its published page.

Exercise [the same tick on a worker](../../../../crates/thrum-game/src/game/play/hosted/rules.rs). Submit the
next input while that tick is outstanding. Check that the first receipt settles once and that the second input
reaches the next tick. With two simultaneous trips, an attempt to collect the other game's reply must leave
both replies available to their senders.

[Compilation](../../../../crates/thrum-game/src/game/host/compile.rs) produces a shared `Arc<GameDefinition>` and the
launch inputs for one run. A new setting declared by the game belongs to that definition. An unconfirmed
edit belongs to [MatchSettings](../../../../crates/thrum-game/src/game/session/settings.rs). It can wait for a
previous edit of the same group, combine edits in one batch and settle the right caller. The world receives
the admitted value. A viewer can disappear while the edit waits.

Name what ends the wait. An acknowledgement settles one request. A lost connection cancels all remaining
orders on that connection, including edits with no tool ticket. The player can keep the same seat and the
same [world](../../../../crates/thrum-game/src/game/host/matches/world.rs) through both events. Keep this
decision with the session so the screen and developer tools cannot disagree.

When a run changes branch, keep the visible menu and discard requests made on the old clock.
[The harness](../../../../crates/thrum-game/src/game/host/handle.rs) knows when a rewind succeeds.
[Presentation](../../../../crates/thrum-game/src/presentation.rs) can tell every viewer, including a player
who never owned the window. Keep what each viewer is allowed to do separate from what it just asked for.

For the renderer, keep device contracts below the graph, resources, lighting, features and host. When adding a
hook, exercise two members of `FeatureTable`. Verify the intended member receives the call with its own view.
`feature-forwarding` can see a method declaration even if its body does nothing.

`module-direction` and `module-cycle` inspect module paths. Also check which values the callee can mutate through
its arguments. Name every field in state codecs and capability declarations (`exhaustive-owner`).

For `engine-schema`, an engine data derive names its stable identity and its original module. For example,
`#[thrum_schema("thrum::Vec2", "number")]` stays the same when the item moves. A game derive gets its module
automatically. A [recording](../../../../crates/thrum-game/src/game/recording.rs) looks up a command by name
before checking its schema. If an engine type moves, replay a command that used it as a generic argument
with the old spelling. Check the [name mapping](../../../../crates/thrum-game/src/names.rs), including
inline modules. A round trip using only the new writer can miss a broken reader.

Never substitute the live column ID for `SAVED_ID` or discard the former-layout fallback.
A presenter takes a published pair. The `live-authority` check covers the entire presentation layer,
including frame parameters, screens, sound and figures. A bot reads through `BotTurn`. Try giving a
presenter a record that holds a `WorldRun` and check just the file declaring the record.
Give figure code a [single viewer's positions and poses](../../../../crates/thrum-game/src/game/figures.rs).
The [driver](../../../../crates/thrum-game/src/presentation/driver.rs) picks the viewer. Keep that choice out
of figure callbacks, even when they take an alias or a record containing a screen.

The [session](../../../../crates/thrum-game/src/game/session.rs) chooses which ticks can write to local
storage. Call its admission or prediction entry. A host adapter that creates its own `CommitPolicy` or
`TripOutputs` can bypass that choice (`tick-authority`). Step a guest that already has a local save,
rewind and replay. Its slot must keep the original value while the host writes the new one.

Keep mutable state with its owner
(`runtime-registry`), select shader functions by typed configuration (`shader-sniff`) and give a narrow
`#[expect]` its reason (`lint-suppression`).

When a Tier 2A rule needs time, pass the admitted tick or a duration. For a lookup that affects rule order,
use a stable key and ordered iteration. `simulation-import` follows a clock or hash collection through imports
and re-exports. If you change a re-export, run `python3 scripts/repo_check.py --only PATH` on the provider
and verify the rule produces the same digest with the same inputs.

## Renderer layering


`layering` checks the presenter, runtime, graph and timing against the modules they use. A shared
contract belongs below both the pass that supplies it and the pass that reads it. Name graph resources
by their job. Declare byte ranges on buffers, including offsets for concurrent eyes.

When two passes order the same resources differently, keep the names until the last consumer.
[`ViewAttachments`](../../../../crates/thrum-render/src/graph.rs) declares depth first. Reconstruction binds
colour first. Convert to shader order in one place.

```rust
// From crates/thrum-render/src/graph.rs
pub(crate) fn reconstruction(&self) -> [&ResourceId; 4] {
    [&self.scene, &self.depth, &self.motion, &self.reactive]
}
```

Rust accepts a swap between two `ResourceId` values. [Read the formats](../../../../crates/thrum-render/src/synthetic/forward_observation/tests.rs)
from the graph that production declared. Swap the first two bindings once and check that the test fails.

[DeviceContext](../../../../crates/thrum-render/src/capabilities/context.rs) owns a generation and
arbitrates its shared limits. A Metal world reserves the whole set of timestamp slots in one attempt.

```rust
// From crates/thrum-render/src/capabilities/context.rs
pub(crate) fn reserve_timestamp_sets<const N: usize>(
    &self,
) -> Option<[Option<crate::device::queries::QuerySlot>; N]> {
    if self.adapter().backend == wgpu::Backend::Metal {
        self.queries.claim::<N>().map(|sets| sets.map(Some))
    } else {
        Some(std::array::from_fn(|_| None))
    }
}
```

[RenderWorld](../../../../crates/thrum-render/src/runtime.rs) holds the shared scene. The active
`RenderView` carries a particular camera's temporal state. The primary camera
advances in `commit_submitted_view`. Check [`render_pane`](../../../../crates/thrum-render/src/runtime/panes.rs)
for the other players and [monitors](../../../../crates/thrum-render/src/runtime/monitors.rs) too.
A skipped window can retry the same frame number. Pass the queue's answer back to the caller
as a `#[must_use]` result. [Refuse one submission](../../../../crates/thrum-render/src/runtime/tests/device/view_history/admission.rs)
and allow the next. A camera may keep its previous picture. A window needs every player's pane.

```rust
// From crates/thrum-render/src/runtime.rs
self.note_picture(source);
self.world.presented();
self.active.last_submitted_frame_id = Some(frame_id);
if let PreparedRenderer::ThreeD(scene) = &mut self.prepared {
    scene.commit_frame();
}
```

Camera history belongs in the renderer's [ViewStorage](../../../../crates/thrum-render/src/synthetic.rs)
or a contributing feature's [ViewState](../../../../crates/thrum-render/src/features/view_state.rs).
[ParkedCamera](../../../../crates/thrum-render/src/runtime_host/camera.rs) keeps the bindings together.
The mesh table stays with the scene. The [monitor tests](../../../../crates/thrum-render/src/synthetic/tests/probe_volume_gpu.rs)
show why switching skies must preserve the player's lighting.

With two cameras, show A, discard B before it submits and show A again. A must keep its own history.
With one camera, switch on a lamp. Discard the first lit picture and retry it. Compare that retry with
a direct switch from dark to light. The [wall test](../../../../crates/thrum-render/src/synthetic/tests/even_light_gpu.rs)
checks for dots at the floor. [LampHistory](../../../../crates/thrum-render/src/synthetic/lamp_history.rs)
keeps the previous picture until the new one reaches the queue.

Change only the extent of A and then replace a feature with another that declares the same passes.
An old extent cannot publish into a replacement world. A newly installed feature needs its own view
for each camera. Use [the view history cases](../../../../crates/thrum-render/src/runtime/tests/device/view_history.rs).
For a [refused scene change](../../../../crates/thrum-render/src/runtime/tests/device/extent.rs),
check both parts of [C06 and C07](../../../../docs/design/CONTRACTS.md). Restore the installed
split even if the next picture asks for a different one. Seed rebuilt textures on the first picture,
then check what the second picture reads.

A `RenderFeature` supplies shared work and its associated `ViewState`. Register it at a named
`FeaturePlace` in the flat table. Spell out `FeatureCapabilities` and keep water in a single role.
Use [the stage budgets](../../../../scripts/cargo_cases.py) for the combined pass. Count all groups and
array entries in each stage. The limits are 12 uniforms, 16 textures, 8 storage buffers and 16 samplers.

## Platform shells

Use [HostApp](../../../../crates/thrum-app/src/host.rs) to declare the scene, hardware requests, tile
preference and EDR support. `HostApp::recipe` applies the same requests on launch and recovery. The
Mac, web and iOS adapters own platform events. The [iOS lease](../../../../crates/thrum-app/src/ios_lease.rs)
protects a submission across a foreground change. Test a zero-sized surface, a background transition
during preparation and recovery with a new generation.

The [LiveHost](../../../../crates/thrum-game/src/game/play/hosted/live.rs) hands launch work to
`prepare::Request`. A pad and a scene entry move once. The request keeps the host's own product cache.
Starting a second run from the same definition must leave the first game's publication intact.

```rust
// From crates/thrum-game/src/game/play/hosted/live.rs
frame.scene_entry = self.scene_entry.take();
frame.pad = self.pad.take();

Ok(prepare::Request {
    #[cfg(not(thrum_flat))]
    products: Arc::clone(&self.products),
    assembly,
    frame,
```

## Scripts and benches

Rules: `script-caller` counts files under `scripts/` that nothing names, `bench-runner` counts `[[bench]]` targets
that nothing runs, and `display-wake` counts the scripts' own calls of `caffeinate`.

A script is named by what runs it: `./dev` or `tools/xtask`, a CI workflow, Rust source, a suite, another script in use,
or a document outside `docs/plans/`. `./dev check` selects the affected suites. `./dev check-all` runs the full set.
A bench is named by a script, a command, a workflow or a document. When you remove a last caller, delete what it leaves behind.

For unattended work use offscreen scenes and headless Chrome. Keep the display asleep. A test of the window
itself needs the separate [window procedure](../../../../docs/CAPTURE.md#unattended-appkit-windows).
When display wake is prohibited, use a headless control and record the missing window evidence.

## Names

Rule: `history-names` counts old planning codes in paths, environment variables, Cargo targets and descriptions.

Choose a name such as `asset_reload`. Rename the item, its file, its comments and every caller together.
Check persisted names against a recording made with the previous build.
