#!/usr/bin/env python3
"""Prove the unattended launch policy using actual AppKit windows and submitted Metal frames."""

import argparse
import datetime
from contextlib import ExitStack
import json
import os
from pathlib import Path
import plistlib
import re
import shutil
import signal
import statistics
import subprocess
import sys
import tempfile
import time

import background_launch
import covered_window
import session_sockets as sockets
import session_windowed
from check_background_windows_core import *  # noqa: F403 -- core display/window probes and helpers

class Kept(Shared):
    """WP11.2: one boot's display, kept with no lease held, through many leases and a sleeping panel."""

    def window_run(self, dest, label, log, screen):
        frames = 60 * (SUBMIT_SECONDS + 2)
        with self.window_lease(dest, frames) as run:
            self.pids["launcher"].add(run.pid)
            rc = run.wait(timeout=300)
        assert rc == 0, (label, rc, (dest / "launcher.log").read_text()[-2000:])
        ready, _ = self.note(dest, label)
        lease = json.loads((dest / "lease.json").read_text())
        window = sockets.Log(dest / "window.jsonl").events("first_submission")[0]
        self.pids["game"].add(window["pid"])
        submitted = self.check_window(dest, log, lease, window, screen, run.pid)
        span = (submitted[-1]["wall_us"] - submitted[0]["wall_us"]) / 1e6 if submitted else 0
        assert span >= SUBMIT_SECONDS, (label, span, len(submitted))
        return {"label": label, "host_pid": ready["host_pid"], "display_id": ready["display_id"],
                "uuid": ready["uuid"], "area": ready["area"], "frames": len(submitted), "submitting_s": round(span, 2)}


def kept(output, observer, program, stage):
    check = Kept(output, observer, program, stage)
    # A leased window presents nothing while the panel sleeps (WP9), and this check runs unattended.
    # The lead allowed one short wake at the start, only when the panel is asleep (a deviation from
    # WP11.2's "never wakes the display"): no hold and no other wake during the check.
    awake_at_start = panel_awake(observer)
    woke = None
    if not awake_at_start:
        subprocess.run(["/usr/bin/caffeinate", "-u", "-t", "3"], check=True)
        woke = {"time": time.time(), "command": "caffeinate -u -t 3"}
        try:
            wait(lambda: panel_awake(observer), "the panel's wake", seconds=10)
        except RuntimeError:
            raise SystemExit("kept: created nothing; the panel did not wake from one caffeinate -u -t 3")
    initial = screens(observer)
    screen_sharing = any(row["name"] == background_launch.SCREEN_SHARING_DISPLAY_NAME for row in initial)
    foreign = foreign_helpers()
    result = {"session": "screen_sharing" if screen_sharing else "local", "initial_screens": initial,
              "foreign_helpers": foreign, "queries": check.queries, "panel_awake_at_start": awake_at_start,
              "start_wake": woke}
    assert not foreign, ("virtual-display helpers from another checkout are running", foreign)
    try:
        before = admission(check.binary)
    except (Refused, Unhealthy) as refused:
        result.update(result="refused", reason=str(refused))
        (output / "result.json").write_text(json.dumps(result, indent=2) + "\n")
        raise SystemExit(f"kept: created nothing; {refused}")
    result["before"] = before
    check.queries.append({"before": "admission", "seconds": before["query_s"], "answered": True,
                          "time": before["query_time"]})
    records_before = record_counts(display_records())
    result["counts_before"] = records_before
    log = sockets.Log(output / "workspace.jsonl")
    try:
        with process([observer, "lifetime", 1], log.path):
            await_observer(log)
            # Part 1: one lease around a command that exits at once.
            check.query("part 1")
            ready, rows = check.quick(output / "part1", "part1")
            first = {key: ready[key] for key in ("host_pid", "display_id", "uuid", "area", "creations", "budget")}
            result["part1"] = {**first, "released": rows[-1]}
            host_pid, display_id = ready["host_pid"], ready["display_id"]
            # Part 2: no lease held for at least KEPT_IDLE seconds.
            idle_from = time.monotonic()
            while time.monotonic() - idle_from < KEPT_IDLE:
                time.sleep(5)
            check.query("part 2 check")
            status = background_launch.host_status()
            listed = [row for row in screens(observer) if row.get("shared")]
            children = host_children(host_pid)
            held = owned_assertions({host_pid, *children, *check.pids["helper"]})
            assert live_pid(host_pid) and status and status["host_pid"] == host_pid, status
            assert [row["id"] for row in listed] == [display_id], listed
            assert status["display_id"] == display_id and not any(a["state"] != "free" for a in status["areas"])
            assert not held, held
            result["part2"] = {"idle_s": round(time.monotonic() - idle_from, 1), "host_pid": host_pid,
                               "display_id": display_id, "host_children": sorted(children), "assertions": held}
            # Part 3: leases one after another, then one more than the run areas together.
            check.query("part 3")
            screen = listed and next(row for row in screens(observer) if row.get("shared"))
            sequential = []
            for index in range(KEPT_SEQUENTIAL):
                dest = output / "part3" / f"sequential-{index + 1:02}"
                sequential.append(check.window_run(dest, f"part3-sequential-{index + 1}", log, screen))
                if index % 4 == 3:
                    check.query(f"part 3 after {index + 1} leases")
            together = Shared.part3(check, log)
            for run in sequential:
                assert (run["host_pid"], run["display_id"], run["uuid"]) == \
                    (host_pid, display_id, first["uuid"]), (run, first)
            for lease in check.leases:
                assert (lease["host_pid"], lease["display_id"], lease["uuid"]) == \
                    (host_pid, display_id, first["uuid"]), (lease, first)
            check_no_activation(log, list(check.pids["game"]))
            result["part3"] = {"sequential": sequential, "together": together}
            # Part 4: the built-in panel sleeps with no lease held, and the display is kept.
            check.query("part 4")
            panel = [row for row in screens(observer) if row["builtin"]]
            if panel:
                # The check never wakes the panel here. Someone at the Mac, or another check's short wake,
                # can: an attempt woken from outside, as the power log names it, is recorded and repeated.
                attempts = []
                for _ in range(SLEEP_ATTEMPTS):
                    # Never sleep the panel under someone using the Mac: start once its input is idle.
                    idle_wait = time.monotonic()
                    while input_idle_seconds() < INPUT_IDLE:
                        assert time.monotonic() - idle_wait < INPUT_IDLE_WAIT, \
                            ("someone is using the Mac: no idle input for part 4", attempts)
                        time.sleep(5)
                    since = datetime.datetime.now().astimezone().replace(microsecond=0)
                    subprocess.run(["/usr/bin/pmset", "displaysleepnow"], check=True)
                    time.sleep(2)
                    samples = []
                    for _ in range(SLEEP_SAMPLES + 1):
                        samples.append({"time": time.time(), "awake": panel_awake(observer)})
                        time.sleep(1)
                    attempt = {"waited_for_idle_s": round(time.monotonic() - idle_wait, 1), "samples": samples}
                    attempts.append(attempt)
                    if not any(sample["awake"] for sample in samples):
                        break
                    attempt["outside_wakes"] = outside_wakes(since)
                    assert attempt["outside_wakes"], ("the panel woke with no outside cause", attempts)
                    time.sleep(2)
                assert not any(sample["awake"] for sample in samples), attempts
                status = background_launch.host_status()
                assert status and status["host_pid"] == host_pid and status["display_id"] == display_id, status
                assert display_id in background_launch.online_displays()
                result["part4"] = {"applicable": True, "samples": samples, "attempts": attempts, "host_pid": host_pid,
                                   "display_id": display_id}
            else:
                assert screen_sharing, "no built-in panel online outside Screen Sharing"
                result["part4"] = {"applicable": False, "reason": "Screen Sharing connected; no built-in panel online"}
    except Unhealthy as unhealthy:
        result.update(result="unhealthy_mac", reason=str(unhealthy))
        (output / "result.json").write_text(json.dumps(result, indent=2) + "\n")
        raise SystemExit(f"unhealthy Mac: {unhealthy}; see {output}")
    # After part 4.
    after_count = creation_count()
    allowed = 0 if before["host_running"] else 1
    assert after_count - before["creations"] <= allowed, (before["creations"], after_count, allowed)
    status = background_launch.host_status()
    assert status and status["host_pid"] == host_pid and status["display_id"] == display_id, status
    ours = set().union(*(pids for kind, pids in check.pids.items() if kind != "host"))
    assert not [pid for pid in ours if live_pid(pid)], {k: [p for p in v if live_pid(p)] for k, v in check.pids.items()}
    # Displays other than the shared display keep their IDs and arrangement, read from the window server
    # (the panel may be asleep, so the AppKit list is not asked to show it).
    def others(row):
        return {entry["id"]: entry["bounds"] for entry in row["display_bounds"] if entry["id"] != display_id}
    stacks = log.events("stack")
    awake_rows = [row for row in stacks if display_id in row["online"]]
    assert awake_rows, "no window-server sample with the shared display online"
    owner = others(awake_rows[0])
    for row in awake_rows:
        assert all(row_bounds == owner[key] for key, row_bounds in others(row).items() if key in owner), (row, owner)
        assert set(others(row)) <= set(owner) | set(row["online"]), (row, owner)
    records_after = record_counts(display_records())
    assert records_after["profiles"] == records_before["profiles"], (records_before, records_after)
    assert records_after["uuid_mapping_entries"] == records_before["uuid_mapping_entries"], (records_before, records_after)
    host = background_launch._host_module()
    end_reading = host.colorsync_reading()
    assert end_reading["value"] < host.READING_THRESHOLD, end_reading
    result.update(after={"creations": after_count, "host": {key: status.get(key) for key in
                                                            ("host_pid", "display_id", "uuid", "checkout", "commit")},
                         "reading": end_reading, "counts": records_after},
                  leases=check.leases, owner_displays=owner, pids={k: sorted(v) for k, v in check.pids.items()})
    return result




