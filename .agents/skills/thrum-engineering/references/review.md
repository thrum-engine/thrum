# Review in Thrum

How strict to be, where defects have been found, and the failures this engine has already paid for.

## The bar

Rendering and visual work passes when it looks as good as a shipped high-end game against its inspection list and
runs fast (the owner, 17 November 2026). A difference from a physical or `f64` reference is not
a Must Fix by itself; it becomes one when it shows as a failed inspection item, breaks a contract between modules,
or changes what a query answers a game. A changed reference picture needs its reason in the commit message, not a
justification of the new pixels. Full rigour belongs where a failure is silent and costly: networking and
transport, simulation determinism, cooked formats and the contracts between modules.

A Must Fix is something a player, a game maker or another module would meet. Paperwork that could be tidier is a
Suggestion. A fix round is judged on what failed and what the fix touched.

A matching digest can hide a lost request. In a lobby, choose six rooms and then nine turns before the first
choice arrives. Assert both values on the host and peer, then compare their digests. Repeat with one action
slot left and check the requested scene too. See [the lobby harness](../../../../crates/thrum-game/src/game/host/matches/harness/tests/lobby.rs).

## Check the boundary the change claims

Start with a change that should require one decision. If a rewind has to know which queues every viewer
keeps, move that knowledge into the viewer. Keep the decision to rewind with the session. A private field
still gives every caller control if the only way to do the job is through a broad mutable getter.

Trace one successful request and one refusal from the caller to the first observable effect. Name the module
that decides, the state that can change and the person who would notice a disagreement. A component that
borrows `TestGame` can bypass an otherwise private session. A presenter can often take a published page and
return the viewer's requests instead.

Check the entry point the test actually calls. A direct render can pass while the hosted path skips input.
For a worker change, hold a stick over several pictures before polling the worker. Compare the angle with inline
play and the digest after settlement. [The worker tests](../../../../crates/thrum-game/src/game/play/hosted/rules.rs)
show the two observations. With a second player, check both the queued pause and which controller accepts
the next press. One can be right while the other is wrong.

When a typed value crosses a recording or a match, give two local types the same full name and layout.
Have one rule add 1 and the other add 10. Trigger only the second. Compare live play, ordinary replay and
[a carried turn](../../../../crates/thrum-game/src/game/host/carried.rs). Reject ambiguous declarations.
With only the first [save type](../../../../crates/thrum-game/src/game/save/tests.rs) registered, restoring
the second must leave the count unchanged and report the failure. Two readers of one type should still work.

For [live inspection](../../../../crates/thrum-game/src/game/dev/entity_tests.rs), reuse a component
name from the reply as a group filter. Try `Meter<Heart>`, then put a second `Heart` in another module.
Give two games the same first entity ID with different values. Retire one entity and reuse its slot.
The old watch must return null and the other game must still show its own value.

For a tool that issues several requests, give its last argument a bad value. For example, ask
[`listen`](../../../../crates/thrum-cli/src/mcp.rs) to solo a sound and step 300 ticks, then record zero seconds.
[Refuse the duration](../../../../crates/thrum-cli/src/mcp/arguments.rs) before the sound or tick changes.
Repeat with a valid duration. Also [call the game directly](../../../../crates/thrum-game/src/game/host/listen.rs)
with a stepped frame waiting. After a refusal, the display should still receive that frame once.

For a loader change, edit a name after its library scope closes and try a name belonging only to a different
build. Reject a multi-field edit on its last field. Read both games again, including their developer labels.

For a [reload](../../../../crates/thrum-game/src/game/reload.rs), leave one decision waiting behind another.
Keep the function name and change its return type. Resolve the first request and observe the next one.
With a compatible type, the player should keep the queued hand. With an incompatible type, the loader should
explain the restart. A successful response alone cannot tell you whether the next action will work.

