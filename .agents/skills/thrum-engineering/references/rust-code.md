# Rust code

How Thrum shapes public types, variants, decoders and suppressions. The error shape and test layout are in
`patterns.md`, and the lint policy is in the workspace `Cargo.toml` and `clippy.toml`. `./dev check` denies every
warning.

## Keep the right to change state local

Private fields are visible to all descendants of their declaring module. A struct declared in `game.rs` leaves its
fields available throughout `game/`. Put the data beside its invariant in a child module. Expose only the operation
the caller needs with `pub(super)` or `pub(in crate::game)`. Returning `&mut` to the whole owner defeats that boundary.

Two immutable references can still disagree. Build an
[`EntityInspection`](../../../../crates/thrum-game/src/game/dev/entities.rs) from one `WorldRun` so its
bindings can only read that run's world. A watch keeps the stable identity and resolves a handle on each tick.

Follow a call to the file containing its `impl`. Rust can find an inherent method in another module
without a `use` at the call site. Check which values the decision needs. A 2D launch can refuse a camera
effect from the request alone, before reading a world or opening a device. Bind every request field there
so a new option forces a decision.

[SessionMode](../../../../crates/thrum-game/src/game/session.rs) represents the ways a session can run.
`SessionMode::deliver` owns the trial's counting decision. Extend the match when the decision changes. A
second flag on a viewer could disagree with the session.

The [host clock](../../../../crates/thrum-game/src/game/play/hosted/clock.rs) can identify a picture from its page alone.

```rust
// From crates/thrum-game/src/game/play/hosted/clock.rs
pub(super) fn published_source(page: &PublicationPage) -> SourceTick {
    let id = page.id();
    SourceTick {
        epoch: id.epoch.0,
        timeline: page.timeline(),
        tick: id.tick,
    }
}
```

Passing the whole game would let the caller substitute the pause-aware animation tick. The
[pause regression](../../../../crates/thrum-game/src/game/play/hosted/prepare.rs) separates the two clocks.

One [presentation](../../../../crates/thrum-game/src/presentation.rs) can visit several players. Once the window
has its devices back, the [host](../../../../crates/thrum-game/src/game/host/screen.rs) passes every seat's
pause request through the same decision. Keep the full player identity. Have player two pause while a
tool holds the clock. [Both views](../../../../crates/thrum-game/src/game/dev/paused_edit_tests.rs)
must name that player after release.

```rust
// From crates/thrum-game/src/game/host/screen.rs
for (player, pause) in self.screens.active_mut().gather_submissions() {
    self.screen_switch(player, pause);
}
```

When a setting appears after players are seated, give it to current viewers and keep the default
for the next arrival. Exercise the reverse edit too. [The particle tests](../../../../crates/thrum-game/src/game/screen/tests.rs)
add the first effect with two viewers and remove the last effect while its particles are visible.

A new reader should work after the session is dropped. Keep that proof in the
[viewer test](../../../../crates/thrum-game/src/game/event_tests.rs) when moving the drawing loop.

[FrameInputs](../../../../crates/thrum-game/src/presentation.rs) contains shared references and derives `Copy`.
That rules out adding an exclusive borrow. The [presenter](../../../../crates/thrum-game/src/presentation/driver.rs)
draws from those inputs. Keep the [test harness](../../../../crates/thrum-game/src/game/host/screen/harness.rs)
separate so a test convenience cannot become a dependency of the drawing loop.

Check the Rust type before turning a request into a stored name. Let one ordered registration supply the
type, its published name and its position in a match packet. See [command readers](../../../../crates/thrum-game/src/input/command.rs).
Two block-local declarations can have identical compiler names. Check the published name for uniqueness
after collecting repeated uses of the same type. Never persist a Rust `TypeId`.

Keep the same Rust type on both sides of a transfer. In [exchange_view](../../../../crates/thrum-render/src/synthetic/view_storage.rs)
the active and parked eyes are both `ViewStorage`. A new field must be initialized in both constructors
and then moves with the eye. Check scene identity and finish fallible work before the swap.

