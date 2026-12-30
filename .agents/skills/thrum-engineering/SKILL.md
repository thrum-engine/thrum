---
name: thrum-engineering
description: "Maps Thrum engine changes to the code that owns them and the tests that prove them. Use when designing, implementing or reviewing engine features, Rust or WGSL, repository tools or tests in Thrum."
---

# Thrum engineering

[AGENTS.md](../../../AGENTS.md) covers how work runs. [The roadmap](../../../docs/plans/ROADMAP.md) sets priorities.

## Find the decision before adding a layer

Follow one input through the code that decides its meaning to the caller that observes it. Put the decision and its
refusal path in the same module. Pass the result to the next caller as a value. Give it a way to change the state
only if it owns that change.

| If the decision depends on | Start here |
|---|---|
| Compiling a game | [Game::compile](../../../crates/thrum-game/src/game/host/compile.rs) builds a shared [GameDefinition](../../../crates/thrum-game/src/game/definition.rs). Resolve identifiers against that build's catalogs. |
| Admitting a tick | [RunSession](../../../crates/thrum-game/src/game/session.rs) owns pending input, recording and settlement. [WorldRun](../../../crates/thrum-game/src/run.rs) advances admitted input in written rule order. |
| Drawing a picture | [Presentation](../../../crates/thrum-game/src/presentation.rs) samples each viewer while the rules own the world. [LiveHost](../../../crates/thrum-game/src/game/play/hosted/live.rs) connects the platform to the game. |
| Keeping GPU resources | [DeviceContext](../../../crates/thrum-render/src/capabilities/context.rs) owns one device generation. [RenderWorld](../../../crates/thrum-render/src/runtime.rs) shares scene work. [RenderView](../../../crates/thrum-render/src/runtime.rs) retains one camera's history. |