[Reload twice](../../../../crates/thrum-game/src/game/dev/holds.rs) before the next tick. Try a new link and a
reused one. A five-tick hold after two ticks has three left. Before sampling again, a paused game must
refuse a rewind mark while the hold is active. Remove the action map and check that the next step succeeds.

Flag a second implementation when the same decision can now disagree. Give the input that separates them,
the observed result and the smallest change that leaves one owner. A smaller file count alone says little
about who can mutate state.

Two endpoints can agree on the wrong result. [The delayed setting test](../../../../crates/thrum-game/src/game/host/matches/tests/dev_authority.rs)
changes walk from 2 to 6, then run from 3 to 9 before the first reply. Check for `(6, 9)` in addition to
checking that the peers and replay agree. A whole-group replacement can leave everyone at `(2, 9)`.

[Keep both resources and their defaults](../../../../crates/thrum-game/src/game/host/matches/tests/baseline.rs).
Give one build a control for music and the other a control for voices. The peers must refuse the match
before play. The slot on the wire counts [editable groups](../../../../crates/thrum-game/src/settings.rs).
A resource with no control takes no slot.

[Replay](../../../../crates/thrum-game/src/game/host/recording.rs) owns its input. The developer's
[carried turn](../../../../crates/thrum-game/src/game/host/carried.rs) can combine recorded and live
requests. [Fill the queue](../../../../crates/thrum-game/src/game/recording/tests/command_identity.rs)
exactly, then exceed the limit with two individually valid batches. Retry without new input.
Check what survived, what was refused and whether an unrelated command ran exactly once.

If a change touches reconnect, cut the link with the first edit unconfirmed. Reuse the guest’s world and
seat, then edit the same group again. Verify the second edit settles and each tool caller gets one reply.
Recreating the game would discard the stuck request before the test could observe it.

Vary both the number of requests and the bytes in each one. An ordered action can fit by itself and overflow
a batch. Check what the [input encoder](../../../../crates/thrum-network/src/input_batch.rs) actually wrote.
Then check which requests have a reply and which still await admission.

## Try to make two consumers disagree

