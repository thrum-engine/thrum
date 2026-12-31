#!/usr/bin/env python3
"""CPU tests for the shared virtual display: scripts/background_launch.py leases, scripts/display_host.py
and the helper in scripts/virtual_display.m. No test creates a display: the host's display child, its
display-list query, the boot time and the ColorSync reading are replaced by fakes, each test has a state
folder of its own, and the lease helper simulates its display-sleep assertion."""

import atexit
from contextlib import ExitStack, redirect_stderr
import datetime
import fcntl
import hashlib
import io
import json
import os
from pathlib import Path
import re
import shutil
import signal
import socket
import subprocess
import sys
import tempfile
import time
import unittest
from typing import NamedTuple
from unittest import mock

SCRIPTS_DIR = Path(__file__).resolve().parent
if str(SCRIPTS_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPTS_DIR))

import background_launch  # noqa: E402 -- sys.path updated above for local scripts
import covered_window  # noqa: E402 -- sys.path updated above for local scripts
import display_host  # noqa: E402 -- sys.path updated above for local scripts
import pointer_guard  # noqa: E402 -- sys.path updated above for local scripts
import display_sleeper  # noqa: E402 -- sys.path updated above for local scripts
import side_by_side  # noqa: E402 -- sys.path updated above for local scripts

FAKE_ID = 4242
KNOWN_UUID = "C3BD1722-E9CE-4CD4-9ACC-4115902043E2"
# A boot session UUID no Mac has had, so no test counts against the real boot's record.
FAKE_BOOT = "00000000-0000-4000-8000-000000000001"

# The host's display child, faked: it checks it holds the host's lock as the real one does,
# records what it was asked, and holds its "display" until the host closes its input. TEST_DISPLAY_FAIL
# makes it fail as macOS might ("refuse"), or kill the host before it is ready ("kill-host", once).
FAKE_DISPLAY = """
import fcntl, json, os, signal, sys, time
def log(event, **extra):
    with open(os.environ['TEST_EVENTS'], 'a') as f:
        f.write(json.dumps({'event': event, 'pid': os.getpid(), 'ppid': os.getppid(), 't': time.time(), **extra}) + '\\n')
fcntl.flock(int(sys.argv[2]), fcntl.LOCK_EX | fcntl.LOCK_NB)
log('create', argv=sys.argv[1:], display_id=%d)
fail = os.environ.get('TEST_DISPLAY_FAIL', '')
if fail == 'garbage':
    sys.stderr.write('fake display child: something went wrong\\n')
    sys.stderr.flush()
    print('this is not a result', flush=True)
    sys.stdin.read()
    sys.exit(1)
if fail == 'slow':
    sys.stdin.read()
    sys.exit(1)
if fail == 'refuse':
    print(json.dumps({'result': 'deferred', 'operation': 'applySettings', 'macOS': 'faked'}), flush=True)
    sys.exit(75)
marker = os.path.join(os.path.dirname(os.environ['TEST_EVENTS']), 'killed-host')
if fail == 'kill-host' and not os.path.exists(marker):
    open(marker, 'w').close()
    log('kill_host', host=os.getppid())
    os.kill(os.getppid(), signal.SIGKILL)
    sys.exit(1)
print(json.dumps({'result': 'ready', 'display_id': %d, 'uuid': os.environ.get('TEST_UUID', '%s'),
                  'name': 'Thrum Shared Display', 'display_pid': os.getpid()}), flush=True)
sys.stdin.read()
time.sleep(float(os.environ.get('TEST_REMOVE_DELAY', '0')))
log('remove', display_id=%d)
""" % (FAKE_ID, FAKE_ID, KNOWN_UUID, FAKE_ID)

# The host's display-list query, faked: it answers, or hangs like a wedged Mac.
FAKE_SCREENS = """
import json, os, sys, time
with open(os.environ['TEST_EVENTS'], 'a') as f:
    f.write(json.dumps({'event': 'query', 'pid': os.getpid(), 't': time.time()}) + '\\n')
time.sleep(float(os.environ.get('TEST_QUERY_SLEEP', '0')))
# TEST_SCREENS_FAIL fails the helper from its TEST_SCREENS_FAIL_FROM-th call on: 'nonzero' or 'garbage'.
fail = os.environ.get('TEST_SCREENS_FAIL', '')
if fail:
    counter = os.path.join(os.path.dirname(os.environ['TEST_EVENTS']), 'screens-calls')
    with open(counter, 'a') as f:
        f.write('.')
    if os.path.getsize(counter) >= int(os.environ.get('TEST_SCREENS_FAIL_FROM', '1')):
        if fail == 'nonzero':
            sys.stderr.write('fake screens helper: CGGetOnlineDisplayList failed\\n')
            sys.exit(3)
        print('{"screens": [unparseable')
        sys.exit(0)
print(json.dumps({'screens': [{'id': 1, 'name': 'Built-in Retina Display'},
                              {'id': %d, 'name': 'Thrum Shared Display'}]}))
""" % FAKE_ID

