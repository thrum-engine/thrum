# System diagnosis

Use this when a visual or behavioural cue stays wrong after a local fix. The cause may be the model, the
representation, an owner or a join, rather than a bug in the code you are looking at. The goal is a correction at
the layer that's responsible, checked across that layer's consumers. A local bug can still have a local fix.

## Ask whether the model can produce the behaviour at all

Before tuning, reproduce the core equations outside the engine, in a short CPU script with the shipped constants.
Then compare the result with the cue and a reference. This often settles in minutes what visual iteration doesn't
settle in hours.

The engine has paid for skipping this step. Hours went into gain, resolution, foam and shading work on a wake whose
wave model couldn't form a Kelvin wedge at varying speed, and a short CPU reproduction showed it. More resolution
can't supply a missing mechanism, or fix another quantity's calibration.

## Look for one shared cause

When several symptoms appear together, look for a common cause before fixing each one. For example, a weak wake, no
wake when turning, sudden starts and stops, and missing foam appeared together. Common causes:
- a frozen input;
- a pinned domain;
- a filter cancelling the signal;
- state that stops updating after a hitch.

Trace the quantity from its source to every consumer. Ask who owns it, and whether another path derives a
conflicting version of it.

## Name the layer

Classify the fault, and fix it at its layer:

| Kind of fault | Example |
|---|---|
| Implementation mistake | a wrong index, a sign error |
| Missing or incompatible mechanism | a single-speed wave model asked for a speed-dependent wake |
| Missing input or content | a driver that is never fed |
| Calibration | a unit or scale constant |
| Representation or scale | resolution, band or level of detail |
| Presentation | tone mapping, compositing |
| Lifecycle | hitch, reset, resize, device loss |

Damping a response, turning a term off or adding noise can isolate a defect, or hide it. Keep such a change only if
it restores the intended behaviour.

## Quantities that cross a boundary

For each quantity two modules share, the owning design states:
- its source;
- its units and coordinate frame;
- its spatial and temporal support;
- its encoding;
- how contributions combine;
- the fidelity each consumer needs.

Where consumers must agree, one module is the authority, and the others approximate it within a stated bound.

Derived quantities follow their source. Displacement and its shading normal need compatible derivatives, and a
changing frequency needs an integrated phase. Detail is resolved, filtered or statistical, and never counted twice.

## Trace an edit through a reload

Change a local library’s `include_str!` from one file to another without touching its manifest.
Choose files with no other readers. After a successful build, edit each separately. Only the new file
should wake the game. Compare [the source scan](../../../../crates/thrum-cli/src/direct/files.rs)
with [the compiler’s report](../../../../crates/thrum-cli/src/direct/reported.rs). For an input chosen
by a macro, check [which paths the watcher installed](../../../../crates/thrum-cli/src/launch/changes/reported.rs).

If the [edition](../../../../crates/thrum-cli/src/launch/live/save.rs) changed, check which updates
the game received. Let the host accept a write and lose the final status reply. Revert the file.
[Read back the installed value](../../../../crates/thrum-cli/tests/change_and_see/receipt.rs).
The first reload should repair it and the second should send nothing.

```sh
# Receipt decisions in the CLI library
./dev cargo test --offline --locked --package thrum-cli --no-default-features --lib \
  launch::live::receipt::tests::only_a_complete_receipt_settles_successful_or_uncertain_writes -- --exact
# Installed values on macOS
./dev cargo test --offline --locked --package thrum-cli --no-default-features --test it \
  change_and_see::receipt::a_revert_reaches_the_game_after_a_partly_delivered_data_save -- --exact
```

## Check whether observation changes the result

Submit a pausing menu at tick 6, step to 7, rewind to 2, then submit it again. A new game at 2 pauses
on its next step. The restored game must do the same. Read the label after that step. Calling
[`texts()`](../../../../crates/thrum-game/src/game/host/screen/harness.rs) before rewinding can submit
another interface and acknowledge the old request. That extra picture can hide the bug.

## Separate commit time from animation time

Step once, pause for two ticks, resume and step once more. Hold the next rules result while drawing.
The published page has committed tick 4. Animation has advanced two ticks. Compare epoch, timeline and
commit tick at the [source](../../../../crates/thrum-game/src/game/play/hosted/clock.rs) and the
[picture reader](../../../../crates/thrum-game/src/game/play/hosted/picture.rs). If they disagree, trace the
first conversion between clocks. A retry or a looser page check would hide a stale publication.

## Identify the source of the next tick

Pause the first recorded tick. Step with the developer tool and compare the pause and digest with
[normal playback](../../../../crates/thrum-game/src/game/recording.rs). If a check fails after the world
commits, record that tick and ask for another step. A refused replay must stay stopped. A second tick of
live input points to the transition that discarded the cursor. Also test a refusal before the commit.
Only the failure after commit can have advanced the tick.

## Follow a worker fault back to its rule

Two games can fail in the same rule with the same text. Make their entities different and order the failures
with a channel. Check the original panic payload, the entity each caller reports and what a later successful
job observes on the reused thread. [The fault tests](../../../../crates/thrum-game/src/fault/tests.rs)
show the case. Matching by text loses the identity of the invocation.

## Trace a rewind through both viewers

Give only the second camera a kick. Rewind before displaying another picture. Check the two depths,
shake and the first press after replacing the event baseline. A prediction correction can keep an effect
that is still playing. A change to a different branch discards the old effect and pending requests.

[Presentation](../../../../crates/thrum-game/src/presentation.rs) computes the retained prefix once.
Each callback gets the whole viewer slice, so readers in a second scene move with the branch.

```rust
// From crates/thrum-game/src/presentation.rs
let lost = events.truncate(tick);
let counts = events.counts_through(Some(tick));
for callback in frames.iter().flatten() {
    callback.rewind(&mut self.viewers, tick, &counts, lost);
}
```

Check the retained prefix and a replaced baseline separately. Test the primary viewer alone as a control.
Compare the same sequence without a diagnostic draw. Reading the interface can submit another picture and
hide the gap between a request and its acknowledgement.

## Check the correction

Write a test that exposes the broken relationship, against an analytic or independent reference where one exists.
Two evaluators that share an omission can't catch it. Then re-inspect the ordinary output in motion, with its
neighbours running, and measure the cost. Say in the commit message what the experiment established and what it
did not prove.