def panel_awake(observer):
    return json.loads(subprocess.check_output([observer, "console"], text=True))["awake"]


def wake_panel(observer):
    """A short wake, no hold (docs/CAPTURE.md): caffeinate -u, then cycle the display if that is not enough."""
    awake = lambda: json.loads(subprocess.check_output([observer, "console"], text=True))["awake"]
    subprocess.run(["/usr/bin/caffeinate", "-u", "-t", "3"], check=True)
    if not awake():
        subprocess.run(["/usr/bin/pmset", "displaysleepnow"], check=True)
        time.sleep(3)
        subprocess.run(["/usr/bin/caffeinate", "-u", "-t", "3"], check=True)
    wait(awake, "the panel's wake", seconds=10)


@contextmanager
def awake(observer, output):
    def is_awake():
        state = json.loads(subprocess.check_output([observer, "console"], text=True))
        return state["awake"]
    subprocess.run(["/usr/bin/caffeinate", "-u", "-t", "3"], check=True)
    try:
        wait(is_awake, "display wake", seconds=3)
    except RuntimeError:
        subprocess.run(["/usr/bin/pmset", "displaysleepnow"], check=True)
        time.sleep(3)
        subprocess.run(["/usr/bin/caffeinate", "-u", "-t", "3"], check=True)
        wait(is_awake, "display wake after cycle", seconds=5)
    with process(["/usr/bin/caffeinate", "-d", "-i"], output / "display-wake.log"):
        yield


COVERED_EVIDENCE = ROOT / ".evidence/PLATFORM-RUNTIME-MAC/WP18"
COVERED_SETTLE_S = 3.0
COVERED_INTERVAL_S = 22.0
# The two arm's games overlap: each is 320 points wide at 2x, 168 points apart.
COVERED_X = (32, 200)
# Window-server points from the main display's top-left: wider and taller than both games' windows.
COVER_RECT = "0,0,760,460"


def coverage(sample, number):
    """Share of the window `number` that windows above it in this window-server sample cover, on a 2-point grid."""
    windows = sample["windows"]
    index = next((i for i, row in enumerate(windows) if row.get("number") == number), None)
    if index is None:
        return None
    target = windows[index]["bounds"]
    above = [row["bounds"] for row in windows[:index] if row.get("alpha", 1) > 0]
    step = 2.0
    total = covered = 0
    y = target["Y"] + step / 2
    while y < target["Y"] + target["Height"]:
        x = target["X"] + step / 2
        while x < target["X"] + target["Width"]:
            total += 1
            if any(b["X"] <= x < b["X"] + b["Width"] and b["Y"] <= y < b["Y"] + b["Height"] for b in above):
                covered += 1
            x += step
        y += step
    return round(covered / total, 4) if total else None


def at(rows, t, key="unix"):
    """The latest row at or before t."""
    found = None
    for row in rows:
        if row[key] <= t:
            found = row
        else:
            break
    return found


def covered_game(dest, label, x, env, *, leased):
    """Start one game; a leased one goes through background_launch.py as every leased run does."""
    dest.mkdir(parents=True)
    (dest / "control").write_text("run\n")
    game = [dest.parents[2] / "match-proof", "window-host", dest / "game.jsonl", dest / "control", 1000000, x]
    env = dict(env, THRUM_WINDOW_REPORT=str(dest / "window.jsonl"), THRUM_PROFILE_OUTPUT=str(dest / "profile"),
               THRUM_REPORT="1")
    if leased:
        command = [sys.executable, ROOT / "scripts/background_launch.py", "--record", dest / "lease.json",
                   "--limit", "300", "--", *game]
    else:
        command = [*game]
        env = dict(env, THRUM_BACKGROUND="1")
    run = subprocess.Popen([str(arg) for arg in command], cwd=ROOT, env=env, stdout=(dest / "game.log").open("w"),
                           stderr=subprocess.STDOUT, start_new_session=True)
    return {"label": label, "dest": dest, "run": run, "journal": sockets.Log(dest / "window.jsonl"), "leased": leased}


def stop_game(game):
    pid = game.get("pid")
    if pid and live_pid(pid):
        os.kill(pid, signal.SIGTERM)
    try:
        game["run"].wait(timeout=30)
    except subprocess.TimeoutExpired:
        os.killpg(game["run"].pid, signal.SIGKILL)
        game["run"].wait(timeout=5)


def profile_rows(dest):
    path = dest / "profile/samples.jsonl"
    if not path.exists():
        return []
    # The game may be writing its last line; only whole lines are records.
    text = path.read_text()
    return [json.loads(line) for line in text[:text.rfind("\n") + 1].splitlines() if line]


def capture(observer, number, path):
    started = time.time()
    exit_code = subprocess.run(["/usr/sbin/screencapture", "-x", "-o", "-l", str(number), path]).returncode
    image = json.loads(subprocess.check_output([observer, "image", path], text=True)) if path.exists() \
        else {"produced": False}
    image.pop("event", None)
    return {**image, "t": round(started, 3), "exit": exit_code, "file": path.name}


def game_figures(game, screen, samples, t0, t1, offset, captures):
    """The figures of one game over [t0, t1] (unix seconds), from its window journal, profile sink and the observer."""
    window = game["window"]
    number = window["number"]
    rows = profile_rows(game["dest"])
    base = next((row for row in rows if row["unix"] >= t0), rows[-1] if rows else None)
    end = at(rows, t1) or base
    span = (t1 - base["unix"]) if end["unix"] < t1 - 1.0 else (end["unix"] - base["unix"])
    delta = lambda key: end[key] - base[key]
    elapsed_offset = base["unix"] - base["elapsed"]
    presents = [t + elapsed_offset for row in rows for t in row["presents"]]
    presents = [t for t in presents if t0 <= t <= t1]
    refresh = screen["refresh_hz"]
    intervals, share = covered_window.present_figures(presents, refresh)
    journal = [dict(row, unix=row["time"] + offset) for row in game["journal"].read()
               if row["event"] in ("game", "settled", "occlusion", "first_submission")]
    frames = {frame["submission"]: frame for row in rows if t0 <= row["unix"] <= t1 + 0.5 for frame in row["frames"]}
    gpu = [sum(ms for _, ms in frame["gpu"]) for frame in frames.values() if frame.get("gpu")]
    cpu = [frame["tick_us"] + frame["extract_us"] + frame["upload_us"] + frame["encode_us"] + frame["render_us"]
           for frame in frames.values()]
    occlusion, covers = [], []
    t = t0
    while t <= t1:
        state = at(journal, t)
        sample = at(samples, t)
        occlusion.append({"t": round(t - t0, 2), "visible": state["visible"] if state else None})
        covers.append({"t": round(t - t0, 2), "covered": coverage(sample, number) if sample else None})
        t += 0.5
    scale = screen["scale"]
    asked_pixels = [640, 360]
    return {
        "label": game["label"], "pid": window["pid"], "window_number": number,
        "display": {"id": screen["id"], "name": screen["name"], "builtin": screen["builtin"], "main": screen["main"]},
        "refresh_hz": refresh, "mode_refresh_hz": screen["mode_refresh_hz"],
        "occlusion_samples": occlusion, "coverage_samples": covers,
        "occluded_throughout": all(row["visible"] is False for row in occlusion),
        "wholly_covered_throughout": all(row["covered"] == 1.0 for row in covers),
        "min_coverage": min((row["covered"] for row in covers if row["covered"] is not None), default=None),
        "display_link_callbacks": delta("display_link_callbacks"), "drawable_acquisitions": delta("drawable_acquisitions"),
        "acquisitions_occluded": delta("acquisitions_occluded"), "acquisitions_timed_out": delta("acquisitions_timed_out"),
        "presented_frames": delta("present_calls"), "interval_s": round(span, 3),
        "callbacks_per_s": round(delta("display_link_callbacks") / span, 2),
        "presented_per_s": round(delta("present_calls") / span, 2),
        "present_interval_ms": intervals, "one_period_share": share,
        "surface": {"point_extent": end["points"], "pixel_extent": end["surface_extent"], "scale": end["scale"],
                    "asked_point_extent": [asked_pixels[0] / scale, asked_pixels[1] / scale],
                    "asked_pixel_extent": asked_pixels, "asked_scale": scale,
                    "window_frame_points": window["frame"][2:],
                    "window_pixel_size": [round(window["frame"][2] * scale), round(window["frame"][3] * scale)]},
        "captures": captures,
        "frame_cost": {"frames": len(frames),
                       "gpu_ms_median": round(statistics.median(gpu), 4) if gpu else None,
                       "cpu_us_median": round(statistics.median(cpu), 2) if cpu else None,
                       "gpu_ms_p95": covered_window.percentile(gpu, 0.95),
                       "cpu_us_p95": covered_window.percentile(cpu, 0.95)},
    }