# The boot time and the ColorSync reading, faked in every process that reads them. The reading is
# taken from TEST_READING_FILE on each call when set, so a test can change it under a running host.
FAKES = """
import json, os, sys, time
import display_host
def _event(event, **extra):
    with open(os.environ['TEST_EVENTS'], 'a') as f:
        f.write(json.dumps({'event': event, 'pid': os.getpid(), 't': time.time(), **extra}) + '\\n')
display_host.boot_id = lambda: os.environ['TEST_BOOT']
def _reading(window=None):
    path = os.environ.get('TEST_READING_FILE')
    value = open(path).read().strip() if path else os.environ['TEST_READING']
    _event('reading', value=value)
    if value == 'unavailable':
        raise display_host.ReadingUnavailable('log show is not available (faked)')
    return {'value': float(value), 'unit': display_host.READING_UNIT, 'requests': 0, 'window_s': 20.2,
            'time': round(time.time(), 3), 'read_s': 0.0, 'method': 'faked'}
display_host.colorsync_reading = _reading
"""

HOST_DRIVER = """
import os, sys
sys.path.insert(0, %r)
here = os.path.dirname(os.path.abspath(__file__))
exec(open(os.path.join(here, 'fakes.py')).read())
_event('host_process')
if 'TEST_HOST_SETUP_FAIL' in os.environ:
    def fail_setup(*args, **kwargs):
        case = os.environ['TEST_HOST_SETUP_FAIL']
        if case == 'silent':
            os._exit(42)
        raise OSError('injected host setup failure: ' + case)
    if os.environ['TEST_HOST_SETUP_FAIL'] == 'legacy lock':
        display_host.retire_legacy = fail_setup
    else:
        display_host.shutil.copy2 = fail_setup
display_host.display_command = lambda binary, fd: [sys.executable, os.path.join(here, 'fake_display.py'), 'display', str(fd)]
display_host.screens_command = lambda binary: [sys.executable, os.path.join(here, 'fake_screens.py')]
for name in ('QUERY_TIMEOUT', 'PROTOCOL', 'DISPLAY_READY_TIMEOUT', 'CREATION_BUDGET', 'READING_THRESHOLD'):
    if 'TEST_HOST_' + name in os.environ:
        setattr(display_host, name, type(getattr(display_host, name))(float(os.environ['TEST_HOST_' + name])))
if 'TEST_CLOCK_SCALE' in os.environ:
    # Once it serves, the host's clock runs this many times faster than real time.
    import types
    serve, scale = display_host.Host.serve, float(os.environ['TEST_CLOCK_SCALE'])
    def scaled(self, listener):
        real = time.monotonic
        base = real()
        display_host.time = types.SimpleNamespace(**{n: getattr(time, n) for n in dir(time) if not n.startswith('__')})
        display_host.time.monotonic = lambda: base + (real() - base) * scale
        return serve(self, listener)
    display_host.Host.serve = scaled
sys.exit(display_host.main(sys.argv[1:]))
""" % str(SCRIPTS_DIR)