```rust
// From crates/thrum-render/src/synthetic/view_storage.rs
if !Arc::ptr_eq(&self.mounted.world_owner, &next.world_owner) {
    return Err(RenderError::GraphPassMismatch);
}
self.prepare_observer(next)?;
swap(&mut self.mounted, next);
```

## Compile once and launch separate worlds

[Game::compile](../../../../crates/thrum-game/src/game/host/compile.rs) consumes the builder. Keep mutable
handles out of its shared return value. The signature separates immutable declarations from the work
that can happen once at launch.

```rust
// From crates/thrum-game/src/game/host/compile.rs
pub(in crate::game) fn compile(
    self,
    value: ValueRef,
    epoch: crate::ids::Epoch,
) -> Result<(Arc<GameDefinition>, Launch)> {
```

[Starting the game](../../../../crates/thrum-game/src/game/host.rs) takes `self: &Arc<Self>` and
consumes the launch inputs. Keep the world, scratch and output queues separate for each seed.
A trial that never displays a picture needs no viewer. Hold the first game's publication while
starting the second, then change a resource in one and check both values.

[WorldRun](../../../../crates/thrum-game/src/run.rs) owns the runtime, authority and history as one unit.
Leave their mutable borrow inside that owner. The caller only chooses how far to rewind.

```rust
// From crates/thrum-game/src/run.rs
pub(crate) fn rewind(&mut self, ticks: usize) -> Result {
    self.history
        .rewind(&mut self.runtime, &mut self.authority, ticks)
        .map_err(history_error)
}
```

In a codec, bind every field. Name fields explicitly even when one has no image or digest representation.
Retain conditional writes in their historical order. A new variable-length group needs a bounded reader,
a refusal case and an old writer's bytes. Handle generations and future allocation order survive a sparse
world. A low live slot count alone cannot determine how much to save.

Use `#[component(shared)]` for an owned SDK component that shares immutable payloads. Cloning a model
keeps both owners valid. Movement projections expose tracked writes. Reserve a whole-pose replacement
for an intentional change of the complete pose. Keep each rule's declared write order and the journal
that restores a refused attempt.

## Public surface

- Widen visibility to `pub(crate)` only when the callers span the crate. The `unreachable_pub` lint
  catches a `pub` item that nothing exports.
- Crates expose their API in one of two ways today: `thrum-render` and `thrum-network` expose `pub mod` trees, and
  the asset, cook and model crates re-export a flat model at the crate root. Follow the crate you are in.
- Test-only helpers are not exported from a production library, `#[doc(hidden)]` included. Put them behind a
  `test-support` feature, or move the test into the crate.
- Limits and capacities for a subsystem live in one profile or config struct, not in scattered constants that drift
  apart.

## Decoding

- **Authored JSON:** derive serde with `#[serde(deny_unknown_fields)]` into a raw struct, then run one validation
  pass that produces the checked type. Check sizes and counts before allocating.
- **Wire data and cooked products:** decode once into the checked form, or into a borrowed view over checked bytes.
  Don't re-parse a container on every accessor, and don't re-decode bytes you produced or already validated.
- **Numbers:** compare `f32`/`f64` with named epsilons tied to units. Exact arithmetic is for identity and hashing,
  not geometry or light. The CPU model crates work in `f64` and narrow to `f32` at the GPU boundary under a reasoned
  `#[expect]`.

## Failure in runtime code

A panic is a bug, not a control path, so don't build unwind-recovery or poisoning state machines in runtime code.
Return `Result` for recoverable failure. Where a failure is impossible by construction, use `expect("why it cannot
fail")`; `unwrap` is linted in production code.

Preserve the distinction between refusal before commit and failure after commit. If a picture fails after the
tick commits, report the picture error with the committed tick. A caller that retries the tick would apply
the input twice. See [the session tests](../../../../crates/thrum-game/src/game/session_tests.rs).

## Suppressions

Use `#[expect(lint, reason = "...")]` on the narrowest item. An unfulfilled expectation fails the check, which is how
stale suppressions are found. The `lint-suppression` check rejects `#[allow]` in benches too.

Don't keep inactive code compiling behind a `dead_code` expectation. Give it a consumer or delete it; Git keeps the
history.

## Dependencies

Never mirror a dependency's private layout or assert on its internal allocation sizes. Measure through its public
API, or replace it.
