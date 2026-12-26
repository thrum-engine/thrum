# Targets, and what is proved on them

The devices that Thrum is made for and measured on, and how hard a claim about each is proved.

## Targets

| Target | What it is | Run | Capture | Edge conditions |
|---|---|---|---|---|
| mac-metal | An M3 Max, 120 Hz ProMotion, Metal | `scripts/run_v1_showcase.py`, `./dev` scenarios | [engine capture](CAPTURE.md): `still`, `fixed`, or `realtime`; active-panel rows separate | Low sun, storm, distance, fast camera, full refresh |
| chrome-webgpu | Chrome, portable WebGPU recipe | the browser showcase | [engine capture](CAPTURE.md): `fixed` or `realtime`; DOM/browser chrome separate | Same scenarios as mac-metal |
| ios-sim | iPhone 18 Pro simulator (function only, never speed) | the iOS route | [engine capture](CAPTURE.md) + `simctl` for UI/lifecycle | Rotation, background and foreground |

- Name a target in the [maturity ledger](design/MATURITY.md) by these words, plus `linux-host`. Label a Mac stand-in for
  the iPhone `proxy:iphone`. There is no physical iPhone.
- A claim about submitted output or motion uses T2 engine capture, which needs no screen recording. Engine pixels are
  not display swaps. Built-in-panel cadence and OS-window captures need the panel, under
  `python3 scripts/panel_sitting.py --record <folder> -- <command>`.
- Take a lock only around the part that needs the device, and never nest one: `python3 scripts/device_lock.py gpu -- <command>`.
  The `./dev` commands take their own.
- A timing taken while others work is a tripwire: write the load beside it, and fail only on collapse or missing data.

## What is proved, and how hard

Thrum aims for the most plausible result as fast as possible, not physical accuracy for its own sake.

- **Visual work passes on the whole look and on speed.** Watch it in motion as a player first: would this pass as the same
  feature in a shipped high-end game? A "no" names what reads wrong, and is asked again after each fix.
- **Physical and `f64` references diagnose; they never gate.** No test holds a shader within a bound of one. Tune by eye
  where the look fails, and say what changed.
- **Reference pictures catch unintended changes.** A deliberate change to the picture accepts them in the same landing
  ([how](../CONTRIBUTING.md#reference-pictures)).
- **Prove strictly where a silent failure is costly:** networking, simulation determinism, cooked formats, module
  contracts, and regressions such as culled against unculled output.
- **Match proof to risk.** No proof costs more than the fault it would catch.