LAUNCHER_DRIVER = """
import os, sys
from pathlib import Path
sys.path.insert(0, %r)
here = os.path.dirname(os.path.abspath(__file__))
exec(open(os.path.join(here, 'fakes.py')).read())
import background_launch
state = Path(os.environ['TEST_STATE'])
background_launch.state_directory = lambda: state
background_launch._compile_helper = lambda directory: Path(os.environ['TEST_HELPER'])
background_launch._host_command = lambda binary: [sys.executable, os.path.join(here, 'host_driver.py'),
    '--binary', str(binary), '--state', str(state), '--checkout', 'test-host-checkout']
if 'TEST_AREA_WAIT' in os.environ:
    background_launch.AREA_WAIT = float(os.environ['TEST_AREA_WAIT'])
if 'TEST_GUARD_FAIL' in os.environ:
    def _no_guard():
        raise OSError('injected pointer guard failure')
    background_launch._guard_module = _no_guard
if 'TEST_SLEEPER_FAIL' in os.environ:
    def _no_sleeper():
        raise OSError('injected display sleeper failure')
    background_launch._sleeper_module = _no_sleeper
if 'TEST_GATE_PAUSE' in os.environ:
    # Pause inside the lease's wake gate: once before it asks for its area, once before the grant reaches the helper.
    import time as _time
    def _pausing(name, call):
        def paused(*args, **kwargs):
            Path(os.environ['TEST_GATE_PAUSE'] + '.' + name).touch()
            _time.sleep(float(os.environ.get('TEST_GATE_PAUSE_S', '1.5')))
            return call(*args, **kwargs)
        return paused
    background_launch._acquire = _pausing('acquire', background_launch._acquire)
    background_launch._transfer_grant = _pausing('transfer', background_launch._transfer_grant)
if 'TEST_GATHER_CLOCK' in os.environ:
    # The lease's gathering clock runs this many times faster than real time, from a base every lease shares.
    import time as _gtime
    _base, _scale = (float(part) for part in os.environ['TEST_GATHER_CLOCK'].split(':'))
    background_launch._gather_now = lambda: _base + (_gtime.time() - _base) * _scale
    background_launch._gather_sleep = lambda seconds: _gtime.sleep(seconds / _scale)
# The budget and threshold this lease's checkout states to the host.
if 'TEST_LEASE_BUDGET' in os.environ:
    display_host.gate_values = lambda: {'budget': int(os.environ['TEST_LEASE_BUDGET']),
                                        'threshold': float(os.environ.get('TEST_LEASE_THRESHOLD', '1.39'))}
elif 'TEST_LEASE_THRESHOLD' in os.environ:
    display_host.gate_values = lambda: {'budget': 5, 'threshold': float(os.environ['TEST_LEASE_THRESHOLD'])}
# A rig's leases belong to the test: their launching run is the chain up to the test process, so an
# exit above it (the shell or tool that started the test) does not end a test's lease as run_gone.
_ancestors = background_launch.launch_ancestors
def _within_test(pid=None):
    chain = _ancestors(pid)
    root = int(os.environ['TEST_ANCESTOR_ROOT'])
    ids = [entry[0] for entry in chain]
    return chain[:ids.index(root) + 1] if root in ids else chain
background_launch.launch_ancestors = _within_test
sys.argv = ['background_launch.py', *sys.argv[1:]]
sys.exit(background_launch.main())
""" % str(SCRIPTS_DIR)

# A leased command: it records its lease variables, then holds until released.
HOLD = """
import json, os, signal, subprocess, sys, time
from pathlib import Path
name, rig, *flags = sys.argv[1:]
rig = Path(rig)
if 'ignore-term' in flags:
    signal.signal(signal.SIGTERM, signal.SIG_IGN)
grandchild = None
if 'grandchild' in flags:
    grandchild = subprocess.Popen([sys.executable, '-c',
        'import signal, time; signal.signal(signal.SIGTERM, signal.SIG_IGN); time.sleep(600)']).pid
keys = ('THRUM_BACKGROUND', 'THRUM_DISPLAY', 'THRUM_VIRTUAL_DISPLAY_ID', 'THRUM_LEASE_DEADLINE')
record = {'pid': os.getpid(), 'pgid': os.getpgrp(), 'grandchild': grandchild, 't': time.time(),
          'env': {key: os.environ.get(key) for key in keys}}
(rig / (name + '.partial')).write_text(json.dumps(record))
(rig / (name + '.partial')).replace(rig / (name + '.json'))
while not (rig / (name + '.release')).exists():
    time.sleep(.02)
sys.exit(int(os.environ.get('TEST_EXIT', '0')))
"""

_HELPER = {}
# Where the workers of `side_by_side` find the helper that this suite compiled for all of them.
COMPILED = "TEST_COMPILED_HELPER"


