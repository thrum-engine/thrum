"""Shared build, capture and display-tick helpers for Apple presentation checks."""
import background_launch

import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
from statistics import median

from rust_compiler import CHANNEL


ROOT = Path(__file__).resolve().parents[1]
RECIPE = {"portable": "Ok(Portable)", "apple-tile": "Ok(AppleTile)"}


def run(*argv, env=None, timeout=300):
    return subprocess.run(argv, cwd=ROOT, env=env, check=True, timeout=timeout)


def mac_binary(*, cook=False, counters=False, crowd=False, build_env=None):
    env = {key: value for key, value in os.environ.items() if not key.startswith("THRUM_")}
    env.update(CARGO_TARGET_DIR=str(ROOT / "target"), RUSTC_WRAPPER="")
    env.update({key: os.environ[key] for key in ("THRUM_BACKGROUND", "THRUM_DISPLAY", background_launch.VIRTUAL_ID) if key in os.environ})
    env = background_launch.environment(env)
    env.update(build_env or {})
    package = "crowd-2d-view" if crowd else "v1-game"
    targets = ["-p", package, "--bin", package]
    if counters:
        feature = "thrum-app/creation-counters" if crowd else "v1-game/creation-counters"
        targets += ["--features", feature]
    if cook:
        targets += ["-p", "thrum-cook", "--bin", "thrum-cook"]
    run("rustup", "run", CHANNEL, "cargo", "build", "--locked", "--offline", "--release",
        *targets, env=env, timeout=900)
    return Path(env["CARGO_TARGET_DIR"]) / "release" / package, env


COOKED = "THRUM_PRESENTATION_COOKED_STORES"


def cook_store(store, cooker):
    """Cook the valley into `store` with `cooker`, the thrum-cook built beside the binary the check
    runs, once per run: a leased check's cook was made before its lease.

    The record is in the process environment, because this script runs as __main__ while the proof
    modules import it again under its own name. It names the cooker too, so a store cooked by another
    build's cooker is cooked again."""
    from run_v1_showcase import SOURCE

    key = f"{Path(store).resolve()}={Path(cooker).resolve()}"
    cooked = set(filter(None, os.environ.get(COOKED, "").split(os.pathsep)))
    if key not in cooked:
        run(str(cooker), "cook", str(SOURCE), str(store))
        os.environ[COOKED] = os.pathsep.join(sorted(cooked | {key}))
    return store


def run_mac_arm(output, binary, env, recipe, name, frames, capture):
    arm = output / f"{recipe}-{name}"
    arm.mkdir()
    launch = dict(env, THRUM_RECIPE=recipe, THRUM_V1_FRAMES=str(frames),
                  THRUM_MAC_TRANSITION=str(arm), THRUM_MAC_TRANSITION_ARM=name)
    if background_launch.display_metadata(launch):
        launch["THRUM_WINDOW_REPORT"] = str(arm / "window.jsonl")
    if capture:
        launch.update(THRUM_MAC_TRANSITION_TAP=str(arm), THRUM_MAC_TAP="on")
    with (arm / "game.log").open("w") as log:
        result = subprocess.run(["/usr/bin/caffeinate", "-d", "-i", "-u", str(binary)],
                                env=launch, cwd=ROOT, stdout=log, stderr=subprocess.STDOUT,
                                timeout=120, check=False)
    return arm, result


def read_rows(path):
    return [json.loads(line) for line in path.read_text().splitlines()]


