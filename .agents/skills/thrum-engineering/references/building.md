# Building in Thrum

What proves a feature here, how capture works, and which claims need which evidence.

## Prove an optional feature can be absent

A workspace build can enable an optional dependency through another package. Run
`python3 scripts/repo_check.py --feature-trees` for the dependency graph and
`python3 scripts/repo_check.py --isolated-tests` for the named cases. The
[case list](../../../../scripts/cargo_cases.py) pairs each test with its binary, feature set and inputs.
The [launcher](../../../../dev) adds `dev-features/lines` to a normal package run. For example,
`--features multiplayer` alone also enables the development link. To test a retail multiplayer build, pass
`--no-default-features --features default,multiplayer`. For a minimal build, omit `default` too.

For one case, use its listed target and exact path. This command checks a recording without optional features.

```sh
./dev cargo test --offline --locked --package thrum-game --lib --no-default-features \
  game::recording::sent::tests::a_packed_recording_names_the_missing_feature -- --exact
```

Read the fully qualified case name and its result. Require one pass. Zero cases leave the behaviour untested.

For a solo game with its defaults, run a test in the integration binary. This also builds the SDK fixture
program. Compiling just the library misses guest-only imports in either target.

```sh
./dev cargo test --offline --locked --package thrum-game --test it --no-default-features --features default \
  water3d::raising_one_lake_moves_its_shore_without_a_level_build -- --exact
```

For a web feature, compare the [page sets](../../../../crates/thrum-cli/tests/fixtures/page-features.tsv)
with [the CLI recipes](../../../../crates/thrum-engine/engine.rs) and check the matching wasm target.
Trace [`page_needs`](../../../../crates/thrum-game/src/game/host/description.rs) through
[`shipping_page`](../../../../crates/thrum-cli/src/export.rs) to `Fit::features`. With checked
rules, woods and the cloud sea below an island fit the indoor set. Turning on overhead weather
through `pinned-metal` would drag its renderer into every indoor game. A lake in a later mission
needs water in the export. An unchecked level writer can require it too. Check the
[missing-feature response](../../../../crates/thrum-game/src/game/play/hosted/outdoors.rs) and
[late join](../../../../crates/thrum-game/tests/water3d.rs). A guest must draw the lake it receives
without calling `pour`.

Check what a change to the table alone selects for `./dev check`.

```sh
printf '%s\n' crates/thrum-cli/tests/fixtures/page-features.tsv | ./dev selection --paths
```

Look for `test_repo_check.py` in the script suites. Its [feature assertions](../../../../scripts/test_repo_check.py)
must still catch a missing `pinned-metal` when the table and `Fit::features` agree on the wrong set.

When a replay changes, check [the registered sizes](../../../../.config/architecture.toml)
against [the retained runs](../../../../scripts/retained_traces.py). Run the omission test before
starting a device. Compare the first changed tick with the earlier build before replacing any record.

```sh
python3 scripts/test_repo_check.py RetainedTraces
```

The [short patrol](../../../../tests/walkers3d-sdk/tests/it.rs) checks door releases through tick 360.
It cannot catch a change at the far end of a double door minutes later. Run the full registered
timeline when changing movement. A count of completed trips can agree while individual ticks differ.