def front(observer):
    row = json.loads(subprocess.check_output([observer, "front"], text=True))
    row.pop("event", None)
    return row


def covered_arm(name, dest, observer, ready_offset, log, built_in, shared_screens):
    """One arm: start its games (and cover), let them settle, measure an interval, capture twice, stop."""
    dest.mkdir(parents=True)
    before = front(observer)
    env = clean_env()
    cover = None
    games = []
    try:
        if name in ("covered", "two"):
            cover = subprocess.Popen([str(observer), "cover-rect", "1", COVER_RECT], stdout=(dest / "cover.jsonl").open("w"),
                                     stderr=subprocess.STDOUT, start_new_session=True)
            cover_log = sockets.Log(dest / "cover.jsonl")
            wait(lambda: cover_log.events("ready"), "the cover window")
        xs = COVERED_X if name == "two" else COVERED_X[:1]
        for index, x in enumerate(xs):
            game = covered_game(dest / f"game{index}", f"{name}-{index}", x, env, leased=name == "control")
            games.append(game)
            event = "first_submission" if name == "control" else "settled"
            row = wait(lambda: game["journal"].events(event), f"{name} game {index} {event}", seconds=120)[0]
            game["window"] = game["journal"].events("game")[0]
            game["pid"] = row["pid"]
        time.sleep(COVERED_SETTLE_S)
        screens_now = {row["id"]: row for row in screens(observer)}
        t0 = time.time()
        panel, load = [], []
        captures = {game["label"]: [] for game in games}
        shots = (t0 + 8.0, t0 + 10.0)
        while (now := time.time()) < t0 + COVERED_INTERVAL_S:
            load.append({"t": round(now - t0, 2), "load": [round(v, 2) for v in os.getloadavg()]})
            sample = at(log.events("stack"), now)
            panel.append({"t": round(now - t0, 2), "builtin_asleep": sample["builtin_asleep"] if sample else None})
            for shot, when in enumerate(shots):
                for game in games:
                    if now >= when and len(captures[game["label"]]) == shot:
                        captures[game["label"]].append(capture(observer, game["window"]["number"],
                                                               game["dest"] / f"capture-{shot + 1}.png"))
            time.sleep(0.25)
        t1 = time.time()
        time.sleep(0.6)  # let each sink write the interval's last record
        samples = log.events("stack")
        figures = [game_figures(game, screens_now[game["window"]["display"]], samples, t0, t1, ready_offset,
                                captures[game["label"]]) for game in games]
    finally:
        for game in games:
            stop_game(game)
        if cover and cover.poll() is None:
            cover.terminate()
            cover.wait(timeout=10)
    after = front(observer)
    activations = [row for row in log.events("activation")
                   if row["pid"] in {game.get("pid") for game in games} | ({cover.pid} if cover else set())]
    record = {"arm": name, "games": figures, "interval": [round(t0, 3), round(t1, 3)], "interval_s": round(t1 - t0, 3),
              "panel_samples": panel, "load_samples": load, "before": before, "after": after,
              "activations_of_measurement": activations,
              "lease": json.loads((dest / "game0/lease.json").read_text()) if name == "control" else None}
    (dest / "arm.json").write_text(json.dumps(record, indent=2) + "\n")
    return record


def covered(output, observer, program, stage):
    """WP18: one measurement of a game window behind the owner's windows against a leased one, up to three sets."""
    initial = screens(observer)
    if any(row["name"] == background_launch.SCREEN_SHARING_DISPLAY_NAME for row in initial):
        print("Screen Sharing is connected: there is no built-in screen to measure", file=sys.stderr)
        raise SystemExit(75)
    built_in = next(row for row in initial if row["builtin"])
    assert built_in["main"], ("the built-in screen must be the main screen", initial)
    shutil.copy2(program, output / "match-proof")
    woke = False
    if not panel_awake(observer):
        wake_panel(observer)
        woke = True
    log = sockets.Log(output / "workspace.jsonl")
    sets = []
    hold_s = int(len(covered_window.ARMS) * (COVERED_INTERVAL_S + COVERED_SETTLE_S + 25))
    with process([observer, "observe", 1], log.path):
        ready = await_observer(log)
        offset = ready["unix"] - ready["time"]
        for number in range(1, covered_window.MAX_SETS + 1):
            # A short hold for the length of one set: the built-in arms need the panel awake.
            with process(["/usr/bin/caffeinate", "-d", "-t", str(hold_s)], output / f"hold-{number}.log"):
                arms = [covered_arm(name, output / f"set{number}" / name, observer, offset, log, built_in, initial)
                        for name in covered_window.ARMS]
            judged = covered_window.judge_set(arms)
            sets.append({"set": number, "arms": arms, "void": judged["void"], "verdicts": judged["verdicts"],
                         "outcome": judged["outcome"]})
            if not judged["void"]:
                break
    return {"built_in_screen": built_in, "screens": initial, "panel_woken_at_start": woke, "sets": sets,
            "outcome": covered_window.decide(sets)}


POINTER_EVIDENCE = ROOT / ".evidence/PLATFORM-RUNTIME-MAC/WP19/pointer"
POINTER_PLACE_WAIT = 5 * 60
POINTER_RETURN_S = 1.0
POINTER_QUIET_S = 60
POINTER_CPU_S = 0.6
POINTER_FRAMES = 900