# Exercise the real watchdog with the display and its power assertion both simulated.
# The separate policy test builds the production helper and asks only for its policy.
LEASE_FIXTURE = """
#import <IOKit/pwr_mgt/IOPMLib.h>
static IOReturn simulate_assertion(CFStringRef type, IOPMAssertionLevel level, CFStringRef name,
                                   IOPMAssertionID *assertion) {
    if (!CFEqual(type, kIOPMAssertionTypeNoDisplaySleep) || level != kIOPMAssertionLevelOn ||
        !CFEqual(name, CFSTR("Thrum shared display lease"))) abort();
    *assertion = 1;
    return kIOReturnSuccess;
}
#define IOPMAssertionCreateWithName simulate_assertion
#import "virtual_display.m"
"""


def helper_binary():
    """Check both the suite's helper and any helper handed to a worker before its first lease."""
    if "binary" not in _HELPER:
        if COMPILED in os.environ:
            binary = Path(os.environ[COMPILED])
        else:
            directory = tempfile.mkdtemp(prefix="wp10-helper-")
            atexit.register(shutil.rmtree, directory, True)
            binary = Path(directory) / "virtual-display"
            subprocess.run(["/usr/bin/clang", "-fobjc-arc", "-O2", "-Wall", "-Wextra", "-Werror",
                            "-framework", "AppKit", "-framework", "CoreGraphics", "-framework", "ColorSync",
                            "-iquote", SCRIPTS_DIR, "-x", "objective-c", "-", "-o", binary],
                           input=LEASE_FIXTURE, text=True, check=True)
        imports = subprocess.check_output(["/usr/bin/nm", "-u", binary], text=True)
        if not imports.strip() or "IOPM" in imports:
            raise RuntimeError("Could not rule out live power-management calls in the test helper")
        _HELPER["binary"] = binary
    return _HELPER["binary"]


def alive(pid):
    if not pid:
        return False
    state = subprocess.run(["/bin/ps", "-o", "stat=", "-p", str(pid)], capture_output=True, encoding="utf-8",
                           errors="replace").stdout.strip()
    return bool(state) and not state.startswith("Z")


def until(test, label, seconds=20, step=.02):
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        result = test()
        if result:
            return result
        time.sleep(step)
    raise AssertionError(f"timed out waiting for {label}")


class Run:
    def __init__(self, rig, name, proc, log):
        self.rig, self.name, self.proc, self.log = rig, name, proc, log

    def rows(self):
        text = self.log.read_text() if self.log.exists() else ""
        return [json.loads(line) for line in text.splitlines() if line.startswith("{")]

    def row(self, result):
        return next((row for row in self.rows() if row.get("result") == result), None)

    def ready(self, seconds=20):
        return until(lambda: self.row("ready") or (self.proc.poll() is not None and self._failed()),
                     f"{self.name} lease ready", seconds)

    def _failed(self):
        raise AssertionError(f"{self.name} exited {self.proc.returncode} before ready: {self.log.read_text()}")

    def held(self, seconds=20):
        return until(lambda: self.rig.record(self.name), f"{self.name} command started", seconds)

    def release(self):
        (self.rig.dir / f"{self.name}.release").touch()

    def wait(self, seconds=30):
        return self.proc.wait(timeout=seconds)

    def text(self):
        return self.log.read_text()