def annotate_display_ticks(arm, rows, calls, expected_conflict):
    by_sequence = {}
    for row in rows:
        by_sequence.setdefault(row["sequence"], []).append(row)
    ticks = read_rows(arm / "display.jsonl")
    expected_numbers = list(range(1, len(ticks) + 1))
    if (not ticks or [tick["callback"] for tick in ticks] != expected_numbers
            or [tick["sequence"] for tick in ticks] != expected_numbers
            or not set(by_sequence).issubset(expected_numbers)):
        raise ValueError(f"display callback coverage is incomplete in {arm}")
    game_log = (arm / "game.log").read_text()
    if not expected_conflict:
        summary = re.search(r"; presented=(\d+); callbacks=(\d+); display_link_callbacks=(\d+);", game_log)
        counts = (sum(row["presented"] for row in rows), len(rows), len(ticks))
        if not summary or tuple(map(int, summary.groups())) != counts:
            raise ValueError(f"frame and callback logs disagree with the host's counts in {arm}: {counts}")
    presents = [row for row in rows if row["present_media"] is not None]
    if any(row["presented"] != (row["present_media"] is not None) for row in rows):
        raise ValueError(f"present timestamps disagree with the frame records in {arm}")
    work = [(row["sequence"], stage, started, ended)
            for row in rows for stage, started, ended in row["work"]]
    for index, tick in enumerate(ticks):
        successor = ticks[index + 1] if index + 1 < len(ticks) else None
        start = tick["media"]
        end = successor["media"] if successor else float("inf")
        if not start < min(end, tick["target"]) or tick["dispatched"] < start:
            raise ValueError(f"invalid display timestamp in {arm}: {tick}")
        # The last callback owns the remainder of the run. Present calls are
        # assigned by time, while frame work is also joined to its own target.
        tick["interval_end"] = successor["media"] if successor else None
        presented = [row for row in presents if start <= row["present_media"] < end]
        configure = [call for call in calls if call["started"] < end and start < call["ended"]]
        frames = [dict(status=row["status"], submission=row["submission"],
                       work_started=row["work"][0][1], work_ended=row["work"][-1][2],
                       present_media=row["present_media"])
                  for row in by_sequence.get(tick["sequence"], [])]
        if any(frame["work_started"] < tick["dispatched"] for frame in frames):
            raise ValueError(f"frame work precedes its display target in {arm}: {tick}")
        missed = [frame["status"] for frame in frames
                  if frame["present_media"] is None and frame["work_ended"] <= end]
        active = [dict(sequence=sequence, stage=stage,
                       overlap_ms=(min(end, ended) - max(start, started)) * 1000)
                  for sequence, stage, started, ended in work
                  if max(start, started) < min(end, ended)]
        tick["target_frames"] = frames
        if configure:
            tick["configure_calls"] = configure
        if active and not presented:
            tick["active_stages"] = active
        if not frames and successor:
            # The host keeps one pending target, overwritten by the next
            # callback. Complete frame coverage proves this target was unused.
            tick["superseded_by"] = successor["sequence"]
        if presented:
            tick["outcome"] = "presented"
            tick["presented_submissions"] = [row["submission"] for row in presented]
        elif any(end <= call["ended"] for call in configure):
            tick["outcome"] = "configure"
        elif tick["dispatched"] >= end:
            tick["outcome"] = "display callback dispatched after its interval"
        elif frames and frames[0]["work_started"] >= end:
            tick["outcome"] = "target frame work started after its interval"
        elif missed:
            tick["outcome"] = missed[-1]
            tick["frame_deferrals"] = missed
        elif not frames:
            tick["outcome"] = ("display target superseded before frame work" if successor
                               else "run ended with the last display target pending")
        else:
            # Use this target's stage at the close, even if work from another
            # target occupied more of the interval.
            finishing = next((stage for sequence, stage, started, ended in work
                              if sequence == tick["sequence"] and started < end <= ended), None)
            if finishing is None:
                raise ValueError(f"no observed reason for the missed display interval in {arm}: {tick}")
            tick["outcome"] = finishing
    if sum(len(tick.get("presented_submissions", [])) for tick in ticks) != len(presents):
        raise ValueError(f"not every present belongs to a recorded display interval in {arm}")
    (arm / "display-receipt.json").write_text(json.dumps(ticks, indent=2) + "\n")
    return ticks


# The fixed route keeps the two history arms at the same submitted state, including phase.
SCALE_STEPS = {36: 85, 72: 75, 108: 67, 144: 50, 180: 67, 224: 75, 260: 85, 300: 100}