| Shared decision | Change one input | Observe both answers |
|---|---|---|
| Rust and the live shader catalog | Embed one shader with `include_str!`. Edit it, then edit another shader used only as an asset. | [Check both actions](../../../../crates/thrum-cli/src/launch/changes.rs). Both edits update live shaders. Only the first needs a build. |
| A moving object and a source edit | Move a house, then save Rust while the [catalog waits for admission](../../../../crates/thrum-cli/src/launch/live/save.rs). | A move alone updates data. The edition containing the new Rust must also request a build. |
| A worker and the inline clock | Hold a stick during three pictures while a worker owns the world. Pause and resume first. | Compare the rotation, the committed page identity and the paused animation clock separately. |
| A second local viewer and the primary | Request a pause on player two. Rewind before displaying again. | Check both physical controllers, camera effects and the next press seen by each event reader. |
| A test and a screen sending commands | Use [`TestGame::send`](../../../../crates/thrum-game/src/game/host/admission.rs) for the first local player and `Outbox` for that player's view. Replace the player in the same seat, step, then send both again. | [Read the commands](../../../../crates/thrum-game/src/game/session_tests.rs). Neither old command should arrive. Each new one should arrive once under the replacement's full `Player` identity. Check replay too. |
| A listener and the viewport it used | Join three local players with a keyboard and two pads. Put only the middle player under a roof, then have them leave. | [The mixer](../../../../crates/thrum-game/tests/listen.rs) must go from four rain emitters to two. Joining the roster alone creates no listener. |
| Host checkpoints and guest progress | Give each machine a different local slot, predict ahead, then repair. | The [guest keeps its own slot](../../../../crates/thrum-game/src/game/host/matches/tests/saves.rs). Only the host writes the checkpoint. Compare the [guest’s saved profile](../../../../crates/thrum-game/src/game/host/matches/harness/tests/profiles.rs) with the confirmed tick, even when prediction was correct. |
| A timed hold and the network clock | Hold a button and steer for 12 ticks. Pause after three, poll a guest four times without advancing time, then try one late poll. | Count [accepted frames](../../../../crates/thrum-game/src/game/host/matches/drive.rs). Idle polls spend zero, each accepted frame spends one eligible tick and a refused frame spends none. The rules must see 12 active ticks. |
| A keyboard and a linked tool | [On both host and guest](../../../../crates/thrum-game/src/game/host/matches/harness/tests/linked.rs), hold an unrelated key during a linked button and axis edit. Repeat with the bound key. | Count each action in the rule. The unrelated key must leave all 12 ticks intact. The bound key must stay down after the tool lets go. |
| The player and an inspector at the same size | [Read a pixel through the jitter sequence](../../../../crates/thrum-render/src/runtime/tests/device/view_history.rs), then change the inspector's scene. | The player's next submission must follow its own previous frame. Reject a replacement that would switch the display's owner. |
| Two scenes with matching camera IDs | [Offer one scene the other's parked camera](../../../../crates/thrum-render/src/synthetic/history_gpu/tests.rs). | Require the expected error. Both worlds must still accept their original targets, including the parked eye after it returns. |
| Two loads of one scene | Install a new feature with the same passes, then try a detached old extent. | The replacement must survive. Both cameras need a view. |
| An incremental cook and a cold cook | Change a level's external vertex buffer without editing the model file. | Compare product bytes, diagnostics and the version that a reader could acquire. |

Inspect three paths for a structural rule. Exercise the full inventory, an edit to the reader alone and
a change to the provider while the reader stays untouched. Include a named alias or a stored reference.
A compiler error can prove privacy. A clean run of both variants proves the intended caller still works.

When moving code behind a [named check](../../../../scripts/cargo_cases.py), exercise the destination path
alone. Assert that it still selects the case in [the quick selection tests](../../../../scripts/test_repo_check.py).
Giving the selector both paths can hide a missing trigger because the old path still selects the case.

For a script that reads a fixture in a crate, check [the declared inputs](../../../../tools/xtask/src/selection/suites.rs).
Give [quick](../../../../tools/xtask/src/quick/tests.rs) and [check](../../../../tools/xtask/src/selection/steps/tests.rs)
just the fixture, then just an unrelated file beside it. Only the first change should select that reader.

## Visual reviews

Review the captures yourself. Watch moving scenes at 1× and judge whether the movement looks natural and correct.
Video Understanding can inspect the recordings when available. Say what you watched, at what size and on which
build. If you could only inspect stills, leave motion unassessed.

A timing taken while other agents used the GPU is a tripwire, labelled as taken under load. That is expected, not a
finding; a figure quoted without its load is.

## Failures this engine has already paid for

Look for these first. Each passed its author's own checks.

- **Tuning a mechanism that can't make the cue.** A wake's wave model couldn't form a Kelvin wedge at varying speed,
  and hours of gain, resolution and foam work went into it before a short CPU script showed why.
- **Correct but invisible.** True-to-scale wakes and foam were unreadable at the game camera.
- **Judged in the lab.** A cloud look judged at seconds per frame shipped as a 288 ms fog.
- **A plan that only grows.** A cloud plan reached 399 lines of amendments with no criterion that moved.
- **Trials without a governing question.** Nine cloud method families were tried with no question or stopping
  point.
- **Copying the better-looking prototype.** An earlier implementation looked better but was too heavy: a look bar,
  not a technique.
- **Attractive frames without the behaviour.** Moving texture passed for cloud growth and breakup.
- **Paperwork displacing the defect.** Notes and qualification grew while the visible defect stayed.
- **Verdicts from descriptions.** Techniques endorsed from their write-ups, and critics' passes relayed as fact,
  both proved wrong.
- **Shortcuts that pass at the demo point:** fixed domains, constant depths, hard-coded origins, wrapping
  boundaries, or a local field that replaces the module's other regimes instead of composing with them.
