# Performance

The owner's policy is to make best-practice decisions for high performance up front, lay the best foundation you
can, build with tripwires, and tune later. Use measured performance tripwires. Record before-and-after figures, and
keep the experience intact. The background is in `docs/design/AI-PERFORMANCE.md` and
`docs/design/decisions/HARDWARE-NATIVE-ENGINE.md`.

## Design for cost from the start

Write a cost account before you choose representations. The account covers counts, frequency, scale and bytes, the
working set and critical path, and every transfer and wait. Include the cheap work repeated every frame, not only the
obvious hot spots. The account goes in the owning design (`AI-PERFORMANCE.md#the-cost-account-in-each-owning-design`
shows its form). A new module doesn't need a slow first version to justify a fast design.

A mechanism that is heavy by design is a design defect. It might need offline sample counts, per-frame
full-resolution copies, redundant transforms or a CPU–GPU round trip to reach the look. Such a mechanism is not
finished, and a look that exists only at seconds per frame is a reference, not a product.

Specialised internals are welcome when their benefit is real and checkable: generated code, compact layouts,
precomputation, incremental work and target-specific paths. Keep their invariants, validity and fallback explicit,
with a comparison against the portable path that shows the output is the same to the eye, or exactly where it is
meant to be exact. Accelerated paths come from the capability registry, keep a portable fallback, and are
promoted only by a measured win. Record each named technique and its source in the technique register
(`AI-PERFORMANCE.md#technique-register`), the maturity ledger's `techniques` list, where each entry names the
capability row that carries its status.

## Per-frame code


Measure resolution separately from iteration. Resolve a column once for the pass and skip absent
columns before walking rows. After a spike, vary only the highest allocated slot. Check the number of
nonempty words scanned and merged, then retire the high handle and confirm the next spawn order after
restore. Use the same input with a held publication and after the reader lets go.

| Work to bound | Distinguishing input | Observe |
|---|---|---|
| A local patch | Change one stand in a bare landscape, then activate grass | Rows visited, upload ranges and bytes, and the final picture |
| A publication | Keep component count fixed and change one high slot while skipping pictures | `columns_resolved`, `live_words_scanned_after_spike` and `dirty_union_words_cleared` |
| A changed lake | Move one stage in an unchanged survey and cross the saddle | `lake_stage_upload_bytes` stays zero. Check the moving shore as well. |
| A headless trial | Compare one seed and a thousand from the same definition | `retained_trial_event_bytes` stays zero without a reader. Check counters with a reader. |
| A view | Draw an unchanged second eye, drop a frame, then replace the device | Catalog loads, object creations, bytes transferred and each view's history |
| A WebGPU entry | Toggle weather, water and the two together | Weigh the assembled entry point with Naga. Count the bindings of every stage independently. |

Run [the work cases](../../../../scripts/cargo_cases.py) with
`python3 scripts/repo_check.py --work-budgets`. A fast path must retain the full path's ordering,
error behaviour and rollback. Record work counters with the visible observation or digest that establishes
equivalence.

### Measure the resource that changed

Separate CPU packing and submission from device timestamps and fences. Record calls and bytes independently.
A scatter may write more bytes but spend less host time. A shared texture can save memory while flights
overlap. Inspect the flight intervals before attributing a speedup to overlap. Repeated frames at the same
source tick, a scene switch, a fresh device and a dropped encoder exercise different ownership decisions.

For `SurfaceShader`, inspect a curved receiver, puddles near the slope threshold and the most reflective
material in motion. Count threshold crossings separately from the angular error of the normal. Preserve
the Group 1 boundary between material output and the one fullscreen lighting pass.

## Measure honestly

- **Measure the existing path before claiming a gain.** Use a representative end-to-end workload. Record the build,
  inputs, quality, viewport, device, backend, warm-up and timing conditions. Report tails and cadence, not only
  medians.