def _guard():
    import importlib.util
    spec = importlib.util.spec_from_file_location("pointer_guard", ROOT / "scripts/pointer_guard.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def cpu_seconds(pid):
    """A process's processor time (user and system), from ps, to the hundredth of a second."""
    text = subprocess.run(["/bin/ps", "-o", "time=", "-p", str(pid)], capture_output=True, encoding="utf-8",
                          errors="replace").stdout.strip()
    assert text, f"process {pid} is gone"
    seconds = 0.0
    for part in text.replace("-", ":").split(":"):
        seconds = seconds * 60 + float(part)
    return seconds


def warp(point):
    """Move the system pointer once (CGWarpMouseCursorPosition): the arm's one move and its move back."""
    import ctypes
    cg = ctypes.CDLL("/System/Library/Frameworks/CoreGraphics.framework/CoreGraphics")

    class Point(ctypes.Structure):
        _fields_ = [("x", ctypes.c_double), ("y", ctypes.c_double)]
    cg.CGWarpMouseCursorPosition.argtypes = [Point]
    cg.CGWarpMouseCursorPosition.restype = ctypes.c_int32
    assert cg.CGWarpMouseCursorPosition(Point(*point)) == 0
    cg.CGAssociateMouseAndMouseCursorPosition(True)


def pointer_placed(guard, started, output):
    """Part 1: the shared display at one corner, or placed as the guard's recorded refusal says, within five
    minutes of the arm's start. The arm holds no lease while it waits."""
    samples = []
    while True:
        report = guard.report()
        samples.append({"t": round(time.time() - started, 1), **{key: report.get(key) for key in
                        ("running", "pid", "placement", "refusal", "waiting_for")}})
        placement = report.get("placement") or {}
        refusal = report.get("refusal")
        if report["running"] and placement.get("touch") == "corner":
            return report, samples, "corner"
        if report["running"] and refusal and refusal.get("got") == placement.get("shared", [None])[:2]:
            return report, samples, "refused"
        if time.time() - started > POINTER_PLACE_WAIT:
            (output / "placement-samples.json").write_text(json.dumps(samples, indent=1) + "\n")
            raise AssertionError(f"{background_launch._host_module().SHARED_NAME} stayed busy or unplaced for "
                                 f"{POINTER_PLACE_WAIT} s: run windows of processes {report.get('waiting_for')} "
                                 f"were on it; placement {placement}; refusal {refusal}")
        time.sleep(2)


POINTER_REPLACE_S = 15.0


def shared_busy(guard, system):
    """The shared display and the run windows on it, read by this process, which never configures a display."""
    shared, owners, main = guard.split(system.displays())
    busy = [row for row in system.windows()
            if guard.contact(row["rect"], shared["rect"])[0] == "overlap" and guard.run_window(row, system.environment)]
    return shared, owners, main, busy


def pointer_reconfigured(guard, guard_pid, output):
    """Part 1 after the guard's own placements: another process moves the shared display to an edge of the main
    display, along its right edge and then its bottom edge, and each time the guard places it at a corner again.
    Inside an ordinary lease, because a sleeping panel refuses a configuration, and only while no run's window is on
    the shared display, because a run compares its windows with its area."""
    record = output / "reconfigure-lease.json"
    log = (output / "reconfigure-lease.log").open("w")
    lease = subprocess.Popen([sys.executable, ROOT / "scripts/background_launch.py", "--record", record, "--limit",
                              "150", "--", "/bin/sleep", "120"], cwd=ROOT, env=clean_env(), stdin=subprocess.DEVNULL,
                             stdout=log, stderr=log, start_new_session=True)
    rows = []
    try:
        wait(lambda: record.exists() and record.stat().st_size, "the reconfiguration lease",
             seconds=background_launch.AREA_WAIT + 90)
        system = guard.Quartz()
        for side in ("right", "bottom"):
            deadline = time.time() + POINTER_PLACE_WAIT
            while True:
                shared, owners, main, busy = shared_busy(guard, system)
                if not busy:
                    break
                assert time.time() < deadline, ("run windows stayed on the shared display", busy)
                time.sleep(2)
            ox, oy, ow, oh = owners[main]["rect"]
            edge = (ox + ow, oy) if side == "right" else (ox, oy + oh)
            moved_at = time.time()
            error = guard.place_in_child(guard.state_directory(), shared["id"], edge)
            seen = next(row for row in system.displays() if row["shared"])["rect"]
            assert error == 0, (side, edge, "the configuration returned", error)

            def placed_again():
                report = guard.report()
                last = (report.get("placed") or [None])[-1]
                placement = report.get("placement") or {}
                return last and last["time"] >= moved_at and placement.get("touch") == "corner" and report
            report = wait(placed_again, f"the guard placing the display again from the {side} edge",
                          seconds=POINTER_REPLACE_S)
            assert report["pid"] == guard_pid, ("another guard placed it", report["pid"], guard_pid)
            rows.append({"side": side, "moved_to": list(edge), "error": error, "read_after_move": seen,
                         "touch_after_move": guard.arrangement(seen, [row["rect"] for row in owners])["touch"],
                         "placed": report["placed"][-1],
                         "placed_after_s": round(report["placed"][-1]["time"] - moved_at, 2),
                         "placement": report["placement"]})
    finally:
        lease.terminate()
        lease.wait(timeout=30)
        log.close()
    return rows


def pointer(output, observer, program, stage):
    """WP19.2: the pointer guard on the live Mac, on whichever display host runs. Stops no host; starts one only
    through an ordinary lease; moves the owner's pointer once to a leased game window and puts it back."""
    started = time.time()
    guard = _guard()
    host_at_start = background_launch.host_status() is not None
    creations_before = creation_count()
    initial = screens(observer)
    before = front(observer)
    # The first lease: an ordinary one, which starts the guard when none runs.
    first = subprocess.run([sys.executable, ROOT / "scripts/background_launch.py", "--record", output / "first-lease.json",
                            "--limit", "60", "--", "/usr/bin/true"], cwd=ROOT, env=clean_env(), capture_output=True,
                           text=True, timeout=background_launch.AREA_WAIT + 60)
    (output / "first-lease.log").write_text(first.stderr)
    assert first.returncode == 0, first.stderr
    assert "pointer_guard_failed" not in first.stderr, first.stderr
    running = wait(lambda: guard.lock_owner(guard.state_directory())[0] and guard.lock_owner(guard.state_directory()),
                   "the pointer guard after the first lease", seconds=10)
    guard_pid = running[1]
    status = guard.report()
    assert status.get("version", 1) >= guard.VERSION, ("a guard from older code is running", status)
    report, samples, how = pointer_placed(guard, started, output)
    (output / "placement-samples.json").write_text(json.dumps(samples, indent=1) + "\n")
    placed = {"how": how, "seconds_after_start": round(time.time() - started, 1), "report": report}
    if how == "corner":
        placed["after_reconfiguration"] = pointer_reconfigured(guard, guard_pid, output)

    # Part 2 and 3: one ordinary game in a leased run area; the pointer moved once to its centre.
    shutil.copy2(program, output / "match-proof")
    # THRUM_FRAMES ends the game by itself, as the native arm's games end, a few seconds after the move.
    game = covered_game(output / "game" / "a" / "b", "pointer", 32, clean_env(THRUM_FRAMES=str(POINTER_FRAMES)),
                        leased=True)
    try:
        row = wait(lambda: game["journal"].events("first_submission"), "the game's first submission", seconds=120)[0]
        window = game["journal"].events("game")[0]
        game["pid"] = row["pid"]
        time.sleep(1.0)
        now_screens = screens(observer)
        main = next(row for row in now_screens if row["main"])
        shared_screen = next(row for row in now_screens if row["id"] == window["display"])
        assert shared_screen["shared"], ("the game is not on the shared display", window, now_screens)
        fx, fy, fw, fh = window["frame"]
        centre = (fx + fw / 2, main["frame"][1] + main["frame"][3] - (fy + fh / 2))
        watch_log = output / "pointer-watch.jsonl"
        with process([observer, "pointer-watch", 4, guard_pid], watch_log):
            watch = sockets.Log(watch_log)
            wait(lambda: watch.events("ready"), "the pointer observer")
            time.sleep(1.0)
            origin = watch.events("pointer")[-1]
            if before["front_app"] == "com.apple.loginwindow":
                # The panel slept at the start (loginwindow is frontmost then) and the game's lease woke it, so
                # the owner's frontmost application and key window are the ones in front just before the move.
                before = front(observer)
            moved_at = time.time()
            warp(centre)
            shared_id = shared_screen["id"]

            def returned():
                rows = [row for row in watch.events("pointer") if row["unix"] >= moved_at]
                seen = next((i for i, row in enumerate(rows) if row["display"] == shared_id), None)
                return seen is not None and next((row for row in rows[seen:] if row["display"] not in (0, shared_id)),
                                                 None)
            # Put the pointer back as soon as the observer sees it returned, so an owner using the mouse loses
            # it for as short a time as the guard allows.
            try:
                back = wait(returned, "the pointer back on an owner's display", seconds=3)
            finally:
                put_back_at = time.time()
                warp((origin["x"], origin["y"]))
            time.sleep(1.0)
        exit_code = game["run"].wait(timeout=180)
    finally:
        if game["run"].poll() is None:
            stop_game(game)
    rows = watch.events("pointer")
    after = [row for row in rows if moved_at <= row["unix"] < put_back_at]
    on_shared = [row for row in after if row["display"] == shared_id]
    returned_s = back["unix"] - moved_at
    assert on_shared, ("the observer never saw the pointer on the shared display", after[:40])
    assert returned_s <= POINTER_RETURN_S, (returned_s, after[:40])
    final = next(row for row in rows if row["unix"] > put_back_at + 0.02)
    # A warp lands on a whole point, so the pointer is back where it was when it is within one point of it.
    assert abs(final["x"] - origin["x"]) < 1 and abs(final["y"] - origin["y"]) < 1, (origin, final)
    assert all(row["owner_windows"] == 0 for row in rows), "the pointer guard owns a window"
    presents = [t + (r["unix"] - r["elapsed"]) for r in profile_rows(game["dest"]) for t in r["presents"]]
    buckets = [sum(moved_at - 2.5 + 0.5 * i <= t < moved_at - 2.0 + 0.5 * i for t in presents) for i in range(10)]
    assert all(buckets), ("the game stopped submitting around the move", buckets)
    assert exit_code == 0, (exit_code, (game["dest"] / "game.log").read_text()[-2000:])
    after_front = front(observer)
    same_front = {key: before[key] for key in ("front", "front_app", "front_window")} == \
        {key: after_front[key] for key in ("front", "front_app", "front_window")}
    assert same_front, (before, after_front)

    # Part 5: one quiet minute, in which the arm moves nothing.
    cpu0 = cpu_seconds(guard_pid)
    time.sleep(POINTER_QUIET_S)
    cpu = round(cpu_seconds(guard_pid) - cpu0, 2)
    assertions = owned_assertions([guard_pid])
    assert cpu < POINTER_CPU_S, cpu
    assert not assertions, assertions
    creations_after = creation_count()
    rose = creations_after - creations_before
    assert rose <= (0 if host_at_start else 1), (creations_before, creations_after, host_at_start)
    return {"screens": initial, "screen_sharing": any(row["name"] == background_launch.SCREEN_SHARING_DISPLAY_NAME
                                                      for row in initial),
            "guard_pid": guard_pid, "placement": placed, "game": {"window": window, "lease": json.loads(
                (game["dest"] / "lease.json").read_text()), "exit": exit_code, "presents_per_half_second": buckets},
            "pointer": {"origin": origin, "moved_to": centre, "moved_at": moved_at, "seen_on_shared": len(on_shared),
                        "back": back, "returned_s": round(returned_s, 3), "put_back_at": put_back_at, "final": final},
            "front_before": before, "front_after": after_front, "guard_cpu_s_per_minute": cpu,
            "guard_assertions": assertions, "creations": [creations_before, creations_after],
            "host_running_at_start": host_at_start, "guard_report_after": guard.report()}


SLEEPER_EVIDENCE = ROOT / ".evidence/PLATFORM-RUNTIME-MAC/WP20/sleeper"
SLEEPER_FREE_WAIT = 10 * 60
SLEEPER_LATE_S = 15.0
SLEEPER_CPU_S = 0.6
SLEEPER_SAMPLE_S = 0.5
SHIELD = "com.apple.loginwindow"


def _sleeper():
    import importlib.util
    spec = importlib.util.spec_from_file_location("display_sleeper", ROOT / "scripts/display_sleeper.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def hid_idle_ioreg():
    """IOHIDSystem's HIDIdleTime, the second witness of the owner's input."""
    return round(input_idle_seconds(), 2)


def sleeper_log(sleeper, since):
    path = sleeper.paths(sleeper.state_directory())["log"]
    rows = [json.loads(line) for line in path.read_text().splitlines() if line.strip()] if path.exists() else []
    return [row for row in rows if row["time"] >= since]


def sleeper_reading(live):
    """One sample of what the sleeper reads, taken by the arm itself."""
    row = {"unix": round(time.time(), 3), **live.panel(), **live.holds(), "owner_idle_s": round(live.owner_idle(), 2)}
    row["held"] = row["prevented"] or row["user_active"]
    row["lit"] = bool(row["online"] and not row["asleep"])
    return row


def pmset_custom():
    return subprocess.run(["/usr/bin/pmset", "-g", "custom"], capture_output=True, encoding="utf-8", errors="replace",
                          check=True).stdout


def wake_once_in_lease(live, output):
    """Part 3: a short wake of the sleeping panel inside the arm's lease, with the owner's-input readings taken
    on each side of it. No hold, no sleep call: if one wake does not light the panel, a second short wake."""
    before = {"unix": time.time(), "cg_hid_idle_s": round(live.owner_idle(), 2), "ioreg_hid_idle_s": hid_idle_ioreg()}
    wakes = 0
    for _ in range(2):
        subprocess.run(["/usr/bin/caffeinate", "-u", "-t", "3"], check=True)
        wakes += 1
        try:
            wait(lambda: live.panel()["asleep"] is False, "the panel's wake", seconds=10)
            break
        except RuntimeError:
            continue
    after = {"unix": time.time(), "cg_hid_idle_s": round(live.owner_idle(), 2), "ioreg_hid_idle_s": hid_idle_ioreg()}
    elapsed = after["unix"] - before["unix"]
    # A reading the wake did not move went on counting: it reads at least its earlier value plus most of the time.
    moved = {key: after[key] < before[key] + elapsed - 1.0 for key in ("cg_hid_idle_s", "ioreg_hid_idle_s")}
    row = {"before": before, "after": after, "elapsed_s": round(elapsed, 2), "wakes": wakes,
           "lit": live.panel()["asleep"] is False, "moved": moved,
           "sleeper_reads": "CGEventSourceSecondsSinceLastEventType(HIDSystemState, any input)",
           "sleeper_reading_moved": moved["cg_hid_idle_s"]}
    (output / "wake-readings.json").write_text(json.dumps(row, indent=1) + "\n")
    return row


def after_lease(live, sleeper, margin, away, ended, output):
    """Parts 3 and 4, after the arm's lease ends. Holding no lease, wait up to ten minutes for the first time
    nothing holds the display for the margin. Returns the case met: "slept", "owner_here" or "busy"."""
    samples = []
    free_since = None
    deadline = time.time() + SLEEPER_FREE_WAIT
    outcome = None
    while time.time() < deadline:
        row = sleeper_reading(live)
        samples.append(row)
        here = row["owner_idle_s"] < away
        if not row["online"]:
            outcome = {"case": "no_panel"}
            break
        if row["lit"] and not row["held"]:
            free_since = free_since or row["unix"]
        elif row["lit"] or row["held"]:
            free_since = None
        if here:
            # The owner at the Mac: the panel stays lit for twice the margin from the lease's end, and no sleep.
            if row["unix"] - ended >= 2 * margin:
                outcome = {"case": "owner_here"}
                break
            if not row["lit"]:
                outcome = {"case": "owner_here", "failure": "the panel slept under the owner"}
                break
        elif not row["lit"]:
            slept = [entry for entry in sleeper_log(sleeper, ended) if entry["event"] == "sleep"]
            outcome = {"case": "slept", "free_since": free_since, "asleep_seen": row["unix"], "sleeps": slept}
            break
        elif free_since is not None and row["unix"] - free_since > margin + SLEEPER_LATE_S:
            outcome = {"case": "late", "free_since": free_since,
                       "failure": f"the panel was still lit {margin + SLEEPER_LATE_S:g} s after nothing held it"}
            break
        time.sleep(SLEEPER_SAMPLE_S)
    (output / "after-lease-samples.json").write_text(json.dumps(samples, indent=1) + "\n")
    if outcome is None:
        outcome = {"case": "busy", "waited_s": SLEEPER_FREE_WAIT}
    outcome["samples"] = len(samples)
    return outcome, samples


def sleeper_arm(output, observer, program, stage):
    """WP20.3: the display sleeper on the live Mac. Stops no host and no other run; starts a host only through an
    ordinary lease; makes no sleep call of its own; passes in whichever state it finds the Mac and records which."""
    started = time.time()
    sleeper = _sleeper()
    live = sleeper.Live()
    host_at_start = background_launch.host_status() is not None
    creations_before = creation_count()
    custom_before = pmset_custom()
    initial = screens(observer)
    before = front(observer)
    screen_sharing = live.screen_sharing() or any(row["name"] == background_launch.SCREEN_SHARING_DISPLAY_NAME
                                                  for row in initial)
    # Part 1: an ordinary first lease starts the sleeper when none runs.
    first = subprocess.run([sys.executable, ROOT / "scripts/background_launch.py", "--record", output / "first-lease.json",
                            "--limit", "60", "--", "/usr/bin/true"], cwd=ROOT, env=clean_env(), capture_output=True,
                           text=True, timeout=background_launch.AREA_WAIT + 60)
    (output / "first-lease.log").write_text(first.stderr)
    assert first.returncode == 0, first.stderr
    assert "display_sleeper_failed" not in first.stderr, first.stderr
    state = sleeper.state_directory()
    _, sleeper_pid = wait(lambda: sleeper.lock_owner(state)[0] and sleeper.lock_owner(state),
                          "the display sleeper after the first lease", seconds=10)
    status = subprocess.run([sys.executable, ROOT / "scripts/display_host.py", "status"], cwd=ROOT, env=clean_env(),
                            capture_output=True, text=True, timeout=60)
    (output / "status-after-first-lease.json").write_text(status.stdout)
    shown = json.loads(status.stdout)["display_sleeper"]
    assert shown["running"] and shown["pid"] == sleeper_pid, shown
    assertions = owned_assertions([sleeper_pid])
    assert not assertions, assertions
    wait(lambda: sleeper.paths(state)["status"].exists() and
         json.loads(sleeper.paths(state)["status"].read_text()).get("owner_away_s") is not None,
         "the sleeper's first full pass", seconds=30)
    recorded = json.loads(sleeper.paths(state)["status"].read_text())
    margin = float(recorded["settings"]["margin_s"])
    away = float(recorded["owner_away_s"])
    part1 = {"sleeper_pid": sleeper_pid, "status": shown, "assertions": assertions, "margin_s": margin,
             "owner_away_s": away, "display_sleep_s": live.display_sleep()}

    # Part 2 and 6: the arm's own lease, live for at least twice the margin and one minute.
    at_start = sleeper_reading(live)
    owner_away = at_start["owner_idle_s"] >= away
    applicable = not screen_sharing and at_start["online"]
    hold_s = max(2 * margin, 60.0) + 15
    record = output / "arm-lease.json"
    lease_log = output / "arm-lease.log"
    with lease_log.open("w") as stream:
        lease = subprocess.Popen([sys.executable, ROOT / "scripts/background_launch.py", "--record", record,
                                  "--limit", str(int(hold_s + 120)), "--", sys.executable, "-c",
                                  f"import time; time.sleep({hold_s})"], cwd=ROOT, env=clean_env(), stdout=stream,
                                 stderr=stream)
    try:
        wait(record.exists, "the arm's lease", seconds=background_launch.AREA_WAIT + 30)
        leased_at = time.time()
        wake = None
        if applicable and owner_away and live.panel()["asleep"]:
            wake = wake_once_in_lease(live, output)
            # The owner's front app and window, which loginwindow's shield covered while the panel slept.
            wake["front_after_wake"] = front(observer)
        samples = []
        cpu0 = cpu_seconds(sleeper_pid)
        cpu_from = time.time()
        cpu = None
        while lease.poll() is None:
            samples.append(sleeper_reading(live))
            if cpu is None and time.time() - cpu_from >= 60:
                cpu = round(cpu_seconds(sleeper_pid) - cpu0, 2)
                cpu_window = round(time.time() - cpu_from, 1)
            time.sleep(SLEEPER_SAMPLE_S)
        lease_rc = lease.wait()
    finally:
        if lease.poll() is None:
            lease.terminate()
            lease.wait(timeout=60)
    ended = time.time()
    front_at_lease_end = front(observer)
    assert lease_rc == 0, (lease_rc, lease_log.read_text()[-2000:])
    (output / "lease-samples.json").write_text(json.dumps(samples, indent=1) + "\n")
    in_lease = [row for row in samples if row["unix"] >= (wake["after"]["unix"] if wake else leased_at)]
    lit_s = in_lease[-1]["unix"] - in_lease[0]["unix"] if in_lease else 0
    asleep_in_lease = [row for row in in_lease if not row["lit"]]
    slept_in_lease = [row for row in sleeper_log(sleeper, leased_at) if row["event"] == "sleep" and row["time"] <= ended]
    if applicable:
        assert lit_s >= 2 * margin, (lit_s, margin)
        assert not asleep_in_lease, asleep_in_lease[:5]
    assert not slept_in_lease, slept_in_lease
    assert cpu is not None and cpu < SLEEPER_CPU_S, cpu
    part2 = {"leased_at": leased_at, "ended": ended, "lit_s": round(lit_s, 1), "asleep_samples": len(asleep_in_lease),
             "sleeps": slept_in_lease, "samples": len(samples), "lease": json.loads(record.read_text())}
    part6 = {"cpu_s": cpu, "window_s": cpu_window}

    # Parts 3 and 4, by the state the arm found; 5 when Screen Sharing is connected.
    if not applicable:
        reason = "Screen Sharing connected" if screen_sharing else "no built-in panel online"
        part3 = part4 = {"applicable": False, "reason": reason}
        state_found = "screen_sharing" if screen_sharing else "no_panel"
    else:
        outcome, after = after_lease(live, sleeper, margin, away, ended, output)
        assert "failure" not in outcome, outcome
        state_found = outcome["case"]
        if outcome["case"] == "slept":
            assert outcome["free_since"] is not None, outcome
            sleep_rows = outcome["sleeps"]
            assert len(sleep_rows) == 1, ("the sleeper's log has that sleep", sleep_rows)
            late = sleep_rows[0]["time"] - (outcome["free_since"] + margin)
            assert -SLEEPER_SAMPLE_S - 1 <= late <= SLEEPER_LATE_S, (late, outcome)
            assert outcome["asleep_seen"] - (outcome["free_since"] + margin) <= SLEEPER_LATE_S, outcome
            away_throughout = all(row["owner_idle_s"] >= away for row in after)
            assert away_throughout, "the owner's input came while the arm waited"
            part3 = {"applicable": True, "case": "slept", "free_since": outcome["free_since"],
                     "sleep": sleep_rows[0], "asleep_seen": outcome["asleep_seen"],
                     "seconds_after_margin_end": round(late, 2), "owner_away_throughout": away_throughout,
                     "owner_idle_s_at_sleep": sleep_rows[0]["owner_idle_s"], "wake_in_lease": wake}
            part4 = {"applicable": False, "reason": "the owner was away"}
        elif outcome["case"] == "owner_here":
            slept = [row for row in sleeper_log(sleeper, ended) if row["event"] == "sleep"]
            assert not slept, slept
            assert all(row["lit"] for row in after), "the panel slept under the owner"
            part3 = {"applicable": False, "reason": "the owner was at the Mac"}
            part4 = {"applicable": True, "case": "lit", "lit_for_s": round(after[-1]["unix"] - ended, 1),
                     "sleeps": slept}
        else:
            part3 = {"applicable": True, "case": "busy", **outcome}
            part4 = {"applicable": False, "reason": "the owner was away"}
    # Part 7: nothing the arm leaves behind.
    custom_after = pmset_custom()
    assert custom_after == custom_before, (custom_before, custom_after)
    # While the panel sleeps, loginwindow's shield is frontmost (as under macOS's own display sleep; the screen lock
    # is off), so the owner's front app and window are compared while the panel is lit: at the start, or after the
    # arm's wake when the panel slept at the start, against the lease's end, and at the arm's end when it is lit.
    keys = ("front", "front_app", "front_window")
    reference = wake["front_after_wake"] if wake and before["front_app"] == SHIELD else before
    after_front = front(observer)
    panel_end = live.panel()
    assert {key: reference[key] for key in keys} == {key: front_at_lease_end[key] for key in keys}, \
        (reference, front_at_lease_end)
    shielded = after_front["front_app"] == SHIELD and panel_end["asleep"]
    if not shielded:
        assert {key: reference[key] for key in keys} == {key: after_front[key] for key in keys}, \
            (reference, after_front)
    creations_after = creation_count()
    rose = creations_after - creations_before
    assert rose <= (0 if host_at_start else 1), (creations_before, creations_after, host_at_start)
    return {"state_found": state_found, "screens": initial, "screen_sharing": screen_sharing,
            "owner_away_at_start": owner_away, "at_start": at_start, "part1": part1, "part2": part2, "part3": part3,
            "part4": part4, "part6": part6,
            "part7": {"pmset_custom_same": True, "front_before": before, "front_compared": reference,
                      "front_at_lease_end": front_at_lease_end, "front_after": after_front,
                      "front_after_is_display_sleep_shield": shielded, "panel_at_end": panel_end,
                      "creations": [creations_before, creations_after], "host_running_at_start": host_at_start},
            "sleeper_report_after": sleeper.report(), "sleep_calls_by_arm": 0,
            "duration_s": round(time.time() - started, 1)}


GATHER_EVIDENCE = ROOT / ".evidence/PLATFORM-RUNTIME-MAC/WP21/gather"
GATHER_APART_S = 3.0
GATHER_TOGETHER_S = 2.0
GATHER_LATE_S = 15.0
# The leased command of the gather arm: it records the built-in panel's state as it starts.
PANEL_AT_START = """
import importlib.util, json, sys, time
spec = importlib.util.spec_from_file_location('display_sleeper', sys.argv[1])
sleeper = importlib.util.module_from_spec(spec)
spec.loader.exec_module(sleeper)
t = time.time()
row = {'t': t, **sleeper.Live().panel()}
open(sys.argv[2], 'w').write(json.dumps(row))
"""


POWER_LINE = re.compile(r"^(\d{4}-\d\d-\d\d \d\d:\d\d:\d\d [+-]\d{4}) (\S+)\s+(.*)$")
POWER_ASSERTION = re.compile(r"PID \d+\(.*?\) (\w+) (\w+) \"(.*?)\"")


def power_events():
    """The display notices and Thrum's own assertions in the Mac's power log, oldest first."""
    text = subprocess.run(["/usr/bin/pmset", "-g", "log"], capture_output=True, encoding="utf-8", errors="replace",
                          timeout=120).stdout
    events = []
    for line in text.splitlines():
        if not (match := POWER_LINE.match(line)):
            continue
        try:
            t = datetime.datetime.strptime(match[1], "%Y-%m-%d %H:%M:%S %z").timestamp()
        except ValueError:
            continue
        if "Display is turned on" in match[3]:
            events.append({"t": t, "kind": "on"})
        elif (found := POWER_ASSERTION.search(match[3])) and found[3].startswith("Thrum "):
            events.append({"t": t, "kind": "assertion", "action": found[1], "type": found[2], "name": found[3]})
    return events


def wake_declarations(events, start, end):
    """User-activity declarations under Thrum's lease wake name created in [start, end] of the power log."""
    return [row for row in events if row["kind"] == "assertion" and row.get("type") == "UserIsActive"
            and row.get("action") == "Created" and row.get("name") == "Thrum lease wake" and start <= row["t"] <= end]


def turned_on(events, start, end):
    return [row for row in events if row["kind"] == "on" and start <= row["t"] <= end]


def panel_lease(output, name, limit=120):
    """Start a lease around a command that records the panel's state as it starts. Returns (process, asked)."""
    asked = time.time()
    log = (output / f"{name}.log").open("w")
    proc = subprocess.Popen([sys.executable, ROOT / "scripts/background_launch.py", "--record", output / f"{name}-lease.json",
                             "--limit", str(limit), "--", sys.executable, "-I", "-c", PANEL_AT_START,
                             str(ROOT / "scripts/display_sleeper.py"), str(output / f"{name}-panel.json")],
                            cwd=ROOT, env=clean_env(), stdout=log, stderr=log)
    return proc, asked


def finished_lease(output, name, proc, timeout):
    rc = proc.wait(timeout=timeout)
    text = (output / f"{name}.log").read_text()
    assert rc == 0, (name, rc, text[-2000:])
    ready = ready_row(text.splitlines())
    panel = json.loads((output / f"{name}-panel.json").read_text())
    return {"ready": ready, "panel_at_start": panel, "exit": rc}


def lit_lease(output, name, gather_s):
    """Part 1: a lease that finds the panel lit starts with no wake and no wait."""
    start = time.time()
    proc, asked = panel_lease(output, name)
    row = finished_lease(output, name, proc, background_launch.AREA_WAIT + 120)
    end = time.time()
    found = row["ready"]["panel"]
    assert found["panel"] in ("lit", "screen_sharing"), found
    assert row["ready"]["waited_s"] == 0.0 and found["woke"] is False, found
    assert row["panel_at_start"]["asleep"] is False, row["panel_at_start"]
    started = row["panel_at_start"]["t"] - asked
    assert started < gather_s / 2, ("the lease waited", started)
    events = power_events()
    declared = wake_declarations(events, start - 1, end + 1)
    assert not declared, declared
    return {**row, "asked": asked, "ended": end, "seconds_to_start": round(started, 2), "thrum_declarations": declared}


def wait_for_sleep(live, away):
    """Holding no lease, wait up to ten minutes for the display sleeper to put the panel to sleep."""
    deadline = time.time() + SLEEPER_FREE_WAIT
    samples = 0
    while time.time() < deadline:
        row = sleeper_reading(live)
        samples += 1
        if not row["online"]:
            return {"case": "no_panel", "samples": samples}
        if row["owner_idle_s"] < away:
            return {"case": "owner_here", "samples": samples, "owner_idle_s": row["owner_idle_s"]}
        if not row["lit"]:
            return {"case": "asleep", "asleep_seen": row["unix"], "samples": samples}
        time.sleep(SLEEPER_SAMPLE_S)
    return {"case": "busy", "waited_s": SLEEPER_FREE_WAIT, "samples": samples}


def gathered_leases(output, gather_s):
    """Part 2: two leases three seconds apart, asked while the panel sleeps, start together on one wake."""
    first, first_asked = panel_lease(output, "first")
    time.sleep(GATHER_APART_S)
    second, second_asked = panel_lease(output, "second")
    timeout = gather_s + background_launch.AREA_WAIT + 120
    one = finished_lease(output, "first", first, timeout)
    two = finished_lease(output, "second", second, timeout)
    starts = [one["panel_at_start"]["t"], two["panel_at_start"]["t"]]
    assert abs(starts[0] - starts[1]) <= GATHER_TOGETHER_S, starts
    assert max(starts) - first_asked <= gather_s + GATHER_LATE_S, (starts, first_asked)
    assert one["panel_at_start"]["asleep"] is False and two["panel_at_start"]["asleep"] is False, \
        (one["panel_at_start"], two["panel_at_start"])
    found = [one["ready"]["panel"], two["ready"]["panel"]]
    woke = sum(bool(row.get("woke")) for row in found)
    assert woke <= 1, found
    events = power_events()
    window = (first_asked - 1, min(starts) + 1)
    on = turned_on(events, *window)
    declared = wake_declarations(events, *window)
    assert len(on) == 1, ("the display turned on once", on)
    # When neither lease woke the panel, another run lit it first: at most that run's own declaration shows.
    assert len(declared) == woke if woke else len(declared) <= 1, \
        ("one declaration under Thrum's name when a lease woke the panel", declared, found)
    return {"lit_by_another_run": not woke, "first": one, "second": two, "asked": [first_asked, second_asked],
            "seconds_apart_asked": round(second_asked - first_asked, 2),
            "starts": starts, "seconds_apart_started": round(abs(starts[0] - starts[1]), 3),
            "first_start_after_first_asked_s": round(min(starts) - first_asked, 2), "gather_s": gather_s,
            "woken_by_a_lease": woke == 1, "display_turned_on": on, "thrum_declarations": declared}


def gather_arm(output, observer):
    """WP21.2: on the live Mac, a lease wakes a sleeping panel itself and leases that find it asleep start together.
    Stops no host and no other run; makes no sleep call of its own; passes in whichever state it finds and records
    which."""
    started = time.time()
    sleeper = _sleeper()
    live = sleeper.Live()
    host_at_start = background_launch.host_status() is not None
    creations_before = creation_count()
    before = front(observer)
    at_start = sleeper_reading(live)
    screen_sharing = live.screen_sharing() or any(row["name"] == background_launch.SCREEN_SHARING_DISPLAY_NAME
                                                  for row in screens(observer))
    values = sleeper.settings(sleeper.state_directory())
    gather_s = float(values["gather_s"] or 0)
    away = float(values["owner_away_s"] or live.display_sleep() or 0)
    lit_at_start = at_start["lit"]
    result = {"at_start": at_start, "lit_at_start": lit_at_start, "screen_sharing": screen_sharing,
              "gather_s": gather_s, "owner_away_s": away, "host_running_at_start": host_at_start}
    part1 = lit_lease(output / "part1", "lit", gather_s) if lit_at_start or screen_sharing else None
    front_lit = before if lit_at_start else None
    if screen_sharing:
        result["part2"] = {"applicable": False, "reason": "Screen Sharing connected"}
        result["part3"] = {"applicable": True, **part1}
        state_found = "screen_sharing"
    elif not at_start["online"]:
        result["part2"] = {"applicable": False, "reason": "no built-in panel online"}
        state_found = "no_panel"
    else:
        waited = wait_for_sleep(live, away) if away else {"case": "owner_here", "reason": "display sleep is never"}
        result["wait_for_sleep"] = waited
        if waited["case"] == "asleep":
            result["part2"] = {"applicable": True, **gathered_leases(output / "part2", gather_s)}
            state_found = "gathered"
            front_lit = front_lit or front(observer)
            if part1 is None:
                # The panel was asleep when the arm started: part 1 runs now, against the panel the leases lit.
                part1 = {**lit_lease(output / "part1", "lit", gather_s), "when": "after part 2"}
        else:
            state_found = waited["case"]
            result["part2"] = {"applicable": False, "reason": waited["case"]}
        result["part3"] = {"applicable": False, "reason": "Screen Sharing not connected"}
    result["part1"] = part1 or {"applicable": False, "reason": "the panel was not lit"}
    # Part 4: the owner's front app and key window, compared while the panel is lit (loginwindow's shield is
    # frontmost over a sleeping panel), and the boot's creation count.
    keys = ("front", "front_app", "front_window")
    after = front(observer)
    panel_end = live.panel()
    if front_lit is not None and not (after["front_app"] == SHIELD and panel_end["asleep"]):
        assert {key: front_lit[key] for key in keys} == {key: after[key] for key in keys}, (front_lit, after)
    creations_after = creation_count()
    assert creations_after - creations_before <= (0 if host_at_start else 1), (creations_before, creations_after)
    result["part4"] = {"front_before": before, "front_compared": front_lit, "front_after": after,
                       "panel_at_end": panel_end, "creations": [creations_before, creations_after]}
    return {"state_found": state_found, **result, "sleep_calls_by_arm": 0, "sleeper_report_after": sleeper.report(),
            "duration_s": round(time.time() - started, 1)}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("arm", choices=("native", "displays", "launchers", "match", "lifetime", "unavailable",
                                        "bounded", "shared", "kept", "covered", "pointer", "sleeper", "gather"))
    parser.add_argument("--output", type=Path)
    args = parser.parse_args()
    root = {"bounded": BOUNDED_EVIDENCE, "shared": SHARED_EVIDENCE, "kept": KEPT_EVIDENCE,
            "covered": COVERED_EVIDENCE, "pointer": POINTER_EVIDENCE,
            "sleeper": SLEEPER_EVIDENCE, "gather": GATHER_EVIDENCE}.get(args.arm,
                                                                                             EVIDENCE / args.arm)
    output = (args.output or root / time.strftime("%Y%m%d-%H%M%S")).absolute()
    output.mkdir(parents=True, exist_ok=False)
    SCRATCH.mkdir(parents=True, exist_ok=True)
    metadata = identity()
    (output / "identity.json").write_text(json.dumps(metadata, indent=2))
    with tempfile.TemporaryDirectory(prefix=args.arm + "-", dir=SCRATCH) as scratch:
        stage = Path(scratch)
        observer = observer_binary(stage)
        all_screens = screens(observer)
        assert all_screens, "No live AppKit screens"
        program = stage / "match-proof"
        if args.arm in {"native", "displays", "lifetime", "bounded", "shared", "kept", "covered", "pointer"}:
            metadata["match_artifact_sha256"] = session_windowed.build(sockets.MAC, program)
        if args.arm == "covered":
            # Opens unattended windows behind the owner's on the built-in screen and one leased control;
            # it stops no host and creates at most the one display an ordinary lease may.
            result = covered(output, observer, program, stage)
            summary = {**metadata, **result, "result": "pass", "arm": args.arm}
            (output / "result.json").write_text(json.dumps(summary, indent=2) + "\n")
            record = {
                "measured": datetime.datetime.now().astimezone().isoformat(timespec="seconds"),
                "revision": metadata.get("revision") or metadata.get("commit"), "identity": metadata,
                "machine": {"model": subprocess.check_output(["/usr/sbin/sysctl", "-n", "hw.model"], text=True).strip(),
                            "cpu": subprocess.check_output(["/usr/sbin/sysctl", "-n", "machdep.cpu.brand_string"],
                                                           text=True).strip(),
                            "os": subprocess.check_output(["/usr/bin/sw_vers", "-productVersion"], text=True).strip()},
                "game": "match-proof window-host, release (scripts/session_windowed.py build), 640x360 pixels, "
                        "THRUM_REPORT=1, one Crowd Match Host window per game",
                "command": "python3 scripts/check_background_windows.py covered",
                "evidence": os.path.relpath(output, ROOT),
                "rule": covered_window.RULE, "not_measured": covered_window.NOT_MEASURED,
                **result}
            fixture = ROOT / covered_window.RECORD
            fixture.write_text(json.dumps(record, indent=1) + "\n")
            print(os.path.relpath(output, ROOT))
            print(f"outcome: {result['outcome']}")
            return
        if args.arm == "pointer":
            # Stops no host and starts one only through an ordinary lease; moves the owner's pointer once.
            result = pointer(output, observer, program, stage)
            summary = {**metadata, **result, "result": "pass", "arm": args.arm}
            (output / "result.json").write_text(json.dumps(summary, indent=2) + "\n")
            print(os.path.relpath(output, ROOT))
            return
        if args.arm == "sleeper":
            # Stops no host and no run, starts a host only through an ordinary lease and makes no sleep call.
            result = sleeper_arm(output, observer, program, stage)
            summary = {**metadata, **result, "result": "pass", "arm": args.arm}
            (output / "result.json").write_text(json.dumps(summary, indent=2) + "\n")
            print(os.path.relpath(output, ROOT))
            print(f"state found: {result['state_found']}")
            return
        if args.arm == "gather":
            # Stops no host and no run, starts a host only through an ordinary lease and makes no sleep call.
            for part in ("part1", "part2"):
                (output / part).mkdir()
            try:
                result = gather_arm(output, observer)
            except BaseException:
                import traceback
                (output / "failure.txt").write_text(traceback.format_exc())
                raise
            summary = {**metadata, **result, "result": "pass", "arm": args.arm}
            (output / "result.json").write_text(json.dumps(summary, indent=2) + "\n")
            print(os.path.relpath(output, ROOT))
            print(f"state found: {result['state_found']}")
            return
        if args.arm == "kept":
            # Never kills or stops the host and never wakes the display; part 4 lets the panel sleep.
            result = kept(output, observer, program, stage)
            summary = {**metadata, **result, "result": "pass", "arm": args.arm}
            (output / "result.json").write_text(json.dumps(summary, indent=2) + "\n")
            print(os.path.relpath(output, ROOT))
            return
        with creations_bounded(args.arm, background_launch._compile_helper(stage), output) as admitted:
            metadata["admission"] = admitted
            run_arm(args, stage, output, observer, program, all_screens, metadata)


def run_arm(args, stage, output, observer, program, all_screens, metadata):
    if args.arm == "shared":
        # Runs in whichever session the Mac is in. Leases hold the display awake for their lives only.
        result = shared(output, observer, program, stage)
        summary = {**metadata, **result, "result": "pass", "arm": args.arm}
        (output / "result.json").write_text(json.dumps(summary, indent=2) + "\n")
        print(os.path.relpath(output, ROOT))
        return
    if args.arm == "bounded":
        # Runs in whichever session the Mac is in; wakes a sleeping panel once at its start, holds nothing.
        result = bounded(output, observer, program, stage)
        summary = {**metadata, **result, "result": "pass", "arm": args.arm}
        (output / "result.json").write_text(json.dumps(summary, indent=2) + "\n")
        print(os.path.relpath(output, ROOT))
        return
    with awake(observer, output):
        if args.arm == "native":
            result = native(stage, output, observer, program, next(row for row in all_screens if row["builtin"]))
        elif args.arm == "displays":
            display_fixture(output)
            # Select a hardware secondary if present. A temporary display
            # from a different proof may detach at any time, so don't borrow it.
            current = screens(observer)
            attached = [row for row in current if not row["temporary"]]
            if len(attached) > 1:
                secondary = output / "secondary"
                secondary.mkdir()
                result = {"secondary": displays(secondary, observer, program, attached[1]["id"])}
            else:
                initial = output / "initial"
                initial.mkdir()
                result = {"initial": displays(initial, observer, program, attached[0]["id"])}
                secondary = output / "secondary"
                secondary.mkdir()
                with background_launch.virtual_display(clean_env()) as (_, lease):
                    result["secondary"] = displays(secondary, observer, program, lease["display_id"])
            result["fixture"] = "fixture.log"
        elif args.arm == "match":
            result = match(output, observer)
        elif args.arm == "lifetime":
            result = lifetime(output, observer, program, next(row for row in all_screens if row["builtin"]))
        elif args.arm == "unavailable":
            result = unavailable(output, observer, next(row for row in all_screens if row["builtin"]))
        else:
            result = launchers(stage, output, observer, next(row for row in all_screens if row["builtin"]))
    summary = {**metadata, **result, "result": "pass", "arm": args.arm}
    (output / "result.json").write_text(json.dumps(summary, indent=2) + "\n")
    print(os.path.relpath(output, ROOT))


if __name__ == "__main__":
    main()