def scale_environment(output, *, counters=False, build_env=None):
    from run_v1_showcase import MOVING_ROUTE, store_root

    binary, env = mac_binary(cook=True, counters=counters, build_env=build_env)
    store = cook_store(output / "store", binary.with_name("thrum-cook"))
    route = json.loads(MOVING_ROUTE.read_text())
    root = store_root(store)
    if root != route["cooked_root"]:
        raise ValueError(f"cooked root {root} differs from the route's {route['cooked_root']}")
    return binary, dict(env, THRUM_ASSET_STORE=str(store), THRUM_SCENE="valley",
                        THRUM_RECIPE="portable", THRUM_RECONSTRUCTION="taau",
                        THRUM_ROUTE_OVERLAY=route["overlay"]), route


def scale_route(output, binary, env, route_path, arm, windows=()):
    capture = output / arm
    run(str(binary), env=dict(env, THRUM_CAPTURE_SCENE=str(capture),
        THRUM_CAPTURE_ROUTE=str(route_path), THRUM_ROUTE_RENDER_SCALE=arm,
        THRUM_CAPTURE_WINDOWS=json.dumps(windows)), timeout=300)
    header, *rows = read_rows(capture / "route.jsonl")
    if (header["backend"], header["recipe"], header["reconstruction"]) != ("Metal", "Ok(Portable)", "Taau"):
        raise ValueError(f"wrong scale target: {header}")
    return capture, header, {row["route_tick"]: row for row in rows}


def scale_reference(output, env, *, metalfx=False):
    from reconstruction_difference import compare, self_check
    from run_v1_showcase import ROUTE

    self_check()
    frames = output / "still-frames"
    env = dict(env, THRUM_RECONSTRUCTION_OUTPUT=str(frames),
               THRUM_RECONSTRUCTION_SCALE_STEPS="1", THRUM_REQUIRE_GPU="1")
    if metalfx:
        env = dict(env, THRUM_RECIPE="apple-tile", THRUM_METALFX_QUALITY="1")
    with (output / "reference.log").open("w") as log:
        subprocess.run(["cargo", "test", "--locked", "--offline", "--release", "-p", "v1-game",
                        "--lib", "reconstruction_reference_on_submitted_game_frames", "--",
                        "--ignored", "--nocapture"], cwd=ROOT / "tests/v1-game", env=env,
                       stdout=log, stderr=subprocess.STDOUT, check=True, timeout=900)
    checkpoints = {}
    arms = {"taau": 100, "taau-85": 85, "taau-75": 75, "taau-67": 67, "taau-50": 50}
    header = b"P6\n640 360\n255\n"
    for name in ROUTE:
        folder = frames / name
        def pixels(mode):
            raw = (folder / f"{mode}-64.ppm").read_bytes()
            if not raw.startswith(header) or len(raw) != len(header) + 640 * 360 * 3:
                raise ValueError(f"invalid whole-frame reference image: {name} {mode}")
            return raw[len(header):]
        rows = read_rows(folder / "frames.jsonl")
        held = {(r["state"], json.dumps(r["celestial"]), tuple(r["exposure"][:4]),
                 r["cooked_generation"]) for r in rows}
        if len(held) != 1 or not json.loads((folder / "linear-cycles.json").read_text())["within_float_rounding"]:
            raise ValueError(f"{name}: M3 reference arms did not hold the same state")
        reference = pixels("reference")
        results = {}
        for arm, percent in arms.items():
            expected = [(axis * percent + 50) // 100 for axis in (640, 360)]
            renders = [r for r in rows if r["mode"] == arm]
            if len(renders) != 64 or any(r["render_extent"] != expected for r in renders):
                raise ValueError(f"{name}: {arm} missing frames at drawn extent {expected}")
            results[str(percent)] = dict(drawn=expected, **compare(pixels(arm), reference))
            if metalfx:
                native = arm.replace("taau", "metalfx", 1)
                renders = [r for r in rows if r["mode"] == native]
                if len(renders) != 64 or any(r["render_extent"] != expected for r in renders):
                    raise ValueError(f"{name}: {native} missing frames at drawn extent {expected}")
                results[str(percent)] = dict(drawn=expected, taau=compare(pixels(arm), reference),
                                             metalfx=compare(pixels(native), reference))
        no_aa = compare(pixels("off"), reference)
        checkpoints[name] = dict(scales=results, no_aa=no_aa, held=next(iter(held)))
    return checkpoints