For a worked Rust example, copy a short section from the owner or its test. Start the block with `// From`
and the repository path. If setup and the assertion live apart, show [two short excerpts](patterns.md#logic-without-a-device).
`./dev check-docs` compares each excerpt with its source. Use prose for the steps between them.


## Check the shipped build

The [build sets](../../../../crates/thrum-engine/engine.rs) describe what a customer receives.
`tools/dev-features` keeps local builds warm. Run `./dev cargo tree -p thrum-cli --all-targets --no-default-features`
and `./dev cargo tree -p thrum-game --all-targets --no-default-features` when tracing an unexpected GPU edge.
Keep the union of normal and build dependencies acyclic across targets and features. A Windows build script
can close a cycle through an optional library even on a Mac. Give a test helper only a
`dev_only_workspace_dependencies` entry. Check the dependency path and the reason it is present with
`./dev cargo tree -p thrum-cli --all-targets --edges normal,build,dev -i thrum-core`.

Capture the name-bearing WebAssembly module directly after `wasm-ld` and before name stripping.
Run [the linked-symbol check](../../../../scripts/web_closure.py) on that file. For example, use
`python3 scripts/web_closure.py weather marble.wasm` for the weather-only game. The flat Skylark
and indoor Night profiles use `flat` and `indoor`. Inspect the change to both the uncompressed and gzip sizes.
Measure a cold page independently with [the first visit script](../../../../site/first_visit.mjs).
Use its `--weigh` mode with the built `weigh_shader` example in a separate run. Inspect every entry
requested before play. The instrumentation itself costs time.

Run `python3 scripts/repo_check.py --stage-budgets` on graph, binding or shader changes and
`python3 scripts/repo_check.py --work-budgets` for simulation, saves, trials and uploads. Each group
requires the named case to pass once. When a guard changes, run the guard suites in
[the check workflow](../../../../.github/workflows/check.yml) and try both a refusal and a legal change.

## A feature is proven in a scene

Use a public SDK example with real assets and the features that share the pass. Exercise launch,
steady play, a refused change and recovery at the same camera. Compare the next submission with a
fresh game at the same input. A solver or shader probe explains a discrepancy. Record the visible
result in the running scene as well. If the feature still needs the engine fixture, say which public
path the evidence leaves open.

Run `./dev quick` while editing. Run `./dev check-docs` for the book and local links, and
`./dev slow book` to execute the examples. Use `./dev check-all` for the CPU matrix, and
`./dev gpu-tests --changed` plus `./dev pictures` for changed rendering. Run the entire
`./dev gpu-tests --workspace` suite when a shared binding, profile or lifetime changes.

## Capture

Engine capture renders the running game's frames through the shipped renderer, off-screen, at the shipped
simulation rate and settings. It needs no display and no Screen Recording grant, so it is how motion is watched.
The runbook is `docs/CAPTURE.md`, and the modes each target supports are in `docs/TARGETS.md`. Keep the encoded
clip, the per-frame GPU timings and a few cited stills, and delete raw frames once they are encoded. Capture once,
after your last merge: a capture from before a rebase shows a different build from the one under review.

Presentation (cadence and latency on the real display) is a separate measurement in a real window, needed only by
items about pacing.

## Which claim needs which evidence

- **Timing:** `benches/` (divan, `=0.1.21`) with a stored baseline.
- **Allocation:** a counting-allocator test, such as `tests/v1-game/tests/frame_alloc.rs`.
- **Parsers of untrusted bytes** have bounded fuzz targets for
  [wire input](../../../../crates/thrum-network/examples/fuzz_input_batch.rs) and
  [cooked products](../../../../crates/thrum-asset/examples/fuzz_products.rs).
- **Devices, frame time and visuals:** only runs on the targets in `docs/TARGETS.md` (this M3 Max, Chrome and the
  iPhone simulator). The simulator shows function, never speed. A Mac standing in for an iPhone is labelled
  `proxy:iphone`.
- **Reference pictures:** run `./dev pictures` after a rendering change. Look at what moved, and accept a change you meant
  in the same landing with `./dev pictures --accept`.
- **Status:** the capability's one-line row in `docs/design/maturity.json`, with implementation, correctness,
  visuals and device kept apart and a pointer to what proved them. A check passing moves none of
  them. Edit the row in place only when the landing changes what it says; figures and captures go in the evidence
  ([the five rules](../../../../docs/design/MATURITY.md#what-a-landing-writes)).
- **Evidence:** the commit message says what was run and what it showed. Keep a clip or a few stills in
  `.evidence/<MODULE>/` when a picture is the proof. Bulk output follows `docs/ASSET-LIFECYCLE.md`.

Report the result, what was verified with its evidence, the measured cost, and what remains unqualified or failed.
A path that couldn't be run, such as a fallback, a device or a resource-loss case, stays unqualified rather than
passing quietly.

## Leaving the machine

Keep captures and useful evidence under the [storage rules](../../../../docs/ASSET-LIFECYCLE.md).
For a finished worktree follow [the branch instructions](../../../../CONTRIBUTING.md#join-a-branch).
