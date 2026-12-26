#!/usr/bin/env python3
"""One turn on the iPhone simulator for `sdk_arrival.py`: `thrum run --ios` starts a game, a finger steers it, it is heard, and it
is stopped again. The last line it prints says what came of it."""

import json
import os
from pathlib import Path
import shutil
import signal
import struct
import subprocess
import sys
import time

import simulator_lifecycle


def until(ready, what, seconds):
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        if found := ready():
            return found
        time.sleep(0.1)
    raise SystemExit(f"waited {seconds} s for {what}")


def read(path):
    try:
        return json.loads(path.read_text())
    except (OSError, ValueError):
        return None


def main():
    game, folder = map(Path, sys.argv[1:])
    witness, script, tap, picture = (folder / name for name in ("witness.json", "touch.txt", "heard.f32", "phone.png"))
    with simulator_lifecycle.supervise(seconds=600) as turn:
        env = {**os.environ, "PATH": os.environ["ACCOUNT_PATH"], "THRUM_IOS_DEVICE": turn.udid, "THRUM_IOS_WITNESS": str(witness),
               "THRUM_IOS_TOUCH_SCRIPT": str(script), "THRUM_SOUND_TAP": str(tap)}
        started = time.time()
        with (folder / "run.log").open("w") as log:
            running = subprocess.Popen(["thrum", "run", "--ios"], cwd=game, env=env, stdout=log, stderr=log, start_new_session=True)
        try:
            def plays():
                turn.check()
                if running.poll() is not None:
                    raise SystemExit(f"thrum run --ios ended:\n{(folder / 'run.log').read_text()}")
                row = read(witness)
                return row and row.get("game_tick", 0) > 30 and row
            first = until(plays, "the game on the simulator", 180)
            took = time.time() - started

            def touch(line):
                writing = script.with_suffix(".writing")
                writing.write_text(line + "\n")
                writing.rename(script)
                until(lambda: not script.exists(), "the app to read a touch", 20)
            touch(f"capture {picture}")
            until(lambda: read(picture.with_suffix(".json")), "a picture", 30)
            # The app keeps what it would have played, and writes the last second of it when it is asked to.
            tap.with_suffix(".request").write_text("1")
            until(lambda: read(tap.with_suffix(".json")), "the sound", 30)
            heard = max(abs(sample) for sample, in struct.iter_unpack("<f", tap.read_bytes()))
            assert heard > 0.01, f"the music is silent: {heard}"
        finally:
            os.killpg(running.pid, signal.SIGINT)
            try:
                running.wait(timeout=10)
            except subprocess.TimeoutExpired:
                os.killpg(running.pid, signal.SIGKILL)
            shutil.copy(folder / "run.log", game / "target/phone.log")
            bundle = f"org.thrum.sdk.{game.name}"
            subprocess.run(["xcrun", "simctl", "terminate", turn.udid, bundle], capture_output=True, check=False)
            subprocess.run(["xcrun", "simctl", "uninstall", turn.udid, bundle], capture_output=True, check=False)
    print(json.dumps({"came": f"it plays, is drawn, and its music is heard at {heard:.2f} of full", "seconds": took, "witness": first["game_tick"]}))


if __name__ == "__main__":
    main()