- **The GPU here is shared by several agents.** Label timings taken while it was contended. Repeat identical builds
  before attributing a change. Use the `quiet` lock for exclusive measurements. The `gpu` lock allows concurrent draws.
- **Keep kinds of time apart:** CPU stages, driver waits, GPU execution, callback cadence and displayed latency. Where
  execution blocked doesn't say why it blocked.
- **Rerun after integrating.** An isolated kernel explains attribution, but only the assembled workload shows the
  effect. Keep adverse results, and compact records of rejected experiments.

### Choose the measurement that can explain the cost

For a slow tick, split the moving world and four peers from the conditioner alone. For a
shoreline, compare survey preparation with the work per column. Both benches run on the CPU.

```sh
./dev cargo bench --locked --offline -p thrum-core --bench v1_workload
./dev cargo bench --locked --offline -p thrum-water-model --bench surf
```

If the cost appears only when drawing, [compare residency and profile choice](../../../../docs/CAPTURE.md#reproduce-a-display-decision)
before changing the recipe. For paired Metal readings build the executable first. Set
`RECIPE_BINARY` to the executable path that Cargo prints and choose a new output directory.

```sh
./dev cargo bench --locked --offline -p v1-game --features draw-probe --bench recipe_cost --no-run
python3 scripts/device_lock.py quiet --wait 60m -- env THRUM_REQUIRE_GPU=1 python3 scripts/recipe_cost.py --binary "$RECIPE_BINARY" --output tmp/paired-recipes
```

A slow compile in a crowded build tree has a different control. Run
`python3 scripts/check_sdk_fixture_arguments.py` to compare the SDK diagnostics and the compiler
arguments for the same six cases before and after adding stale units in scratch space.

## Check what a reused result belongs to

For work shared across pictures, change one input at a time. Draw the same publication twice with different
screen time, then the same tick on a different timeline. Per-picture input must advance on the first change.
Pose history must follow the new timeline on the second. For multiple eyes, vary only the view and distinguish
[shared scene work from per-view history](../../../../crates/thrum-render/src/runtime.rs) in the counters.

For [pipeline reuse](../../../../crates/thrum-render/src/runtime/tests/device/creation.rs), count a
named pipeline on a cold draw, the next preparation and a preparation after eviction. Look for an
increase, no increase and another increase. Check the pass list or pixels too. Forgetting the draw
would also save a build. Report shader module creation separately.

When reusing a published value, hold one old reader while two newer values retire. Check what every reader
sees and count the writes. For `Arc`, only a successful `get_mut` proves that neither a strong reader nor a
weak observer can see a write to that allocation.

## Remove work before weakening fidelity

Exact savings come first:
- reuse with complete invalidation;
- invariant preparation;
- compact access and batching;
- shared passes and resources;
- removing duplicate draws, uploads and copies.

When you do reduce fidelity, state for each reduction what is simplified, the work saved, the cues at risk and the
transitions it affects. Hiding a consumer can leave its producer fully active.

Some things never change for performance:
- **Delayed and persistent effects survive a cheaper path.** A wake still persists after the boat stops.
- **Graphics quality never changes physics.** Propagation, history and query meaning stay the same at every quality
  setting. A change to simulation fidelity needs an explicit profile and a state-transfer contract.
- **Simulation time isn't dropped to save work.** Catch-up after a hitch is bounded and recovers; it doesn't freeze.

## Optimisation campaigns

When one is commissioned:

- **Fix the terms first:** the objective, the workload, the quality constraints, the evaluator revision and the
  resource limits.
- **Let candidates change anything that matters:** algorithms, representations, schedules and cooked products.
- **Keep the evaluator and its thresholds apart from the candidates.** Screen cheaply. Rebuild and retest the
  finalists on fresh workloads, because a repeated search can select noise.
- **Keep the baseline and finalist sources and the decisive evidence**, under `docs/ASSET-LIFECYCLE.md`.

Report what improved, what regressed, what was rejected and what remains unmeasured. Native or headless results
don't certify another client.
