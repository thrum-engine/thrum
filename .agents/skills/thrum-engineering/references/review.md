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

For a loader change, edit a name after its library scope closes and try a name belonging only to a different
build. Reject a multi-field edit on its last field. Read both games again, including their developer labels.

For a [reload](../../../../crates/thrum-game/src/game/reload.rs), leave one decision waiting behind another.
Keep the function name and change its return type. Resolve the first request and observe the next one.
With a compatible type, the player should keep the queued hand. With an incompatible type, the loader should
explain the restart. A successful response alone cannot tell you whether the next action will work.

Flag a second implementation when the same decision can now disagree. Give the input that separates them,
the observed result and the smallest change that leaves one owner. A smaller file count alone says little
about who can mutate state.

Two endpoints can agree on the wrong result. [The delayed setting test](../../../../crates/thrum-game/src/game/host/matches/tests/dev_authority.rs)
changes walk from 2 to 6, then run from 3 to 9 before the first reply. Check for `(6, 9)` in addition to
checking that the peers and replay agree. A whole-group replacement can leave everyone at `(2, 9)`.

For a bounded queue fed by live and recorded requests, fill it exactly, then exceed the limit with two
individually valid batches. Retry without new input. Check what survived, what was refused and whether
an unrelated command ran exactly once.

If a change touches reconnect, cut the link with the first edit unconfirmed. Reuse the guest’s world and
seat, then edit the same group again. Verify the second edit settles and each tool caller gets one reply.
Recreating the game would discard the stuck request before the test could observe it.

Vary both the number of requests and the bytes in each one. An ordered action can fit by itself and overflow
a batch. Check what the [input encoder](../../../../crates/thrum-network/src/input_batch.rs) actually wrote.
Then check which requests have a reply and which still await admission.

## Try to make two consumers disagree

| Shared decision | Change one input | Observe both answers |
|---|---|---|
| A worker and the inline clock | Hold a stick during three pictures while a worker owns the world. Pause and resume first. | Compare the rotation, the committed page identity and the paused animation clock separately. |
| A second local viewer and the primary | Request a pause on player two. Rewind before displaying again. | Check both physical controllers, camera effects and the next press seen by each event reader. |
| A test and a screen sending commands | Queue one through `TestGame::send` and one through `Outbox`. Replace the player in the same seat, step, then send both again. | [Read the commands](../../../../crates/thrum-game/src/game/session_tests.rs). Neither old command should arrive. Each new one should arrive once under the replacement's full `Player` identity. Check replay too. |
| A listener and the viewport it used | Join three local players with a keyboard and two pads. Put only the middle player under a roof, then have them leave. | [The mixer](../../../../crates/thrum-game/tests/listen.rs) must go from four rain emitters to two. Joining the roster alone creates no listener. |
| Saving and multiplayer prediction | Ask for a checkpoint in an unconfirmed tick, then correct the prediction. | Observe durable bytes after confirmation and the advertised slot while the request waits. |
| Two loads of one scene | Install a new feature with the same passes, then try a detached old extent. | The replacement must survive. Both cameras need a view. |
| An incremental cook and a cold cook | Change a level's external vertex buffer without editing the model file. | Compare product bytes, diagnostics and the version that a reader could acquire. |

Inspect three paths for a structural rule. Exercise the full inventory, an edit to the reader alone and
a change to the provider while the reader stays untouched. Include a named alias or a stored reference.
A compiler error can prove privacy. A clean run of both variants proves the intended caller still works.

When moving code behind a [named check](../../../../scripts/cargo_cases.py), exercise the destination path
alone. Assert that it still selects the case in [the quick selection tests](../../../../scripts/test_repo_check.py).
Giving the selector both paths can hide a missing trigger because the old path still selects the case.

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