class Rig:
    """A private state directory, a faked display and the real helper, for real processes."""

    def __init__(self, test, **env):
        # A short path: a local socket's path is limited to 104 bytes.
        self.dir = Path(tempfile.mkdtemp(prefix="wp10-", dir="/tmp"))
        self.runs = []
        self.hosts = []
        test.addCleanup(self.close)
        self.state = self.dir / "state"
        self.events_path = self.dir / "events.jsonl"
        for name, text in (("fake_display.py", FAKE_DISPLAY), ("fake_screens.py", FAKE_SCREENS),
                           ("fakes.py", FAKES), ("host_driver.py", HOST_DRIVER),
                           ("launcher_driver.py", LAUNCHER_DRIVER), ("hold.py", HOLD)):
            (self.dir / name).write_text(text)
        self.env = {key: value for key, value in os.environ.items()
                    if not key.startswith(("THRUM_", "TEST_")) and key != "AGENT_ROLE"}
        self.env.update(THRUM_BACKGROUND="1", TEST_STATE=str(self.state), TEST_EVENTS=str(self.events_path),
                        TEST_HELPER=str(helper_binary()))
        self.env.update({"TEST_BOOT": FAKE_BOOT, "TEST_READING": "0.4", "TEST_ANCESTOR_ROOT": str(os.getpid()),
                         **env})

    def launch(self, name, *command, env=None, args=(), hold_flags=()):
        command = command or (sys.executable, str(self.dir / "hold.py"), name, str(self.dir), *hold_flags)
        log = self.dir / f"{name}.log"
        with log.open("w") as stream:
            proc = subprocess.Popen([sys.executable, str(self.dir / "launcher_driver.py"), *args, "--", *command],
                                    env={**self.env, **(env or {})}, stdout=subprocess.DEVNULL,
                                    stderr=stream, start_new_session=True)
        run = Run(self, name, proc, log)
        self.runs.append(run)
        return run

    def host(self, *args, env=None):
        proc = subprocess.Popen([sys.executable, str(self.dir / "host_driver.py"), "--binary", str(helper_binary()),
                                 "--state", str(self.state), "--checkout", "test-host-checkout", *args],
                                env={**self.env, **(env or {})}, stdin=subprocess.DEVNULL,
                                stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, start_new_session=True)
        self.hosts.append(proc)
        return proc

    def record(self, name):
        path = self.dir / f"{name}.json"
        return json.loads(path.read_text()) if path.exists() else None

    def events(self, kind=None):
        if not self.events_path.exists():
            return []
        rows = [json.loads(line) for line in self.events_path.read_text().splitlines() if line.strip()]
        return [row for row in rows if kind is None or row["event"] == kind]

    def host_log(self, event=None):
        path = display_host.paths(self.state)["log"]
        if not path.exists():
            return []
        rows = [json.loads(line) for line in path.read_text().splitlines() if line.strip()]
        return [row for row in rows if event is None or row["event"] == event]

    def status(self):
        with mock.patch.object(background_launch, "state_directory", return_value=self.state):
            return background_launch.host_status()

    def command(self, *args, env=None):
        """``display_host.py status|stop`` against this rig's state, as a person would run it."""
        return subprocess.run([sys.executable, str(SCRIPTS_DIR / "display_host.py"), *args, "--state", str(self.state)],
                              env={**self.env, **(env or {})}, capture_output=True, text=True, timeout=30)

    def stop(self):
        return self.command("stop")

    def report(self):
        return json.loads(self.command("status").stdout)

    def creations(self):
        path = display_host.paths(self.state)["record"]
        return json.loads(path.read_text()) if path.exists() else None

    def write_creations(self, count, boot=FAKE_BOOT, **extra):
        self.state.mkdir(parents=True, exist_ok=True)
        rows = [{"time": 1.0 + index, "host_pid": 1, "checkout": "earlier", "commit": ""} for index in range(count)]
        display_host.paths(self.state)["record"].write_text(json.dumps({"boot": boot, "creations": rows, **extra}))

    def host_pids(self):
        return {row["host_pid"] for row in self.host_log("started")}

    def close(self):
        for run in self.runs:
            if run.proc.stdout is not None:
                run.proc.stdout.close()
            if run.proc.poll() is None:
                try:
                    os.killpg(run.proc.pid, signal.SIGKILL)
                except OSError:
                    pass
                run.proc.wait(timeout=5)
        pids = self.host_pids() | {row["pid"] for row in self.events("create")}
        for name in self.dir.glob("*.json"):
            try:
                record = json.loads(name.read_text())
                pids |= {record.get("pid"), record.get("grandchild")}
            except (ValueError, AttributeError):
                pass
        _, guard = pointer_guard.lock_owner(self.state / "pointer-guard")
        pids.add(guard)
        _, sleeper = display_sleeper.lock_owner(self.state / "display-sleeper")
        pids.add(sleeper)
        for pid in filter(None, pids):
            try:
                os.kill(pid, signal.SIGKILL)
            except OSError:
                pass
        for proc in self.hosts:
            try:
                proc.wait(timeout=5)
            except subprocess.TimeoutExpired:
                pass
        shutil.rmtree(self.dir, ignore_errors=True)




READINGS = SCRIPTS_DIR.parent / "tests/fixtures/platform-runtime-mac/colorsync-readings.json"


def assertions_owned_by(pids):
    """Lines of ``pmset -g assertions`` that name one of these processes."""
    text = subprocess.run(["/usr/bin/pmset", "-g", "assertions"], capture_output=True, encoding="utf-8",
                          errors="replace", timeout=30).stdout
    return [line for line in text.splitlines() if any(re.search(rf"\bpid {pid}\b", line) for pid in pids)]