Use the [host entry points](../../../crates/thrum-game/src/game/host.rs) to find the caller.
Try to make two consumers disagree on the same input. Change the owner and both callers
together. [Runtime ownership](references/patterns.md#runtime-ownership) shows the worker handoff.
[Review](references/review.md#check-the-boundary-the-change-claims) gives inputs that distinguish two implementations.


## Where things are

Follow the crates in [the architecture map](../../../docs/plans/ARCHITECTURE.md).
[Cargo policy](../../../.config/architecture.toml) separates normal, test and build dependencies.
Check the edge in the consuming crate, including renamed and platform-specific dependencies. Keep source,
fixtures and generated includes in the owning crate. Expose data another crate needs through a checked API.

| Change | Find the owner |
|---|---|
| A data identity, save migration or derive | [The data contract](../../../crates/thrum-game/src/data.rs), `thrum-derive` and [the SDK identities](../../../crates/thrum-game/src/ids.rs). Replay an existing recording and [open a previous checkpoint](../../../crates/thrum-game/tests/save_compat.rs). |
| A rule, dirty column or rewind | [Simulation](../../../crates/thrum-core/src/sim) owns storage, publication and history. The [simulation checks](../../../scripts/sim2d_profile.py) also cover 2D and 3D physics, land, navigation and NPCs. |
| An asset, GPU product or shader | Keep the format in `thrum-asset`, sheet and effect parsing in `thrum-schema`, authoring in `thrum-cook`, residency in `thrum-asset-gpu` and CPU shader inspection in `thrum-shader-check`. The renderer's `synthetic` module draws production scenes. |
| A new window or browser behaviour | Start with [HostApp](../../../crates/thrum-app/src/host.rs) and the [submission lease](../../../crates/thrum-app/src/ios_lease.rs). Keep platform policy out of rules. |
| A live control | [The screen](../../../crates/thrum-game/src/frame/input.rs) identifies whose devices can speak. [Linked controls](../../../crates/thrum-game/src/game/dev/actions.rs) apply edits to that sample. [Reload](../../../crates/thrum-game/src/game/dev/holds.rs) restores a hold when the tool attaches. |
| A game-facing change | Keep `Game::run` and `Game::test` in the same `thrum-game` crate. Exercise the public SDK in `examples/starter`, `examples/stones` or `examples/lighthouse`. `tests/v1-game` holds frozen fixtures. |
| An edit to a running game | [Follow the edit](references/system-diagnosis.md#trace-an-edit-through-a-reload) from the files Rust reads to the [edition](../../../crates/thrum-cli/src/launch/changes.rs) and the [writes still awaiting confirmation](../../../crates/thrum-cli/src/launch/live/receipt.rs). |
| A CLI change | Follow the command in `thrum-cli` through the [precompiled sets](../../../crates/thrum-engine/engine.rs) and [profile checks](../../../scripts/cargo_profiles.py). The CLI and headless simulation must build without a renderer. |

## Guard the change

1. Reproduce the failure on the current checkout. Write the smallest case that would still fail with the
   old owner. Use an extra world, a second eye, a withheld reply or a discarded frame to expose stale state.
2. Keep the game dependency order from identity and definitions through simulation, session, presentation
   and host. In the renderer, capabilities and graph contracts precede resources, lighting, features and
   the runtime. Every engine crate checks for cycles. Follow an import through its re-exports to
   the declaration in [the module map](../../../scripts/rust_imports.py). If several files implement
   the same type, follow calls through `self` too. Which of them may change the same field?
3. Run `./dev quick`. It checks unchanged neighbours and the affected isolated feature cases. After removing
   findings run `python3 scripts/shape_rules.py tighten` and review the paths. Keep module cycles, reverse
   imports, runtime registries and live-world reads by presenters at zero.
4. Use [the proof guide](references/building.md) for the full check, the relevant offscreen cases and the
   independent profile. Test a new refusal beside a case that must still work. Change the contract and the
   [maturity entry](../../../docs/design/maturity.json) when their claims change.

## The adopted shapes


[Patterns](references/patterns.md) pairs each job with a reference and its guard. Start at the matching entry.

| Job | Adopted shape | Reference |
|---|---|---|
| Errors | One enum per public boundary, with `Display` and `std::error::Error`, a doc line per variant, and `source()` for wrapped errors. No `Result<_, String>` in a `pub fn` | `crates/thrum-asset/src/error.rs` |
| Data shared with WGSL | A `#[repr(C)]` `bytemuck::Pod` struct written whole, and a naga test that checks the WGSL struct's size and offsets | [`ViewRecord`](../../../crates/thrum-render/src/records.rs) and [its packing test](../../../crates/thrum-render/src/synthetic/view.rs) |
| Constants shared with WGSL | Generated into a WGSL prelude from the Rust value | `Profile::shader` in `crates/thrum-render/src/atmosphere/spectrum.rs` |
| Skipping dear work for some pixels | The test that skips it first reads every slope (`dpdx`, `dpdy`) the work needs. Metal moves slopes that only the skipped work reads into the branch, and the edges of shapes are then shaded at random | `faces_sun` in `crates/thrum-render/src/synthetic.wgsl` |
| A pixel's choice among cases | A `switch` whose cases fill one variable that the function returns after it. In Chrome on a Mac a case that returns slows the whole program, at pixels that never reach it too: a lamplit room's surfaces took 8.4 ms and not 4.5 | `laid_look` in `crates/thrum-render/src/synthetic/laid/laid.wgsl` |
| Pipelines | Use the current generation’s `PipelineDevice` to create render and compute pipelines | [Pipeline entry points](../../../crates/thrum-render/src/device/pipeline.rs) |
| Pass names | A named `const PASS: &str` in the owning module, used by the graph, timing and benches | `crates/thrum-render/src/visibility.rs` |
| Device request | `DeviceRecipe` selects the profile, applies restrictions, and returns the device, capability record and fault watch | `crates/thrum-render/src/capabilities/device.rs` |
| Modules | Group code that changes for the same reason. Declare the child in its parent and limit access to its callers. | [The screen](../../../crates/thrum-game/src/game/screen.rs) exposes [the published view](../../../crates/thrum-game/src/game/screen/published.rs) within `crate::game`. |

**Writing a test.** [Patterns' Tests](references/patterns.md#tests) has the layout and GPU test admission.
- Prove a behaviour on [the smallest world](references/patterns.md#the-smallest-world) that shows it, and test
  [logic on the CPU](references/patterns.md#logic-without-a-device). Open a device only for what a GPU alone can show.
- `./dev quick` runs a new CPU test with nothing to register. It opens no GPU, and neither does `./dev check`: run
  `./dev gpu-tests --changed` before you push a rendering change, and `./dev gpu-tests --short` after a change to a
  shared render or GPU crate.
- When a case fails only with others, repeat it after the same predecessor. Look for leaked state before changing a timeout.
- [Step simulated time](references/patterns.md#simulated-time), never wait on the clock.
- A test file is a module of the package's [one test program](references/patterns.md#an-existing-test-binary).
- A full-size or long run is [a long test](references/patterns.md#a-long-test). Add one only when nothing smaller shows the fault.
- When [starting child programs](references/patterns.md#starting-child-programs), pass a new script to an already-scanned interpreter or symlink/hard-link to a tracked or once-warmed executable; never write or copy a per-test executable to run directly.

| Job | Adopted shape | Reference |
|---|---|---|
| Construction | `new(..) -> Result<Self, E>` that validates up front; a documented `*Config` struct for many settings | `CookConfig` in `crates/thrum-cook/src/cooker.rs` |
| Names | Say what the thing does (`transmittance`, `PublicationPage`). Planning IDs (`G2S`, `G5`, `WP7`) stay out of code | — |
| GPU labels | Spaced plain words: `"camera visibility"` | `crates/thrum-render/src/visibility.rs` |
| Maths | `glam` for vectors and matrices | `crates/thrum-render/Cargo.toml` |

## Engine rules

**Shared invariants** belong in [Contracts](../../../docs/design/CONTRACTS.md). Change each contract with its producers and consumers.

**Engine crates hold no game schema.** A crate under `crates/` never names a game's controls, scenes or types. A
game reaches the engine through public APIs, and the engine reaches a game only through traits the game implements.

**Match rigour to what the code touches.**

| What the code touches | On a violation |
|---|---|
| Authoritative world state, saves, wire input, security boundaries | Refuse with a typed error, leave state unchanged, and test the failure path |
| Presentation, effects, audio, frame resources | Degrade: clamp or drop, count it, and `debug_assert!` in development. Never stall a tick or fail a frame |
| Authored content | Validate with tolerances; importers repair what they safely can (weld, drop degenerates) and warn |

**Use the hardware, keep a fallback.** Native leads and uses every feature the device has; the browser runs the
portable recipe and never limits native. Accelerated paths are selected from the capability registry, keep a
portable fallback that the same tests exercise, and are promoted only by a measured win
(`docs/design/decisions/HARDWARE-NATIVE-ENGINE.md`).

**AAA look, fast execution, proportional proof.** Aim for shipped high-end game visuals as fast as possible —
plausible, atmospheric, and temporally stable rather than academic physical accuracy for its own sake. Rendering and
visual work passes when it looks as good as a shipped high-end game in motion against its inspection list and runs
fast. Use physical or `f64` references as diagnostics when output looks wrong, never as accuracy gates that slow down
rendering. Keep strict correctness proofs where silent failures are costly: networking, simulation determinism, cooked
formats, and module contracts. Match the weight of a proof to the risk it covers.

**Cost is designed, then measured.** The owner's policy is best-practice decisions up front, tripwires while
building, tuning later. Use measured performance tripwires. Per-frame and per-tick code reuses its buffers, uploads
only what changed, and doesn't read back from the GPU to make progress.

**Dependencies.** A new crate or external dependency gets an entry in `.config/architecture.toml` and an exact
`=version`. Look for a proven crate before building a general subsystem; build your own where a specialised path is
the point and can show its win.

**Done.** Work with `./dev quick`. A code change is done when `./dev check` passes; documentation-only work uses `./dev check-docs`. Claims
about devices, frame time or visuals come only from runs on the targets in `docs/TARGETS.md`. Status is the
capability's one-line row in `docs/design/maturity.json`, with implementation, correctness, visuals and device kept
apart and `rests_on` naming what proved them; a landing edits it only when it changes what the row
says, by the five rules in `docs/design/MATURITY.md`.

## Designing a feature

Write the smallest version a game can use, prove it, then widen it. A design is a page that says what is true now, not a
plan of packages. These are the lessons that cost the most to learn.

- **Name a visible cue before a mechanism.** "Realistic water" becomes things a player sees, such as a Kelvin wedge
  that keeps its angle as the boat slows, each with the speeds, scales and lighting it must hold across. A cue has
  to read at the game's own camera: true-to-scale wakes and foam once shipped unreadable there.
- **Show the mechanism can make the cue before work builds on it.** A short CPU script of the core equations, at
  the shipped constants, is often the cheapest proof. Hours of tuning once went into a wake whose wave model could
  not form a Kelvin wedge at varying speed, which such a script showed in minutes.
- **Prefer the modern technique.** Existing code, or an earlier prototype that looked better,
  is evidence of a look, not a technique choice; it may be heavy by design. No GPL or share-alike code or data comes
  into Thrum.
- **Use the engine's existing owners** (the sky and atmosphere, the frame contract, the capability registry,
  cooked products), and name an owner for any shared mechanism a module needs, such as device loss, the host loop,
  capture or shader composition. Unowned mechanisms are how the code came to do one job five ways.
- **Build for AI discoverability, world-class SDK ergonomics, and extreme iteration speed.** Keep public APIs in
  `crates/thrum-game` readable, expressive, powerful, and intuitive; expose capabilities and diagnostics headlessly through
  the CLI and MCP; and never put slow work (baking, asset generation, heavy checks) on the interactive edit–play loop.
- **Design for several games, not one:** 2D, 3D, and online games built on the public SDK plus web/native showcases and
  teaching demos. A profile selects features and quality; it never creates a second copy of shared world state, and
  turning a feature off removes its work, not only its output.
- `docs/plans/` wins over older documents in `docs/design/`. Keep a design reading as what is true now: revise it
  in place rather than appending amendments.

## Which reference to read

- [Patterns](references/patterns.md): before you write code that does one of the jobs in the tables above.
- [Rust code](references/rust-code.md): when you design a public type, an error enum, a decoder or test support.
- [Building](references/building.md): when you build a feature: proving it in a scene, capture, and which claim needs
  which evidence.
- [Performance](references/performance.md): when you design or change performance-sensitive code, or make a
  performance claim.
- [System diagnosis](references/system-diagnosis.md): when a visual or behavioural cue stays wrong after a local fix.
- [Review](references/review.md): when you review a design or a change, including the failures this engine has already
  paid for.
