#!/usr/bin/env python3
"""CPU tests for the shared virtual display: scripts/background_launch.py leases, scripts/display_host.py
and the helper in scripts/virtual_display.m."""

from background_launch_test_support import *  # noqa: F403 -- shared test harness
from test_background_launch_guards import (  # noqa: F401 -- keep full suite under unittest
    CoveredWindowTests,
    DisplaySleeperTests,
    PointerGuardTests,
    SleepAssertionTests,
    SystemReportTests,
    WakeGateTests,
)

class SharedDisplayTests(unittest.TestCase):
    """WP10.1: one shared display, created only by the display host, with run areas and kernel-held holds."""

    def test_01_the_display_has_one_constant_identity_that_no_input_reaches(self):
        binary = helper_binary()
        expected = {"name": "Thrum Shared Display", "vendor": 505, "product": 1, "serial": 0x54480001,
                    "max_pixels": [6912, 4468], "mode": [3456, 2234, 60], "hidpi": 1}
        clean = {key: value for key, value in os.environ.items() if not key.startswith("THRUM_")}
        for label, extra in (("clean", {}), ("api fault", {"THRUM_VIRTUAL_DISPLAY_FAULT": "api"}),
                             ("mode fault", {"THRUM_VIRTUAL_DISPLAY_FAULT": "mode"}),
                             ("selector", {"THRUM_DISPLAY": "T-0123456789", "THRUM_VIRTUAL_DISPLAY_ID": "9"})):
            with self.subTest(env=label):
                described = json.loads(subprocess.check_output([binary, "describe"], env={**clean, **extra},
                                                               text=True))
                self.assertEqual(described, expected)
        # The describe mode takes no argument, and the display mode none but the host's lock.
        self.assertNotEqual(subprocess.run([binary, "describe", "2"], capture_output=True).returncode, 0)
        self.assertEqual(display_host.display_command(binary, 7), [str(binary), "display", "7"])
        # In the source, the descriptor and the mode are set from constants alone.
        source = (SCRIPTS_DIR / "virtual_display.m").read_text()
        self.assertIn("static const unsigned int kVendor = 505, kProduct = 1, kSerial = 0x54480001;", source)
        self.assertIn('static NSString *const kName = @"Thrum Shared Display";', source)
        body = source[source.index("static void configure_descriptor"):source.index("static NSArray<NSNumber *> *members")]
        for line in re.findall(r"descriptor\.\w+ = ([^;]+);", body):
            self.assertRegex(line, r"^(k\w+( \* 2)?|CGSizeMake\([\d., ]+\)|CGPointMake\([\d., ]+\))$")
        for forbidden in ("getpid", "argv", "getenv", "random", "time("):
            self.assertNotIn(forbidden, body)
        # The display mode refuses anyone who does not hold the host's lock.
        with tempfile.TemporaryDirectory(dir="/tmp") as tmp:
            lock = Path(tmp) / "host.lock"
            held = os.open(lock, os.O_CREAT | os.O_RDWR, 0o600)
            fcntl.flock(held, fcntl.LOCK_EX)
            other = os.open(lock, os.O_RDWR)
            try:
                result = subprocess.run([binary, "display", str(other)], capture_output=True, text=True,
                                        stdin=subprocess.DEVNULL, pass_fds=(other,), timeout=10)
            finally:
                os.close(other)
                os.close(held)
            self.assertEqual(result.returncode, 64, result)
            self.assertIn("only the display host", result.stderr)
            self.assertEqual(result.stdout, "")
        # A real display is created only by the host using the per-user state directory.
        with tempfile.TemporaryDirectory(dir="/tmp") as tmp:
            host = display_host.Host(Path(tmp), binary, "test")
            with self.assertRaises(display_host.Refused) as refused:
                host.start_display(3)
            self.assertEqual(refused.exception.row["reason"], "not the per-user display host")

    def test_02_of_two_hosts_started_together_one_creates_the_display(self):
        rig = Rig(self)
        hosts = [rig.host(), rig.host()]
        until(lambda: any(proc.poll() is not None for proc in hosts), "one host to give way")
        lost = next(proc for proc in hosts if proc.poll() is not None)
        kept = next(proc for proc in hosts if proc is not lost)
        self.assertEqual(lost.returncode, display_host.LOST_RACE_EXIT)
        until(lambda: rig.events("create"), "the display")
        time.sleep(.3)
        self.assertIsNone(kept.poll())
        self.assertEqual(len(rig.events("create")), 1)
        self.assertEqual(rig.host_pids(), {kept.pid})
        kept.terminate()
        self.assertEqual(kept.wait(timeout=10), 0)
        self.assertEqual(len(rig.events("remove")), 1)

    def test_03_leases_started_together_start_one_host_and_hold_different_areas(self):
        rig = Rig(self)
        runs = [rig.launch(f"lease{index}") for index in range(4)]
        records = [run.held() for run in runs]
        ready = [run.ready() for run in runs]
        self.assertEqual(len(rig.events("create")), 1)
        self.assertEqual(len(rig.host_pids()), 1)
        self.assertEqual(sorted(row["area"] for row in ready), [1, 2, 3, 4])
        self.assertEqual({row["display_id"] for row in ready}, {FAKE_ID})
        self.assertEqual(len({record["env"]["THRUM_DISPLAY"] for record in records}), 4)
        for run in runs:
            run.release()
        for run in runs:
            self.assertEqual(run.wait(), 0, run.text())
            self.assertTrue(run.row("released")["freed"], run.text())

    def test_04_a_lease_waits_for_the_next_freed_area_then_defers_after_the_wait(self):
        self.assertEqual(background_launch.AREA_WAIT, 5 * 60)
        rig = Rig(self)
        holders = [rig.launch(f"hold{index}") for index in range(4)]
        areas = {run.name: run.ready()["area"] for run in holders}
        waiter = rig.launch("waiter")
        until(lambda: waiter.row("waiting"), "the fifth lease to wait")
        time.sleep(.5)
        self.assertIsNone(waiter.row("ready"))
        self.assertIsNone(rig.record("waiter"))
        holders[2].release()
        self.assertEqual(holders[2].wait(), 0)
        self.assertEqual(waiter.ready()["area"], areas["hold2"])
        # Every area is held again. One that waits past the wait is deferred, naming the full display.
        late = rig.launch("late", env={"TEST_AREA_WAIT": "1.5"})
        self.assertEqual(late.wait(), 75, late.text())
        deferred = late.row("deferred")
        self.assertEqual((deferred["reason"], deferred["display"], deferred["areas"]),
                         ("display_full", "Thrum Shared Display", 4), deferred)
        self.assertIsNone(rig.record("late"))
        for run in (*holders, waiter):
            run.release()

    def test_05_a_killed_launchers_area_stays_held_until_its_helper_has_drained_and_exited(self):
        rig = Rig(self)
        run = rig.launch("killed", hold_flags=("ignore-term",))
        ready = run.ready()
        record = run.held()
        os.kill(run.proc.pid, signal.SIGKILL)
        run.proc.wait(timeout=5)
        samples = []
        while alive(ready["helper_pid"]):
            status = rig.status()
            samples.append((alive(ready["helper_pid"]), status["areas"][ready["area"] - 1]["state"]))
            time.sleep(.01)
        self.assertTrue(samples)
        self.assertFalse([sample for sample in samples if sample[0] and sample[1] == "free"], samples)
        self.assertFalse(alive(record["pid"]))
        until(lambda: rig.status()["areas"][ready["area"] - 1]["state"] == "free", "the area freed")

    def test_06_a_killed_helpers_run_is_stopped_before_its_area_is_granted_again(self):
        rig = Rig(self)
        others = [rig.launch(f"other{index}") for index in range(3)]
        for other in others:
            other.ready()
        victim = rig.launch("victim", hold_flags=("grandchild",))
        ready = victim.ready()
        record = victim.held()
        self.assertTrue(alive(record["grandchild"]))
        waiter = rig.launch("waiter")
        until(lambda: waiter.row("waiting"), "a lease waiting for the area")
        os.kill(ready["helper_pid"], signal.SIGKILL)
        granted = waiter.ready()
        self.assertEqual(granted["area"], ready["area"])
        self.assertFalse(alive(record["grandchild"]), "the host granted the area while the run lived")
        lost = [row for row in rig.host_log("hold_lost") if row["area"] == ready["area"]]
        freed = [row for row in rig.host_log("freed") if row["area"] == ready["area"]]
        grants = [row for row in rig.host_log("granted") if row["area"] == ready["area"]]
        self.assertTrue(lost and freed)
        self.assertLessEqual(lost[0]["time"], freed[0]["time"])
        self.assertLessEqual(freed[0]["time"], grants[-1]["time"])
        self.assertNotEqual(victim.wait(), 0)
        for run in (*others, waiter):
            run.release()

    def test_07_when_the_host_dies_each_lease_ends_display_gone_and_the_next_starts_a_new_host(self):
        rig = Rig(self)
        runs = [rig.launch(f"lease{index}") for index in range(2)]
        ready = [run.ready() for run in runs]
        records = [run.held() for run in runs]
        host_pid = ready[0]["host_pid"]
        os.kill(host_pid, signal.SIGKILL)
        for run, record in zip(runs, records):
            self.assertEqual(run.wait(), background_launch.LEASE_ENDED_EXIT, run.text())
            self.assertIn("lease ended: display_gone", run.text())
            self.assertEqual(run.rows()[-1]["reason"], "display_gone")
            self.assertFalse(run.rows()[-1]["freed"])
            until(lambda: not alive(record["pid"]), "the command stopped")
        until(lambda: rig.events("remove"), "the old display removed")
        after = rig.launch("after", sys.executable, "-c", "pass")
        self.assertEqual(after.wait(), 0, after.text())
        self.assertNotEqual(after.row("ready")["host_pid"], host_pid)
        self.assertEqual(len(rig.events("create")), 2)

    def test_09_files_left_by_a_restart_are_not_a_host(self):
        rig = Rig(self)
        rig.state.mkdir(parents=True)
        where = display_host.paths(rig.state)
        where["lock"].write_text("")
        stale = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        stale.bind(str(where["socket"]))
        stale.close()
        where["uuid"].write_text(KNOWN_UUID + "\n")
        self.assertTrue(where["socket"].exists())
        run = rig.launch("after-restart", sys.executable, "-c", "pass")
        self.assertEqual(run.wait(), 0, run.text())

    def test_10_the_first_uuid_is_recorded_and_a_different_one_is_refused(self):
        rig = Rig(self)
        record = display_host.paths(rig.state)["uuid"]
        for attempt in range(2):
            run = rig.launch(f"same{attempt}", sys.executable, "-c", "pass")
            self.assertEqual(run.wait(), 0, run.text())
            self.assertEqual(record.read_text().strip(), KNOWN_UUID)
            # The host keeps its display; the stop command ends it so the next lease creates it again.
            self.assertEqual(rig.stop().returncode, 0)
            until(lambda: not alive(run.row("ready")["host_pid"]), "the host's exit")
        other = rig.launch("other", sys.executable, "-c", "pass",
                           env={"TEST_UUID": "AD884E06-38F2-4575-8815-C3F634AAF75A"})
        self.assertEqual(other.wait(), 75, other.text())
        deferred = other.row("deferred")
        self.assertEqual(deferred["reason"], "unexpected display UUID")
        self.assertEqual((deferred["recorded"], deferred["reported"]),
                         (KNOWN_UUID, "AD884E06-38F2-4575-8815-C3F634AAF75A"))
        self.assertIn("Update scripts/virtual_display.m", deferred["remedy"])
        self.assertIsNone(other.row("ready"))
        self.assertEqual(record.read_text().strip(), KNOWN_UUID)
        until(lambda: len(rig.events("remove")) == 3, "the refused display removed")

    def test_11_an_unanswered_display_query_creates_nothing(self):
        self.assertEqual(display_host.QUERY_TIMEOUT, 10)
        rig = Rig(self, TEST_HOST_QUERY_TIMEOUT="0.5", TEST_QUERY_SLEEP="5")
        run = rig.launch("wedged", sys.executable, "-c", "pass")
        self.assertEqual(run.wait(), 75, run.text())
        deferred = run.row("deferred")
        self.assertEqual(deferred["reason"], "display services are not answering")
        self.assertGreaterEqual(deferred["seconds"], 0.5)
        self.assertEqual(rig.events("create"), [])

    def test_12_a_simulated_fault_is_deferred_without_contacting_the_host(self):
        rig = Rig(self)
        for fault, operation in (("api", "resolve CGVirtualDisplay API"), ("mode", "applySettings")):
            with self.subTest(fault=fault):
                run = rig.launch(f"fault-{fault}", sys.executable, "-c", "pass",
                                 env={"THRUM_VIRTUAL_DISPLAY_FAULT": fault})
                self.assertEqual(run.wait(), 75, run.text())
                self.assertEqual(run.rows()[0]["operation"], operation)
                self.assertIsNone(run.row("ready"))
        self.assertFalse(rig.state.exists(), "a faulted lease reached the host")
        self.assertEqual(rig.events(), [])

    def test_13_a_protocol_mismatch_names_the_checkout_to_update(self):
        rig = Rig(self, TEST_HOST_PROTOCOL="99")
        run = rig.launch("mismatch", sys.executable, "-c", "pass")
        self.assertEqual(run.wait(), 75, run.text())
        deferred = run.row("deferred")
        self.assertEqual(deferred["reason"], "protocol mismatch")
        self.assertEqual((deferred["host_version"], deferred["lease_version"]), (99, display_host.PROTOCOL))
        self.assertEqual(deferred["host_checkout"], "test-host-checkout")
        self.assertIn("test-host-checkout", deferred["remedy"])
        self.assertIn(str(background_launch.CHECKOUT), deferred["remedy"])

    def test_14_the_area_rides_in_thrum_display_and_every_forwarder_passes_it_unchanged(self):
        rig = Rig(self)
        outer = rig.launch("outer")
        ready = outer.ready()
        record = outer.held()
        value = record["env"]["THRUM_DISPLAY"]
        self.assertEqual(value, f"Thrum Shared Display#area={ready['area']}:" +
                         ",".join(map(str, ready["area_rect"])))
        self.assertEqual(background_launch.parse_selector(value),
                         ("Thrum Shared Display", {"area": ready["area"], "rect": ready["area_rect"]}))
        # The lease sets no other variable for the area.
        self.assertEqual(set(background_launch.LEASE_KEYS),
                         {"THRUM_BACKGROUND", "THRUM_DISPLAY", background_launch.VIRTUAL_ID, background_launch.DEADLINE})
        # A child given only the three forwarded variables reuses the lease without asking the host.
        only = {"THRUM_BACKGROUND": "1", "THRUM_DISPLAY": value, background_launch.VIRTUAL_ID: str(FAKE_ID)}
        connections = len(rig.host_log("granted"))
        nested = rig.launch("nested", env=only)
        nested_record = nested.held()
        self.assertEqual(nested_record["env"]["THRUM_DISPLAY"], value)
        self.assertEqual(nested_record["env"][background_launch.VIRTUAL_ID], str(FAKE_ID))
        nested.release()
        self.assertEqual(nested.wait(), 0, nested.text())
        self.assertIsNone(nested.row("ready"))
        self.assertEqual(len(rig.host_log("granted")), connections)
        metadata = background_launch.display_metadata(only)
        self.assertEqual((metadata["display_name"], metadata["run_area"], metadata["area_rect"]),
                         ("Thrum Shared Display", ready["area"], ready["area_rect"]))
        with mock.patch.dict(os.environ, only, clear=False):
            self.assertEqual(background_launch.with_lease({})["THRUM_DISPLAY"], value)
            command = background_launch.open_background("Game.app", "--x")
        self.assertIn(f"THRUM_DISPLAY={value}", command)
        node = shutil.which("node")
        self.assertIsNotNone(node, "node runs scripts/background_launch.mjs")
        script = ("import {openBackground} from " + json.dumps((SCRIPTS_DIR / "background_launch.mjs").as_uri()) +
                  "; console.log(JSON.stringify(openBackground('Game.app')))")
        forwarded = json.loads(subprocess.check_output([node, "--input-type=module", "-e", script],
                                                       env={**rig.env, **only}, text=True))
        self.assertIn(f"THRUM_DISPLAY={value}", forwarded)
        self.assertIn(f"{background_launch.VIRTUAL_ID}={FAKE_ID}", forwarded)
        outer.release()
        self.assertEqual(outer.wait(), 0, outer.text())

    def test_17_the_games_repository_creates_no_display_and_leases_through_this_checkout(self):
        sys.path.insert(0, str(SCRIPTS_DIR))
        import game_gate
        repository = game_gate.games_repository(SCRIPTS_DIR.parent)
        if not (repository / ".git").exists():
            self.skipTest(f"the games are in a repository of their own, and none is at {repository}")
        revision = game_gate.git(repository, "rev-parse", "HEAD")
        named = subprocess.run(["git", "-C", str(repository), "grep", "-l", "CGVirtualDisplay", revision],
                               capture_output=True, text=True)
        self.assertEqual(named.returncode, 1, named.stdout)
        tracked = game_gate.git(repository, "ls-tree", "-r", "--name-only", revision).splitlines()
        for gone in ("v1-game/scripts/virtual_display.m", "v1-game/scripts/background_launch.py"):
            self.assertNotIn(gone, tracked)
        # Stage the checked-out revision as game_gate.py does: the game beside a `thrum` link to this checkout.
        with tempfile.TemporaryDirectory(prefix="wp10-games-") as directory:
            stage = Path(directory)
            (stage / "thrum").symlink_to(SCRIPTS_DIR.parent, target_is_directory=True)
            detached = stage / "thrum-games"
            detached.mkdir()
            archive = subprocess.run(["git", "-C", str(repository), "archive", revision, "v1-game/scripts"],
                                     capture_output=True, check=True).stdout
            subprocess.run(["tar", "-x", "-C", str(detached)], input=archive, check=True)
            probe = ("import sys; sys.path.insert(0, sys.argv[1]); import game, showcase_frames, inspect; "
                     "src = inspect.getsource(showcase_frames.mac_window); "
                     "assert 'engine_launcher()' in src and 'background_launch.virtual_display' in src, src; "
                     "print(game.background_launch.__file__)")
            loaded = subprocess.run([sys.executable, "-c", probe, str(detached / "v1-game/scripts")],
                                    capture_output=True, text=True, env={**os.environ, "PYTHONDONTWRITEBYTECODE": "1"})
        self.assertEqual(loaded.returncode, 0, loaded.stderr)
        self.assertEqual(Path(loaded.stdout.strip()).resolve(), (SCRIPTS_DIR / "background_launch.py").resolve())


class DisplayBudgetTests(unittest.TestCase):
    """WP11.1: the display is kept for the boot, creations are counted and budgeted, and a busy ColorSync
    refuses a creation. Allocation, the boot time and the reading are faked, in each test's own state."""

    def test_01_with_no_lease_held_the_host_keeps_its_display_well_past_the_old_idle_minute(self):
        self.assertFalse(hasattr(display_host, "IDLE"), "the host still has an idle time")
        import inspect
        serve = inspect.getsource(display_host.Host.serve)
        self.assertIn("select(0.05 if self.stopping else None)", serve)
        # The host's clock runs 100 times faster: 2.5 s here is over four minutes for the host.
        rig = Rig(self, TEST_CLOCK_SCALE="100")
        first = rig.launch("first", sys.executable, "-c", "pass")
        self.assertEqual(first.wait(), 0, first.text())
        host_pid = first.row("ready")["host_pid"]
        display_pid = rig.events("create")[0]["pid"]
        time.sleep(2.5)
        self.assertTrue(alive(host_pid), "the host exited with no lease held")
        self.assertTrue(alive(display_pid), "the display was removed with no lease held")
        self.assertEqual(rig.events("remove"), [])
        self.assertEqual([row for row in rig.host_log() if row["event"] in ("idle_exit", "exit")], [])
        self.assertEqual(assertions_owned_by([host_pid, display_pid]), [])
        status = rig.report()
        self.assertEqual((status["host_pid"], status["display_id"]), (host_pid, FAKE_ID))

    def test_02_leases_apart_and_together_are_granted_by_one_host_with_one_creation(self):
        rig = Rig(self, TEST_CLOCK_SCALE="100")
        hosts = set()
        for index in range(3):
            run = rig.launch(f"apart{index}", sys.executable, "-c", "pass")
            self.assertEqual(run.wait(), 0, run.text())
            hosts.add(run.row("ready")["host_pid"])
            time.sleep(1.0)  # 100 s of the host's clock, more than WP10's idle minute
        together = [rig.launch(f"together{index}") for index in range(4)]
        for run in together:
            hosts.add(run.ready()["host_pid"])
        for run in together:
            run.release()
        for run in together:
            self.assertEqual(run.wait(), 0, run.text())
        self.assertEqual(len(hosts), 1, hosts)
        self.assertEqual(len(rig.events("create")), 1)
        self.assertEqual(len(rig.creations()["creations"]), 1)
        self.assertEqual(rig.creations()["boot"], FAKE_BOOT)

    def test_03_a_creation_is_counted_before_it_starts_even_when_it_fails_or_kills_the_host(self):
        rig = Rig(self, TEST_DISPLAY_FAIL="refuse")
        run = rig.launch("refused", sys.executable, "-c", "pass")
        self.assertEqual(run.wait(), 75, run.text())
        self.assertEqual(run.row("deferred")["operation"], "applySettings")
        record = rig.creations()
        self.assertEqual(len(record["creations"]), 1)
        self.assertLess(record["creations"][0]["time"], rig.events("create")[0]["t"])
        # A creation that kills its host is counted too. Since WP12 the lease that waited starts no further
        # host (test_host_failure_05); a later lease's host creates the display and counts again.
        rig = Rig(self, TEST_DISPLAY_FAIL="kill-host")
        run = rig.launch("killer", sys.executable, "-c", "pass")
        self.assertEqual(run.wait(), 75, run.text())
        later = rig.launch("later", sys.executable, "-c", "pass")
        self.assertEqual(later.wait(), 0, later.text())
        killed = rig.events("kill_host")[0]["host"]
        record = rig.creations()["creations"]
        self.assertEqual([row["host_pid"] for row in record], [killed, later.row("ready")["host_pid"]])
        self.assertEqual(len(rig.events("create")), 2)

    def test_04_with_the_budget_spent_a_new_host_creates_nothing_and_names_the_remedy(self):
        self.assertEqual(display_host.CREATION_BUDGET, 5)
        rig = Rig(self)
        rig.write_creations(5)
        runs = [rig.launch(f"lease{index}") for index in range(2)]
        for run in runs:
            self.assertEqual(run.wait(), 75, run.text())
            deferred = run.row("deferred")
            self.assertEqual((deferred["reason"], deferred["budget"], deferred["creations"]),
                             ("display creation budget spent", 5, 5), deferred)
            self.assertIn("Restart the Mac", deferred["remedy"])
            self.assertIsNone(rig.record(run.name), "the command started")
        self.assertEqual(rig.events("create"), [])
        self.assertEqual(rig.events("reading"), [], "a spent budget needs no reading")
        self.assertEqual(len(rig.creations()["creations"]), 5)

    def test_05_creations_recorded_under_an_earlier_boot_are_not_counted(self):
        rig = Rig(self)
        rig.write_creations(5, boot="999999999.000001")
        run = rig.launch("new-boot", sys.executable, "-c", "pass")
        self.assertEqual(run.wait(), 0, run.text())
        record = rig.creations()
        self.assertEqual((record["boot"], len(record["creations"])), (FAKE_BOOT, 1))

    def test_06_a_record_that_cannot_be_read_is_a_spent_budget_naming_the_file(self):
        for label, write in (("garbled", lambda path: path.write_text("{not json")),
                             ("wrong shape", lambda path: path.write_text('{"boot": 1}')),
                             ("unreadable", lambda path: (path.write_text("{}"), path.chmod(0)))):
            with self.subTest(record=label):
                rig = Rig(self)
                rig.state.mkdir(parents=True)
                path = display_host.paths(rig.state)["record"]
                write(path)
                before = path.stat()
                run = rig.launch("lease", sys.executable, "-c", "pass")
                self.assertEqual(run.wait(), 75, run.text())
                deferred = run.row("deferred")
                self.assertEqual(deferred["reason"], "creation record unreadable")
                self.assertEqual(deferred["file"], str(path))
                self.assertIn(str(path), deferred["remedy"])
                self.assertEqual(rig.events("create"), [])
                after = path.stat()
                self.assertEqual((before.st_size, before.st_mtime_ns), (after.st_size, after.st_mtime_ns))
                path.chmod(0o600)

    def test_07_no_argument_environment_variable_or_file_raises_the_budget_or_skips_the_record(self):
        source = (SCRIPTS_DIR / "display_host.py").read_text()
        self.assertEqual(re.findall(r"^CREATION_BUDGET\s*=.*$", source, re.MULTILINE), ["CREATION_BUDGET = 5"])
        self.assertEqual(len(re.findall(r"\bCREATION_BUDGET\s*=", source)), 1)
        for forbidden in ("os.environ", "getenv"):
            self.assertNotIn(forbidden, source)
        launcher = (SCRIPTS_DIR / "background_launch.py").read_text()
        self.assertNotIn("CREATION_BUDGET", launcher)
        rig = Rig(self)
        rig.write_creations(5, budget=99, skip_record=True)
        help_text = subprocess.run([sys.executable, str(SCRIPTS_DIR / "display_host.py"), "--help"],
                                   capture_output=True, text=True).stdout
        self.assertNotRegex(help_text, r"budget|skip|record|force")
        unknown = rig.host("--budget", "99")
        self.assertNotEqual(unknown.wait(timeout=10), 0)
        tries = {"THRUM_DISPLAY_BUDGET": "99", "THRUM_CREATION_BUDGET": "99", "CREATION_BUDGET": "99",
                 "THRUM_SKIP_DISPLAY_BUDGET": "1", "THRUM_DISPLAY_FORCE": "1"}
        run = rig.launch("forced", sys.executable, "-c", "pass", env=tries)
        self.assertEqual(run.wait(), 75, run.text())
        self.assertEqual(run.row("deferred")["reason"], "display creation budget spent")
        self.assertEqual(rig.events("create"), [])
        # The helper's display mode refuses any creation the host's record does not count, whatever starts it.
        source = (SCRIPTS_DIR / "virtual_display.m").read_text()
        self.assertIn("static const NSUInteger kCreationBudget = 5;", source)
        # The check is the display mode's own, run through the `counted` mode, which creates nothing.
        binary = helper_binary()
        boot = display_host.boot_id()
        mine = {"host_pid": os.getpid()}
        with tempfile.TemporaryDirectory(dir="/tmp") as tmp:
            state = Path(tmp)
            for label, lock_name, record, why in (
                    ("counted", "display.lock", {"boot": boot, "creations": [mine] * 5}, None),
                    ("over budget", "display.lock", {"boot": boot, "creations": [mine] * 6}, "budget is spent"),
                    ("earlier boot", "display.lock", {"boot": "1.000001", "creations": [mine]}, "another boot"),
                    ("another host", "display.lock", {"boot": boot, "creations": [{"host_pid": 1}]}, "not counted by"),
                    ("no creation", "display.lock", {"boot": boot, "creations": []}, "counts no creation"),
                    ("garbled", "display.lock", "{", "cannot be read"),
                    ("no record", "display.lock", None, "no record"),
                    ("WP10's lock", "host.lock", {"boot": boot, "creations": [mine]}, "not the display host's lock")):
                with self.subTest(helper=label):
                    path = state / "creations.json"
                    if record is None:
                        path.unlink(missing_ok=True)
                    else:
                        path.write_text(record if isinstance(record, str) else json.dumps(record))
                    lock = os.open(state / lock_name, os.O_CREAT | os.O_RDWR, 0o600)
                    try:
                        result = subprocess.run([binary, "counted", str(lock)], capture_output=True, text=True,
                                                stdin=subprocess.DEVNULL, pass_fds=(lock,), timeout=10)
                    finally:
                        os.close(lock)
                    answer = json.loads(result.stdout)
                    if why is None:
                        self.assertEqual((result.returncode, answer), (0, {"counted": True}))
                    else:
                        self.assertEqual((result.returncode, answer["counted"]), (1, False), answer)
                        self.assertIn(why, answer["why"])
            # The display mode itself refuses before it creates; this record fails two checks at once.
            (state / "creations.json").write_text(json.dumps({"boot": "1.000001", "creations": [{"host_pid": 1}]}))
            lock = os.open(state / "display.lock", os.O_CREAT | os.O_RDWR, 0o600)
            try:
                fcntl.flock(lock, fcntl.LOCK_EX)
                result = subprocess.run([binary, "display", str(lock)], capture_output=True, text=True,
                                        stdin=subprocess.DEVNULL, pass_fds=(lock,), timeout=10)
            finally:
                os.close(lock)
            self.assertEqual((result.returncode, result.stdout), (64, ""), result)
            self.assertIn("does not count this creation", result.stderr)
        display = source[source.index("static int display(int argc"):source.index("static int describe(void)")]
        self.assertLess(display.index("counted_creation(lock)"), display.index("NSClassFromString"))

    def test_08_a_busy_or_unknown_colorsync_reading_creates_nothing(self):
        threshold = display_host.READING_THRESHOLD
        for value in (f"{threshold}", f"{threshold * 3}"):
            with self.subTest(reading=value):
                rig = Rig(self, TEST_READING=value)
                runs = [rig.launch(f"lease{index}") for index in range(2)]
                for run in runs:
                    self.assertEqual(run.wait(), 75, run.text())
                    deferred = run.row("deferred")
                    self.assertEqual((deferred["reason"], deferred["reading"], deferred["threshold"]),
                                     ("ColorSync daemons overloaded", float(value), threshold), deferred)
                    self.assertIn("Restart the Mac", deferred["remedy"])
                    self.assertIsNone(rig.record(run.name))
                self.assertEqual(rig.events("create"), [])
                record = rig.creations()
                self.assertEqual(record["creations"], [])
                self.assertEqual(record["last_reading"]["value"], float(value))
        rig = Rig(self, TEST_READING="unavailable")
        run = rig.launch("unknown", sys.executable, "-c", "pass")
        self.assertEqual(run.wait(), 75, run.text())
        deferred = run.row("deferred")
        self.assertEqual(deferred["reason"], "ColorSync reading unavailable")
        self.assertIn("faked", deferred["why"])
        self.assertEqual(rig.events("create"), [])

    def test_09_a_lease_to_a_host_with_the_display_is_granted_whatever_the_count_and_reading(self):
        rig = Rig(self)
        reading = rig.dir / "reading"
        reading.write_text("0.4")
        rig.env["TEST_READING_FILE"] = str(reading)
        first = rig.launch("first", sys.executable, "-c", "pass")
        self.assertEqual(first.wait(), 0, first.text())
        reading.write_text("50")
        record = rig.creations()
        record["creations"] = record["creations"] * 5
        display_host.paths(rig.state)["record"].write_text(json.dumps(record))
        second = rig.launch("second", sys.executable, "-c", "pass")
        self.assertEqual(second.wait(), 0, second.text())
        self.assertEqual(second.row("ready")["host_pid"], first.row("ready")["host_pid"])
        self.assertEqual(second.row("ready")["creations"], 5)
        self.assertEqual(len(rig.events("create")), 1)
        self.assertEqual(len(rig.events("reading")), 1)

    def test_10_a_refusing_host_answers_the_waiting_leases_exits_and_nothing_starts_another(self):
        rig = Rig(self)
        rig.write_creations(5)
        runs = [rig.launch(f"lease{index}") for index in range(3)]
        for run in runs:
            self.assertEqual(run.wait(), 75, run.text())
            self.assertEqual(run.row("deferred")["reason"], "display creation budget spent")
        started = rig.host_pids()
        self.assertLessEqual(len(started), len(runs))
        until(lambda: not any(alive(pid) for pid in started), "the refusing hosts' exit", seconds=10)
        time.sleep(2)
        self.assertEqual(rig.host_pids(), started, "a host started with no lease asking")
        self.assertTrue(rig.host_log("refused"))
        # A new lease asks again, and is refused again.
        again = rig.launch("again", sys.executable, "-c", "pass")
        self.assertEqual(again.wait(), 75, again.text())
        self.assertGreater(len(rig.host_pids()), len(started))
        self.assertEqual(rig.events("create"), [])

    def test_11_a_lease_of_another_protocol_is_refused_naming_the_stop_command_and_the_host_is_untouched(self):
        rig = Rig(self, TEST_HOST_PROTOCOL="99")
        host = rig.host()
        until(lambda: rig.events("create") and rig.status(), "the other protocol's host and display")
        run = rig.launch("mismatch", sys.executable, "-c", "pass")
        self.assertEqual(run.wait(), 75, run.text())
        deferred = run.row("deferred")
        self.assertEqual((deferred["reason"], deferred["host_version"], deferred["lease_version"]),
                         ("protocol mismatch", 99, display_host.PROTOCOL))
        self.assertEqual(deferred["stop_command"], display_host.STOP_COMMAND)
        self.assertIn(display_host.STOP_COMMAND, deferred["remedy"])
        self.assertIsNone(rig.record("mismatch"))
        time.sleep(.5)
        self.assertIsNone(host.poll())
        self.assertEqual(rig.status()["host_pid"], host.pid)
        self.assertEqual((len(rig.events("create")), rig.events("remove")), (1, []))

    def test_12_the_stop_command_is_refused_while_a_lease_is_held_and_otherwise_ends_the_host(self):
        rig = Rig(self)
        held = rig.launch("held")
        host_pid = held.ready()["host_pid"]
        refused = rig.stop()
        self.assertEqual(refused.returncode, 1, refused)
        answer = json.loads(refused.stdout)
        self.assertEqual((answer["result"], answer["reason"]), ("refused", "a lease is held"))
        self.assertTrue(alive(host_pid))
        self.assertEqual(rig.events("remove"), [])
        held.release()
        self.assertEqual(held.wait(), 0, held.text())
        stopped = rig.stop()
        self.assertEqual(stopped.returncode, 0, stopped)
        answer = json.loads(stopped.stdout)
        self.assertEqual(answer["result"], "stopping")
        self.assertIn("spends one creation", answer["note"])
        until(lambda: not alive(host_pid), "the stopped host's exit")
        self.assertEqual(len(rig.events("remove")), 1)
        after = rig.launch("after", sys.executable, "-c", "pass")
        self.assertEqual(after.wait(), 0, after.text())
        self.assertNotEqual(after.row("ready")["host_pid"], host_pid)
        self.assertEqual(len(rig.creations()["creations"]), 2)
        self.assertEqual(json.loads(rig.stop().stdout)["result"], "stopping")

    def test_13_the_status_report_gives_the_count_budget_reading_and_the_hosts_checkout_and_commit(self):
        rig = Rig(self)
        idle = rig.report()
        self.assertEqual((idle["host_pid"], idle["creations"], idle["budget"]), (None, 0, 5))
        checkout = str(SCRIPTS_DIR.parent)
        host = rig.host("--checkout", checkout)
        until(lambda: rig.status(), "the host")
        report = rig.report()
        commit = subprocess.check_output(["git", "-C", checkout, "rev-parse", "HEAD"], text=True).strip()
        self.assertEqual((report["host_pid"], report["checkout"], report["commit"]), (host.pid, checkout, commit))
        self.assertEqual((report["creations"], report["budget"], report["boot"]), (1, 5, FAKE_BOOT))
        self.assertEqual(report["last_reading"]["value"], 0.4)
        self.assertEqual(report["last_reading"]["threshold"], display_host.READING_THRESHOLD)
        run = rig.launch("lease", sys.executable, "-c", "pass")
        self.assertEqual(run.wait(), 0, run.text())
        ready = run.row("ready")
        self.assertEqual((ready["creations"], ready["budget"], ready["host_commit"]), (1, 5, commit))

    def test_16_the_threshold_is_the_reading_a_spent_budget_would_give(self):
        readings = json.loads(READINGS.read_text())
        rows = {row["reading"]: row for row in readings["readings"]}
        before, one, overloaded = (rows[name]["value"] for name in ("healthy, no creation", "healthy, one creation",
                                                                    "overloaded"))
        self.assertTrue(None not in (before, one, overloaded), f"a tracked reading is not measured yet: {READINGS}")
        self.assertEqual(readings["unit"], display_host.READING_UNIT)
        expected = before + display_host.CREATION_BUDGET * (one - before)
        self.assertAlmostEqual(display_host.READING_THRESHOLD, round(expected, 2), places=2)
        self.assertLess(display_host.READING_THRESHOLD, overloaded)
        self.assertGreaterEqual(display_host.CREATION_BUDGET, 3)

    def test_17_the_boot_is_named_by_its_session_uuid_and_a_drifted_boot_time_record_still_counts(self):
        # macOS moves kern.boottime by fractions of a second within a boot when it corrects the clock.
        boot = display_host.boot_id()
        self.assertRegex(boot, r"^[0-9A-F]{8}-[0-9A-F]{4}-[0-9A-F]{4}-[0-9A-F]{4}-[0-9A-F]{12}$")
        self.assertEqual(display_host.boot_id(), boot)
        now = display_host.boot_time()
        mine = {"host_pid": os.getpid()}
        with tempfile.TemporaryDirectory(dir="/tmp") as tmp:
            state = Path(tmp)
            record = state / "creations.json"
            for label, recorded, counted in (("this boot", boot, 2), ("drifted boot time", f"{now - 0.076:.6f}", 2),
                                             ("an earlier boot's time", f"{now - 86400:.6f}", 0),
                                             ("another boot", "00000000-0000-4000-8000-000000000002", 0)):
                with self.subTest(record=label):
                    record.write_text(json.dumps({"boot": recorded, "creations": [mine, mine]}))
                    self.assertEqual(len(display_host.read_record(state, boot)["creations"]), counted)
                    self.assertEqual(display_host.record_status(state, boot)["creations"], counted)


class HostFailureTests(unittest.TestCase):
    """WP12: every way to spend a creation is counted and a failure is reported once. Allocation, the boot
    and the reading are faked, in each test's own state folder; no case creates a display."""

    def deferred_of(self, rig, run):
        self.assertEqual(run.wait(), 75, run.text())
        deferred = [row for row in run.rows() if row.get("result") == "deferred"]
        self.assertEqual(len(deferred), 1, run.text())
        self.assertEqual(deferred[0]["host_log"], str(display_host.paths(rig.state)["log"]))
        self.assertIsNone(rig.record(run.name), "the command started")
        return deferred[0]

    def count(self, rig):
        return len(rig.creations()["creations"])

    def test_host_failure_01_to_04_and_07_a_failed_host_is_a_recorded_refusal_and_is_not_started_again(self):
        cases = (
            ("screens exits nonzero", {"TEST_SCREENS_FAIL": "nonzero", "TEST_SCREENS_FAIL_FROM": "2"},
             "the screens helper exited 3", "CGGetOnlineDisplayList failed"),
            ("screens output does not parse", {"TEST_SCREENS_FAIL": "garbage", "TEST_SCREENS_FAIL_FROM": "2"},
             "the screens helper's output did not parse", None),
            ("display child output does not parse", {"TEST_DISPLAY_FAIL": "garbage"},
             "the display child's output did not parse", "fake display child: something went wrong"))
        for label, env, reason, error_output in cases:
            with self.subTest(case=label):
                rig = Rig(self, **env)
                run = rig.launch("lease", sys.executable, "-c", "pass")
                deferred = self.deferred_of(rig, run)
                self.assertEqual(deferred["reason"], reason, deferred)
                self.assertIn("remedy", deferred)
                # (4) The failure followed a counted creation: the count is one and no further host started.
                self.assertEqual(self.count(rig), 1)
                self.assertEqual(len(rig.events("host_process")), 1, rig.events("host_process"))
                self.assertEqual(len(rig.events("create")), 1)
                record = rig.creations()
                self.assertEqual(record["last_refusal"]["reason"], reason)
                self.assertNotIn("held_refusal", record, "a failure that may not recur is not held")
                refused = rig.host_log("refused")
                self.assertEqual([row["reason"] for row in refused], [reason])
                # (7) The host's error output is in its log.
                if error_output:
                    stderr = " ".join(row["text"] for row in rig.host_log("stderr"))
                    self.assertIn(error_output, stderr)
                exits = until(lambda: rig.host_log("exit"), "the refusing host's exit", seconds=10)
                self.assertEqual([row["outcome"] for row in exits], ["refused"])
        # Before the creation is counted the same failure is reported once, with nothing counted.
        rig = Rig(self, TEST_SCREENS_FAIL="nonzero")
        deferred = self.deferred_of(rig, rig.launch("early", sys.executable, "-c", "pass"))
        self.assertEqual(deferred["reason"], "the screens helper exited 3")
        self.assertEqual((self.count(rig), len(rig.events("host_process")), rig.events("create")), (0, 1, []))

    def test_host_failure_before_listening_is_recorded_and_never_retried(self):
        for case, blocked_write in (("legacy lock", False), ("helper copy", False), ("helper copy", True)):
            with self.subTest(case=case, blocked_write=blocked_write):
                rig = Rig(self, TEST_HOST_SETUP_FAIL=case)
                if blocked_write:
                    (rig.state / "creations.json.partial").mkdir(parents=True)
                row = self.deferred_of(rig, rig.launch("setup", sys.executable, "-c", "pass"))
                self.assertIn(f"injected host setup failure: {case}", row["reason"])
                self.assertEqual(len(rig.events("host_process")), 1)
                self.assertEqual(rig.events("create"), [])
                self.assertEqual([entry["reason"] for entry in rig.host_log("refused")], [row["reason"]])
                self.assertTrue(any("OSError: injected host setup failure" in entry["text"]
                                    for entry in rig.host_log("stderr")))
                self.assertEqual(self.count(rig) if rig.creations() is not None else 0, 0)
                if not blocked_write:
                    self.assertEqual(rig.creations()["last_refusal"]["reason"], row["reason"])

    def test_host_failure_opening_the_lock_reports_its_cause_in_the_log(self):
        rig = Rig(self)
        lock = display_host.paths(rig.state)["lock"]
        lock.mkdir(parents=True)
        row = self.deferred_of(rig, rig.launch("lock-error", sys.executable, "-c", "pass"))
        self.assertIn("IsADirectoryError", row["reason"])
        self.assertIn(str(lock), row["reason"])
        self.assertEqual(len(rig.events("host_process")), 1)
        self.assertEqual(rig.events("create"), [])
        self.assertIsNone(rig.creations())
        self.assertEqual([entry["reason"] for entry in rig.host_log("refused")], [row["reason"]])

    def test_host_failure_a_silent_exit_before_counting_is_never_retried(self):
        rig = Rig(self, TEST_HOST_SETUP_FAIL="silent")
        row = self.deferred_of(rig, rig.launch("silent", sys.executable, "-c", "pass"))
        self.assertEqual((row["reason"], row["host_exit"]), ("the display host ended without answering", 42))
        self.assertEqual(len(rig.events("host_process")), 1)
        self.assertIsNone(rig.creations())
        self.assertEqual(rig.events("create"), [])

    def test_host_failure_a_live_unrelated_pid_in_a_free_lock_does_not_prevent_startup(self):
        rig = Rig(self)
        rig.state.mkdir()
        display_host.paths(rig.state)["lock"].write_text(f"{os.getpid()}\n")
        run = rig.launch("stale", sys.executable, "-c", "pass")
        run.ready(seconds=8)
        self.assertEqual(run.wait(), 0, run.text())
        self.assertNotEqual(run.row("ready")["host_pid"], os.getpid())
        self.assertEqual((self.count(rig), len(rig.events("host_process")), len(rig.events("create"))), (1, 1, 1))

    def test_host_failure_05_a_killed_host_defers_the_waiting_lease_and_a_later_lease_starts_a_new_host(self):
        rig = Rig(self, TEST_DISPLAY_FAIL="kill-host")
        run = rig.launch("waiting", sys.executable, "-c", "pass")
        deferred = self.deferred_of(rig, run)
        killed = rig.events("kill_host")[0]["host"]
        self.assertEqual(deferred["reason"], "the display host ended after counting a creation and recorded no reason")
        self.assertEqual(deferred["counted_by"], [killed])
        self.assertEqual(self.count(rig), 1)
        self.assertEqual(len(rig.events("host_process")), 1)
        later = rig.launch("later", sys.executable, "-c", "pass")
        self.assertEqual(later.wait(), 0, later.text())
        self.assertNotEqual(later.row("ready")["host_pid"], killed)
        self.assertEqual(self.count(rig), 2)
        self.assertEqual(rig.creations()["creations"][-1]["host_pid"], later.row("ready")["host_pid"])

    def test_host_failure_06_leases_started_together_wait_for_the_one_host_that_wins_the_start_race(self):
        for attempt in range(3):
            with self.subTest(attempt=attempt):
                rig = Rig(self)
                runs = [rig.launch(f"together{index}") for index in range(3)]
                hosts = {run.ready()["host_pid"] for run in runs}
                for run in runs:
                    run.release()
                for run in runs:
                    self.assertEqual(run.wait(), 0, run.text())
                    self.assertNotIn("did not answer", run.text())
                self.assertEqual(len(hosts), 1, hosts)
                self.assertEqual(rig.host_pids(), hosts)
                self.assertEqual(self.count(rig), 1)
                self.assertEqual(len(rig.events("create")), 1)

    def test_held_refusal_a_refusal_that_will_recur_costs_one_creation_for_the_boot(self):
        other = "AD884E06-38F2-4575-8815-C3F634AAF75A"
        for label, env, reason, remedy in (
                ("another display identity", {"TEST_UUID": other}, "unexpected display UUID",
                 "Update scripts/virtual_display.m"),
                ("the display child's deferral", {"TEST_DISPLAY_FAIL": "refuse"},
                 "the display child deferred: applySettings", "CGVirtualDisplay")):
            with self.subTest(case=label):
                rig = Rig(self, **env)
                rig.state.mkdir(parents=True)
                display_host.paths(rig.state)["uuid"].write_text(KNOWN_UUID + "\n")
                first = self.deferred_of(rig, rig.launch("first", sys.executable, "-c", "pass"))
                self.assertEqual(first["reason"], reason)
                self.assertIn(display_host.REMEDY_HELD, first["remedy"])
                self.hosts_gone(rig)
                held = rig.creations()["held_refusal"]
                self.assertEqual(held["reason"], reason)
                for index in range(3):
                    deferred = self.deferred_of(rig, rig.launch(f"again{index}", sys.executable, "-c", "pass"))
                    self.assertEqual((deferred["reason"], deferred["held"]), (reason, True))
                    self.assertIn(remedy, deferred["remedy"])
                    self.assertIn(display_host.REMEDY_HELD, deferred["remedy"])
                    self.hosts_gone(rig)
                self.assertEqual(len(rig.events("create")), 1)
                self.assertEqual(self.count(rig), 1)
                self.assertEqual(rig.events("reading")[1:], [], "a held refusal needs no reading")
                self.assertEqual(display_host.paths(rig.state)["uuid"].read_text().strip(), KNOWN_UUID)
                # A new boot clears the held refusal.
                new_boot = "00000000-0000-4000-8000-000000000009"
                after = rig.launch("new-boot", sys.executable, "-c", "pass",
                                   env={"TEST_BOOT": new_boot, "TEST_UUID": KNOWN_UUID, "TEST_DISPLAY_FAIL": ""})
                self.assertEqual(after.wait(), 0, after.text())
                record = rig.creations()
                self.assertEqual((record["boot"], len(record["creations"])), (new_boot, 1))
                self.assertNotIn("held_refusal", record)

    def test_held_refusal_is_not_taken_for_a_display_that_did_not_appear_in_time(self):
        rig = Rig(self, TEST_DISPLAY_FAIL="slow", TEST_HOST_DISPLAY_READY_TIMEOUT="0.5")
        deferred = self.deferred_of(rig, rig.launch("slow", sys.executable, "-c", "pass"))
        self.assertEqual(deferred["reason"], "the display did not appear in time")
        self.assertNotIn("held_refusal", rig.creations())
        self.hosts_gone(rig)
        run = rig.launch("next", sys.executable, "-c", "pass", env={"TEST_DISPLAY_FAIL": ""})
        self.assertEqual(run.wait(), 0, run.text())
        self.assertEqual((self.count(rig), len(rig.events("create"))), (2, 2))

    def hosts_gone(self, rig):
        """A refusing host answers leases for a short linger; a later lease is one that comes after it."""
        until(lambda: not any(alive(pid) for pid in rig.host_pids()), "the refusing host's exit", seconds=10)

    def stop_host(self, rig, pid):
        self.assertEqual(rig.stop().returncode, 0)
        until(lambda: not alive(pid), "the host's exit")

    def test_gate_values_1_a_lease_lowers_a_running_hosts_threshold_for_the_next_creation(self):
        self.assertEqual(display_host.READING_THRESHOLD, 1.39)
        loose = {"TEST_HOST_READING_THRESHOLD": "2.37"}
        rig = Rig(self)
        host = rig.host(env=loose)
        until(lambda: rig.status(), "the 2.37 host")
        self.assertEqual(rig.report()["threshold"], 2.37)
        lease = rig.launch("tight", sys.executable, "-c", "pass")
        self.assertEqual(lease.wait(), 0, lease.text())
        report = rig.report()
        self.assertEqual(report["threshold"], 1.39)
        self.assertEqual(report["threshold_from"]["source"], "a lease")
        self.stop_host(rig, host.pid)
        # The next creation, by a host of the 2.37 checkout asked by a lease of that checkout, at a reading of 1.5.
        run = rig.launch("next", sys.executable, "-c", "pass",
                         env={**loose, "TEST_LEASE_THRESHOLD": "2.37", "TEST_READING": "1.5"})
        deferred = self.deferred_of(rig, run)
        self.assertEqual((deferred["reason"], deferred["reading"], deferred["threshold"]),
                         ("ColorSync daemons overloaded", 1.5, 1.39))
        self.assertEqual(deferred["threshold_from"]["source"], "a lease")
        self.assertEqual((self.count(rig), len(rig.events("create"))), (1, 1))

    def test_gate_values_2_a_lease_lowers_a_running_hosts_budget_and_the_fourth_creation_is_refused(self):
        rig = Rig(self)
        rig.write_creations(2)
        host = rig.host()
        until(lambda: rig.status(), "the budget-5 host")
        self.assertEqual((rig.report()["budget"], self.count(rig)), (5, 3))
        lease = rig.launch("tight", sys.executable, "-c", "pass", env={"TEST_LEASE_BUDGET": "3"})
        self.assertEqual(lease.wait(), 0, lease.text())
        self.assertEqual(rig.report()["budget"], 3)
        self.stop_host(rig, host.pid)
        deferred = self.deferred_of(rig, rig.launch("fourth", sys.executable, "-c", "pass"))
        self.assertEqual((deferred["reason"], deferred["budget"], deferred["creations"]),
                         ("display creation budget spent", 3, 3))
        self.assertEqual(deferred["budget_from"]["source"], "a lease")
        self.assertEqual((self.count(rig), len(rig.events("create"))), (3, 1))

    def test_gate_values_3_and_4_a_looser_statement_changes_nothing_and_the_status_names_each_source(self):
        rig = Rig(self)
        idle = rig.report()
        self.assertEqual((idle["budget"], idle["threshold"]), (5, 1.39))
        self.assertEqual(idle["budget_from"], {"source": "this checkout's code"})
        self.assertEqual(idle["threshold_from"], {"source": "this checkout's code"})
        first = rig.launch("first", sys.executable, "-c", "pass")
        self.assertEqual(first.wait(), 0, first.text())
        saved = rig.creations()["gate"]
        for label, env in (("larger budget", {"TEST_LEASE_BUDGET": "50"}),
                           ("higher threshold", {"TEST_LEASE_THRESHOLD": "9.5"}),
                           ("both", {"TEST_LEASE_BUDGET": "50", "TEST_LEASE_THRESHOLD": "9.5"})):
            with self.subTest(statement=label):
                run = rig.launch(label.replace(" ", "-"), sys.executable, "-c", "pass", env=env)
                self.assertEqual(run.wait(), 0, run.text())
                report = rig.report()
                self.assertEqual((report["budget"], report["threshold"]), (5, 1.39))
                self.assertEqual(report["budget_from"]["source"], "the host's code")
                self.assertEqual(report["threshold_from"]["source"], "the host's code")
                self.assertEqual(rig.creations()["gate"], saved)
        # Stated values that are not numbers of the right kind change nothing either.
        host = display_host.Host(rig.state, None, "test")
        with mock.patch.object(display_host, "boot_id", return_value=FAKE_BOOT):
            for bad in ({"budget": True, "threshold": "0.1"}, {"budget": 2.5, "threshold": None}, {"budget": -1},
                        {"threshold": float("nan")}, {"threshold": -0.5}):
                host.tighten(bad)
                self.assertEqual(rig.creations()["gate"], saved, bad)
        lowered = rig.launch("lowered", sys.executable, "-c", "pass",
                             env={"TEST_LEASE_BUDGET": "4", "TEST_LEASE_THRESHOLD": "1.2"})
        self.assertEqual(lowered.wait(), 0, lowered.text())
        report = rig.report()
        self.assertEqual((report["budget"], report["threshold"]), (4, 1.2))
        for key in ("budget_from", "threshold_from"):
            self.assertEqual(report[key]["source"], "a lease")
            self.assertEqual(report[key]["checkout"], str(SCRIPTS_DIR.parent))
        self.assertEqual(lowered.row("ready")["budget"], 4)
        self.assertEqual(lowered.row("ready")["threshold"], 1.2)
        self.stop_host(rig, first.row("ready")["host_pid"])
        # With no host running, the boot's record still holds the lowered values (the status command reads
        # the real boot, so the faked boot's record is read here directly).
        idle = display_host.record_status(rig.state, FAKE_BOOT)
        self.assertEqual((idle["budget"], idle["threshold"]), (4, 1.2))
        self.assertEqual(idle["budget_from"]["source"], "a lease")

    def test_gate_values_equal_lease_survives_host_replacement_for_both_limits(self):
        for label, count, reason in (("load", 0, "ColorSync daemons overloaded"),
                                     ("budget", 2, "display creation budget spent")):
            with self.subTest(gate=label):
                rig = Rig(self, TEST_HOST_CREATION_BUDGET="3")
                rig.write_creations(count)
                first = rig.launch("equal", sys.executable, "-c", "pass", env={"TEST_LEASE_BUDGET": "3"})
                self.assertEqual(first.wait(), 0, first.text())
                self.assertEqual((rig.report()["budget"], rig.report()["threshold"]), (3, 1.39))
                gate = rig.creations()["gate"]
                self.assertEqual((gate["budget"]["value"], gate["threshold"]["value"]), (3, 1.39))
                self.stop_host(rig, first.row("ready")["host_pid"])
                loose = {"TEST_HOST_CREATION_BUDGET": "5", "TEST_HOST_READING_THRESHOLD": "2.37",
                         "TEST_LEASE_BUDGET": "5", "TEST_LEASE_THRESHOLD": "2.37", "TEST_READING": "1.5"}
                row = self.deferred_of(rig, rig.launch("successor", sys.executable, "-c", "pass", env=loose))
                self.assertEqual((row["reason"], row["budget"]), (reason, 3))
                if label == "load":
                    self.assertEqual((row["threshold"], row["reading"]), (1.39, 1.5))
                    self.assertEqual(row["threshold_from"]["source"], "a lease")
                else:
                    self.assertEqual(row["budget_from"]["source"], "a lease")
                self.assertEqual((self.count(rig), len(rig.events("create"))), (count + 1, 1))
                self.assertEqual(rig.creations()["gate"], gate)
                self.hosts_gone(rig)
                next_boot = rig.launch("new-boot", sys.executable, "-c", "pass", env={
                    **loose, "TEST_BOOT": "00000000-0000-4000-8000-000000000009"})
                self.assertEqual(next_boot.wait(), 0, next_boot.text())
                ready = next_boot.row("ready")
                self.assertEqual((ready["budget"], ready["threshold"], ready["creations"]), (5, 2.37, 1))

    def test_gate_values_no_grant_until_requested_gate_can_be_saved(self):
        loose = {"TEST_HOST_READING_THRESHOLD": "2.37"}
        tight = {"TEST_LEASE_BUDGET": "3"}
        for case in ("unreadable record", "unwritable record"):
            with self.subTest(case=case):
                rig = Rig(self)
                host = rig.host(env=loose)
                until(lambda: rig.status(), "the 2.37 host")
                self.assertEqual((rig.report()["budget"], rig.report()["threshold"]), (5, 2.37))
                path = display_host.paths(rig.state)["record"]
                before = path.read_text()
                partial = path.with_suffix(".json.partial")
                if case == "unreadable record":
                    path.write_text("{unreadable")
                    reason = "creation record unreadable"
                else:
                    partial.mkdir()
                    reason = "creation gate could not be saved"
                row = self.deferred_of(rig, rig.launch("refused", env=tight))
                self.assertEqual((row["reason"], row["file"], row["host_pid"]), (reason, str(path), host.pid))
                self.assertIn("error", row)
                self.assertEqual(len(rig.host_log("tighten_failed")), 1)
                self.assertEqual(rig.host_log("granted"), [])
                if case == "unreadable record":
                    path.write_text(before)
                else:
                    self.assertEqual(path.read_text(), before)
                    partial.rmdir()
                after = rig.launch("after-repair", sys.executable, "-c", "pass", env=tight)
                self.assertEqual(after.wait(), 0, after.text())
                self.assertEqual(after.row("ready")["host_pid"], host.pid)
                self.assertEqual((rig.report()["budget"], rig.report()["threshold"]), (3, 1.39))
                self.stop_host(rig, host.pid)
                successor = rig.launch("successor", sys.executable, "-c", "pass",
                                       env={**loose, "TEST_LEASE_THRESHOLD": "2.37", "TEST_READING": "1.5"})
                row = self.deferred_of(rig, successor)
                self.assertEqual((row["reason"], row["budget"], row["threshold"]),
                                 ("ColorSync daemons overloaded", 3, 1.39))
                self.assertEqual((self.count(rig), len(rig.events("create"))), (1, 1))

    def test_gate_values_5_the_audit_names_a_looser_or_unreadable_budget_or_threshold(self):
        self.assertEqual((display_host.CREATION_BUDGET, display_host.READING_THRESHOLD), (5, 1.39))
        source = (SCRIPTS_DIR / "display_host.py").read_text()
        variants = {"budget-50": ("CREATION_BUDGET = 5\n", "CREATION_BUDGET = 50\n", "larger"),
                    "threshold-2.37": ("READING_THRESHOLD = 1.39\n", "READING_THRESHOLD = 2.37\n", "higher"),
                    "budget-computed": ("CREATION_BUDGET = 5\n", "CREATION_BUDGET = 2 + 3\n", "not a literal number"),
                    "equal": (None, None, None),
                    "tighter": ("CREATION_BUDGET = 5\n", "CREATION_BUDGET = 3\n", None)}
        with tempfile.TemporaryDirectory(prefix="wp12-audit-") as directory:
            paths = {}
            for name, (old, new, _) in variants.items():
                checkout = Path(directory) / name
                shutil.copytree(SCRIPTS_DIR, checkout / "scripts", ignore=shutil.ignore_patterns("__pycache__"))
                if old is not None:
                    self.assertEqual(source.count(old), 1)
                    (checkout / "scripts/display_host.py").write_text(source.replace(old, new))
                paths[name] = checkout
            result = subprocess.run([sys.executable, str(SCRIPTS_DIR / "display_host.py"), "audit", "--only", "--json",
                                     *map(str, paths.values())], capture_output=True, text=True, timeout=120)
        self.assertEqual(result.returncode, 1, result.stderr)
        rows = {Path(row["path"]).name: row for row in map(json.loads, result.stdout.splitlines())}
        for name, (_, _, finding) in variants.items():
            with self.subTest(checkout=name):
                row = rows[name]
                if finding is None:
                    self.assertEqual((row["verdict"], row["findings"]), ("pass", []), row)
                else:
                    self.assertEqual(row["verdict"], "named", row)
                    self.assertTrue(any(finding in text for text in row["findings"]), row)
        self.assertIn("50, larger than this checkout's 5", " ".join(rows["budget-50"]["findings"]))
        self.assertIn("2.37, higher than this checkout's 1.39", " ".join(rows["threshold-2.37"]["findings"]))

    def test_gate_values_documented(self):
        text = (SCRIPTS_DIR.parent / "docs/CAPTURE.md").read_text()
        self.assertIn("tighten a running host", text)
        self.assertIn("the audit compares", text)


class VirtualDisplayPolicyTests(unittest.TestCase):
    """The lease's fixed policies, in process."""

    def test_the_grid_tiles_the_display_with_four_areas_of_a_former_lease_display(self):
        self.assertEqual(display_host.DISPLAY_POINTS, (3456, 2234))
        self.assertEqual(len(display_host.AREAS), 4)
        cells = set()
        for x, y, width, height in display_host.AREAS:
            self.assertEqual((width, height), (1728, 1117))
            self.assertTrue(0 <= x and x + width <= 3456 and 0 <= y and y + height <= 2234)
            cells.add((x, y))
        self.assertEqual(cells, {(0, 0), (1728, 0), (0, 1117), (1728, 1117)})

    def test_state_lives_per_user_outside_any_checkout(self):
        state = display_host.state_directory()
        self.assertTrue(state.is_relative_to(Path.home() / "Library"), state)
        self.assertFalse(state.is_relative_to(SCRIPTS_DIR.parent), state)
        self.assertLess(len(str(display_host.paths(state)["socket"]).encode()), 104)
        with mock.patch.object(display_host, "state_directory", return_value=state):
            self.assertEqual(background_launch.state_directory(), state)

    def test_the_host_needs_nothing_from_its_checkout_once_running(self):
        source = (SCRIPTS_DIR / "display_host.py").read_text()
        imported = set(re.findall(r"^\s*(?:import|from) (\w+)", source, re.MULTILINE))
        self.assertLessEqual(imported, set(sys.stdlib_module_names), imported - set(sys.stdlib_module_names))
        import inspect
        self.assertIn('"-I"', inspect.getsource(background_launch._host_command))
        started = inspect.getsource(background_launch._start_host)
        for setting in ("start_new_session=True", "stdout=subprocess.DEVNULL", "stderr=subprocess.DEVNULL"):
            self.assertIn(setting, started)
        self.assertIn("shutil.copy2(args.binary, binary)", source)

    def test_no_slot_lock_scale_or_per_run_display_remains(self):
        source = (SCRIPTS_DIR / "background_launch.py").read_text()
        for gone in ("thrum-virtual-display-slot", "_acquire_screen_sharing_lock", "uuid.uuid4", "hidpi"):
            self.assertNotIn(gone, source)
        with self.assertRaises(TypeError):
            with background_launch.virtual_display({"THRUM_BACKGROUND": "1"}, hidpi=False):
                pass

    def test_nested_and_attended_calls_never_reach_the_host(self):
        nested = {"THRUM_BACKGROUND": "1", "THRUM_DISPLAY": "Thrum Shared Display#area=3:0,1117,1728,1117",
                  background_launch.VIRTUAL_ID: "99"}
        with mock.patch.object(sys, "platform", "darwin"), \
             mock.patch.object(background_launch, "_compile_helper", side_effect=AssertionError("compiled")), \
             mock.patch.object(background_launch, "_acquire", side_effect=AssertionError("asked the host")):
            with background_launch.virtual_display(nested) as (child, meta):
                self.assertEqual(meta["display_id"], 99)
                self.assertEqual(meta["run_area"], 3)
                self.assertEqual(child["THRUM_DISPLAY"], nested["THRUM_DISPLAY"])
            with background_launch.virtual_display({"THRUM_BACKGROUND": "0"}) as (_, meta):
                self.assertEqual(meta, {})
        attended = background_launch.attended(nested)
        self.assertNotIn("THRUM_DISPLAY", attended)

    def test_a_selector_without_an_area_parses_as_a_plain_name(self):
        self.assertEqual(background_launch.parse_selector("Built-in Retina Display"), ("Built-in Retina Display", None))
        self.assertEqual(background_launch.parse_selector(None), (None, None))
        value = background_launch.selector("Thrum Shared Display", 4, [1728, 1117, 1728, 1117])
        self.assertEqual(value, "Thrum Shared Display#area=4:1728,1117,1728,1117")


class LeaseLifetimeTests(unittest.TestCase):
    """WP9: every lease ends, by its limit, the launching run, the helper's death or the command's own end."""

    def test_host_connection_stays_open_until_the_helper_accepts_the_grant(self):
        for accepted in (True, False):
            sender, receiver = socket.socketpair()
            connection, host = socket.socketpair()
            helper = mock.Mock()
            with self.subTest(accepted=accepted), sender, receiver, connection, host:
                def receipt():
                    self.assertGreaterEqual(connection.fileno(), 0)
                    _, fds, _, _ = socket.recv_fds(receiver, 4096, 1)
                    self.assertEqual(len(fds), 1)
                    os.close(fds[0])
                    return '{"result":"ready"}' if accepted else ""

                helper.stdout.readline.side_effect = receipt
                with mock.patch.object(background_launch.select, "select", return_value=([helper.stdout], [], [])):
                    if accepted:
                        self.assertEqual(background_launch._transfer_grant(sender, {}, connection, helper),
                                         {"result": "ready"})
                    else:
                        with self.assertRaisesRegex(RuntimeError, "failed after the grant"):
                            background_launch._transfer_grant(sender, {}, connection, helper)
                self.assertEqual(connection.fileno(), -1)

    def test_limit_default_carried_and_bounded_limits_refused_before_allocation(self):
        self.assertEqual(background_launch.DEFAULT_LIMIT, 30 * 60)
        self.assertEqual(background_launch.MAX_LIMIT,
                         30 * 60 if background_launch.SLEEP_ASSERTION else 2 * 60 * 60)
        rig = Rig(self)
        run = rig.launch("default")
        ready = run.ready()
        self.assertEqual(ready["limit_seconds"], 30 * 60)
        self.assertAlmostEqual(float(run.held()["env"][background_launch.DEADLINE]), time.time() + 30 * 60, delta=30)
        run.release()
        self.assertEqual(run.wait(), 0)
        for limit in (1, 4.5, background_launch.MAX_LIMIT):
            with self.subTest(limit=limit):
                bounded = rig.launch(f"limit{limit}", sys.executable, "-c", "pass", args=("--limit", str(limit)))
                self.assertEqual(bounded.wait(), 0, bounded.text())
                self.assertEqual(bounded.row("ready")["limit_seconds"], limit)
        for limit in (background_launch.MAX_LIMIT + 1, 2 * 60 * 60 + 1, 0, -5, float("inf"), float("nan")):
            with self.subTest(refused=limit):
                with mock.patch.object(sys, "platform", "darwin"), \
                     mock.patch.object(background_launch, "_compile_helper", side_effect=AssertionError("compiled")):
                    with self.assertRaises(ValueError):
                        with background_launch.virtual_display({"THRUM_BACKGROUND": "1"}, limit=limit):
                            self.fail("a refused limit entered the lease")
        stderr = io.StringIO()
        with mock.patch.object(sys, "argv", ["background_launch.py", "--limit", "0", "--", "true"]), \
             mock.patch.object(background_launch, "_compile_helper", side_effect=AssertionError("compiled")), \
             redirect_stderr(stderr), self.assertRaises(SystemExit) as refused:
            background_launch.main()
        self.assertEqual(refused.exception.code, 2)
        self.assertIn("lease limit", stderr.getvalue())

    def test_nested_call_allocates_nothing_and_keeps_outer_deadline(self):
        outer = {"THRUM_BACKGROUND": "1", "THRUM_DISPLAY": "Thrum Shared Display#area=1:0,0,1728,1117",
                 background_launch.VIRTUAL_ID: "77", background_launch.DEADLINE: "1000.000"}
        with mock.patch.object(sys, "platform", "darwin"), \
             mock.patch.object(background_launch, "_compile_helper", side_effect=AssertionError("compiled")):
            for limit in (None, 60, background_launch.MAX_LIMIT):
                with background_launch.virtual_display(outer, limit=limit) as (child, meta):
                    self.assertEqual(meta["display_id"], 77)
                    self.assertEqual(child[background_launch.DEADLINE], "1000.000")
            with self.assertRaises(ValueError):
                with background_launch.virtual_display(outer, limit=background_launch.MAX_LIMIT + 1):
                    pass

    def test_launcher_passes_its_ancestors_excluding_launchd(self):
        captured = []

        def popen(cmd, *args, **kwargs):
            captured.append(cmd)
            raise RuntimeError("stop after capturing the helper's command")

        with mock.patch.object(sys, "platform", "darwin"), mock.patch.object(os, "setpgid"), \
             mock.patch.object(background_launch, "_compile_helper", return_value=helper_binary()), \
             mock.patch.object(background_launch.subprocess, "Popen", side_effect=popen):
            with self.assertRaises(RuntimeError):
                with background_launch.virtual_display({"THRUM_BACKGROUND": "1"}):
                    pass
        command = captured[0]
        self.assertEqual(command[1], "lease")
        entries = [tuple(map(int, entry.split(":"))) for entry in command[5].split(",") if entry]
        expected = []
        pid = os.getppid()
        while pid > 1:
            expected.append(pid)
            pid = int(subprocess.check_output(["/bin/ps", "-o", "ppid=", "-p", str(pid)], encoding="utf-8",
                                              errors="replace"))
        self.assertEqual([pid for pid, _, _ in entries], expected)
        self.assertTrue(entries)
        self.assertNotIn(1, [pid for pid, _, _ in entries])
        for pid, sec, usec in entries:
            self.assertEqual(background_launch._process_info(pid)[1:], (sec, usec))
        # A root-owned process, such as a Terminal's login, is described too.
        self.assertIsNotNone(background_launch._process_info(1))

    def test_limit_ends_the_lease_stops_the_command_and_exits_nonzero(self):
        rig = Rig(self)
        run = rig.launch("hung", args=("--limit", "1"), hold_flags=("ignore-term",))
        record = run.held()
        started = time.monotonic()
        self.assertEqual(run.wait(), background_launch.LEASE_ENDED_EXIT, run.text())
        self.assertLess(time.monotonic() - started, 30)
        release = run.rows()[-1]
        self.assertEqual((release["result"], release["reason"], release["freed"]), ("released", "limit", True))
        self.assertIn("lease ended: limit", run.text())
        until(lambda: not alive(record["pid"]), "the hung command stopped")

    def test_the_launching_runs_end_ends_the_lease(self):
        rig = Rig(self)
        parent = ("import subprocess, sys\n"
                  "launcher = subprocess.Popen(sys.argv[2:], stderr=open(sys.argv[1], 'w'))\n"
                  "print(launcher.pid, flush=True)\n"
                  "import time; time.sleep(600)\n")
        log = rig.dir / "orphan.log"
        proc = subprocess.Popen([sys.executable, "-c", parent, str(log), sys.executable,  # noqa: SIM115 -- subprocess lifetime managed by test harness
                                 str(rig.dir / "launcher_driver.py"), "--", sys.executable, str(rig.dir / "hold.py"),
                                 "orphan", str(rig.dir), "ignore-term"],
                                env=rig.env, stdout=subprocess.PIPE, text=True, start_new_session=True)
        rig.runs.append(Run(rig, "orphan-parent", proc, log))
        launcher = int(proc.stdout.readline())
        record = rig.record("orphan") or until(lambda: rig.record("orphan"), "the orphan's command")
        proc.kill()
        proc.wait(timeout=5)
        until(lambda: not alive(launcher), "the launcher's end", seconds=30)
        until(lambda: not alive(record["pid"]), "the command stopped")
        rows = Run(rig, "orphan", None, log).rows()
        self.assertEqual((rows[-1]["result"], rows[-1]["reason"]), ("released", "run_gone"), rows)
        self.assertIn("lease ended: run_gone", log.read_text())

    def test_ordinary_end_returns_command_status_and_names_no_forced_end(self):
        rig = Rig(self)
        run = rig.launch("ordinary", env={"TEST_EXIT": "7"})
        run.held()
        run.release()
        self.assertEqual(run.wait(), 7, run.text())
        release = run.rows()[-1]
        self.assertEqual((release["result"], release["reason"], release["freed"]), ("released", "launcher", True))
        self.assertNotIn("lease ended", run.text())

    def test_helper_death_stops_command_and_exits_nonzero(self):
        rig = Rig(self)
        run = rig.launch("orphaned-helper", hold_flags=("ignore-term",))
        ready = run.ready()
        record = run.held()
        os.kill(ready["helper_pid"], signal.SIGKILL)
        self.assertNotEqual(run.wait(), 0, run.text())
        until(lambda: not alive(record["pid"]), "the command stopped")
        self.assertIn("helper_gone", run.text())


class LeaseScript(NamedTuple):
    """One script's lease calls, wrapper functions and game launches, in source traversal order."""

    calls: list
    functions: list
    runs_tool: bool

    @classmethod
    def inspect(cls, tree, lease_calls):
        import ast
        calls, functions, seen = [], [], {}
        runs_tool = False

        def visit(node, scope):
            nonlocal runs_tool
            function = isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef))
            if function:
                scope = f"{scope}.{node.name}" if scope else node.name
                before = len(calls)
            if isinstance(node, ast.Call):
                name = node.func.id if isinstance(node.func, ast.Name) else getattr(node.func, "attr", None)
                if name in lease_calls:
                    key = (scope or "<module>", name)
                    seen[key] = seen.get(key, 0) + 1
                    calls.append((*key, seen[key]))
            if isinstance(node, ast.List) and len(node.elts) >= 2:
                first, second = node.elts[:2]
                if (isinstance(first, ast.Name) and first.id == "tool" and isinstance(second, ast.Constant)
                        and second.value in ("run", "mcp")):
                    runs_tool = True
            for child in ast.iter_child_nodes(node):
                visit(child, scope)
            if function:
                # A nested helper counts in its enclosing context manager too.
                wraps = len(calls) > before and any(
                    getattr(d, "id", getattr(d, "attr", None)) == "contextmanager" for d in node.decorator_list)
                functions.append((node.name, wraps))

        visit(tree, "")
        return cls(calls, functions, runs_tool)

    @classmethod
    def inventory(cls, scripts, ignored, lease_calls):
        """Keep a script's own call sites. Compare the live record and its reasons on every run."""
        import ast
        import rust_imports

        cache = scripts.parent / "target/lease-callers.json"
        version = rust_imports.policy_version(__file__) + repr((sys.version, sorted(lease_calls)))
        previous = rust_imports.read_cache(cache, version)
        current, changed = {}, False
        for path in sorted(scripts.rglob("*.py")):
            if path.name in ignored:
                continue
            name = path.relative_to(scripts.parent).as_posix()
            text = path.read_text()
            digest = hashlib.sha256(text.encode()).hexdigest()
            entry = previous.get(name)
            if not entry or entry[0] != digest:
                entry = [digest, cls.inspect(ast.parse(text, filename=str(path)), lease_calls)]
                changed = True
            current[name] = entry
        if cache.parent.is_dir() and (changed or current.keys() != previous.keys()):
            rust_imports.write_cache(cache, version, current)
        return {name: cls(*facts) for name, (_, facts) in current.items()}


class LeaseCallerTests(unittest.TestCase):
    """WP9: every script that leases a display is classified in the lease-site record."""

    RECORD = SCRIPTS_DIR.parent / "tests/fixtures/platform-runtime-mac/lease-sites.json"
    OWN = {"background_launch.py", "background_launch_test_support.py", "check_background_windows.py",
           "check_background_windows_core.py", "test_background_launch.py",
           "test_background_launch_guards.py"}
    # The twelve lease sites the WP9 design names, by script and call.
    DESIGN_SITES = [
        ("scripts/apple_presentation.py", "native_entry"), ("scripts/game_sdk_proof.py", "native_entry"),
        ("scripts/game_ui.py", "native_entry"), ("scripts/game_ui.py", "native_entry"),
        ("scripts/mesh_stage_proof.py", "virtual_display"), ("scripts/ray_tracing_proof.py", "virtual_display"),
        ("scripts/sdk_crowd_match.py", "native_entry"), ("scripts/sdk_mcp.py", "native_entry"),
        ("scripts/sdk_outside_game.py", "native_entry"),
        ("scripts/sdk_tools_page.py", "native_entry"), ("scripts/session_match.py", "native_entry"),
        ("scripts/showcase_frames.py", "virtual_display"),
    ]
    NEEDS = {"window", "presentation", "cadence", "screen recording"}

    # Calls that lease a display: the two entry points and the repository's wrappers of them.
    LEASE_CALLS = {"native_entry", "virtual_display", "leased"}

    scanned = None

    @classmethod
    def tearDownClass(cls):
        cls.scanned = None

    @classmethod
    def _scripts(cls):
        if cls.scanned is None:
            cls.scanned = LeaseScript.inventory(SCRIPTS_DIR, cls.OWN, cls.LEASE_CALLS)
        return cls.scanned

    @classmethod
    def lease_calls(cls):
        """(script, enclosing function, call, occurrence) for each lease call under scripts"""
        return [(script, *call) for script, facts in cls._scripts().items() for call in facts.calls]

    def test_lease_wrappers_are_followed(self):
        """A new context manager that wraps a lease must join LEASE_CALLS, so its callers are classified."""
        for script, facts in self._scripts().items():
            for name, wraps in facts.functions:
                with self.subTest(function=(script, name)):
                    if wraps:
                        self.assertIn(name, self.LEASE_CALLS)

    def test_a_nested_helper_contributes_to_its_wrapper_and_owns_its_occurrences(self):
        import ast
        facts = LeaseScript.inspect(ast.parse("""
@contextlib.contextmanager
def wrap():
    async def helper():
        display.virtual_display()
        virtual_display()
    yield [tool, "mcp"]
@contextmanager
def other():
    yield [tool, "build"]
"""), self.LEASE_CALLS)
        self.assertEqual(facts.calls, [("wrap.helper", "virtual_display", 1), ("wrap.helper", "virtual_display", 2)])
        self.assertEqual(dict(facts.functions), {"wrap": True, "helper": False, "other": False})
        self.assertTrue(facts.runs_tool)
        self.assertFalse(LeaseScript.inspect(ast.parse('[tool, "build"]'), self.LEASE_CALLS).runs_tool)

    def test_a_lease_follows_the_script_bytes_and_the_live_caller_list(self):
        import ast
        with tempfile.TemporaryDirectory() as work:
            folder = Path(work) / "scripts"
            folder.mkdir()
            (folder.parent / "target").mkdir()
            caller = folder / "caller.py"
            caller.write_text("before()")
            original = caller.stat()

            def sites(names):
                return [(path, *call) for path, facts in LeaseScript.inventory(folder, set(), names).items()
                        for call in facts.calls]

            self.assertEqual(sites({"leased"}), [])
            with mock.patch.object(ast, "parse", side_effect=AssertionError("parsed unchanged source")):
                self.assertEqual(sites({"leased"}), [])
            caller.write_text("leased()")
            os.utime(caller, ns=(original.st_atime_ns, original.st_mtime_ns))
            self.assertEqual(sites({"leased"}), [("scripts/caller.py", "<module>", "leased", 1)])
            self.assertEqual(sites({"before"}), [])
            caller.unlink()
            self.assertEqual(sites({"before"}), [])

    def record(self):
        return json.loads(self.RECORD.read_text())["sites"]

    def test_every_lease_call_is_recorded_as_keeping_its_lease(self):
        kept = {(row["script"], row["function"], row["call"], row["occurrence"])
                for row in self.record() if row["outcome"] == "keeps_lease"}
        unlisted = [call for call in self.lease_calls() if call not in kept]
        self.assertEqual(unlisted, [], "classify each new lease site in " + str(self.RECORD))

    def test_record_lists_no_site_that_no_longer_exists(self):
        calls = set(self.lease_calls())
        for row in self.record():
            with self.subTest(row=(row["script"], row["function"])):
                self.assertTrue((SCRIPTS_DIR.parent / row["script"]).is_file())
                site = (row["script"], row["function"], row["call"], row["occurrence"])
                if row["outcome"] == "keeps_lease":
                    self.assertIn(site, calls, "the record lists a lease site that no longer exists")
                else:
                    self.assertNotIn(site, calls, "a site recorded off-screen still leases")

    def test_record_covers_the_design_sites_with_reasons(self):
        rows = self.record()
        # A narrowed site may now lease through a wrapper, so match the design's sites by script.
        listed = [row["script"] for row in rows]
        for script, _call in self.DESIGN_SITES:
            self.assertIn(script, listed)
        self.assertEqual(listed.count("scripts/game_ui.py"), 2)
        self.assertGreaterEqual(len(rows), len(self.DESIGN_SITES))
        for row in rows:
            with self.subTest(row=(row["script"], row["function"])):
                self.assertIn(row["outcome"], ("keeps_lease", "off_screen"))
                self.assertTrue(row["asserts"].strip())
                if row["outcome"] == "keeps_lease":
                    self.assertTrue(row["needs"] and set(row["needs"]) <= self.NEEDS, row)

    # A fake tool that, like `thrum run`, runs cargo from its compiler's folder, builds the game, then opens
    # its "window" (a file). The fake cargo compiles the game unless FAKE_FRESH says it is up to date.
    FAKE_TOOL = """
import os, pathlib, subprocess, sys
env = dict(os.environ, PATH=os.path.dirname(os.environ["RUSTC"]) + os.pathsep + os.environ["PATH"])
for args in (["check", "--message-format=json"], ["build", "--bin", "game", "--message-format=json"]):
    if subprocess.run(["cargo", *args], env=env, stdout=subprocess.DEVNULL).returncode:
        sys.exit("build failed")
pathlib.Path(sys.argv[1]).write_text("window")
if len(sys.argv) > 2:  # an edit: the tool rebuilds the game while its window runs
    env["FAKE_FRESH"] = "0"
    sys.exit(subprocess.run(["cargo", "build", "--bin", "game", "--message-format=json"], env=env,
                            stdout=subprocess.DEVNULL).returncode)
"""
    # The child is an actual process. Its two Cargo records need only shell builtins.
    FAKE_CARGO = r"""# source in child_fixture_exec.sh
fresh=false
if [ "${FAKE_FRESH:-0}" = "1" ]; then fresh=true; fi
for name in dep game; do
    printf '{"reason": "compiler-artifact", "target": {"name": "%s"}, "fresh": %s}\n' "$name" "$fresh"
done
"""

    def _lease_build_rig(self, tmp):
        tmp = Path(tmp)
        toolchain = tmp / "toolchain"
        toolchain.mkdir()
        child_shim = Path(__file__).with_name("child_fixture_exec.sh").resolve()
        for name in ("rustc", "cargo"):
            (toolchain / name).symlink_to(child_shim)
            (toolchain / f"{name}.body").write_text(self.FAKE_CARGO)
        env = dict(os.environ, THRUM_LEASE_BUILD_RUSTC=str(toolchain / "rustc"), FAKE_FRESH="0")
        return tmp, env, [sys.executable, "-c", self.FAKE_TOOL]

    def test_switching_to_a_lease_keeps_cargos_compiler_input(self):
        import lease_build
        with tempfile.TemporaryDirectory() as tmp:
            tmp, env, _ = self._lease_build_rig(tmp)
            compiler = env[lease_build.REAL_RUSTC]
            cargo = Path(compiler).with_name("cargo.body")
            cargo.write_text('# source in child_fixture_exec.sh\nprintf "%s\\n" "$RUSTC"\n')
            log = tmp / "builds.jsonl"
            for mode in ("prebuild", "lease"):
                client = lease_build.shim_env(env, mode, log)
                self.assertNotEqual(client["RUSTC"], compiler)
                # The tool resolves Cargo beside its compiler. Both a monitored
                # build and the isolated rules lint must see the real compiler.
                shim = Path(client["RUSTC"]).with_name("cargo")
                for sub in ("build", "clippy"):
                    observed = subprocess.check_output([shim, sub], env=client, text=True)
                    self.assertEqual(observed.strip(), compiler)
                selected = dict(client, RUSTC=str(tmp / "other-compiler"))
                observed = subprocess.check_output([shim, "check"], env=selected, text=True)
                self.assertEqual(observed.strip(), selected["RUSTC"])
            self.assertEqual([row["subcommand"] for row in lease_build.rows(log)], ["build", "check"] * 2)

    def test_prebuild_stops_the_tool_after_its_build_and_the_guard_refuses_a_build_in_a_lease(self):
        import lease_build
        with tempfile.TemporaryDirectory() as tmp:
            tmp, env, tool = self._lease_build_rig(tmp)
            log = tmp / "builds.jsonl"
            # Without a prebuild, the leased run's first build compiles: refused before any window opens.
            window = tmp / "window-unbuilt"
            refused = subprocess.run([*tool, window], env=lease_build.guard(env, log), capture_output=True,
                                     text=True)
            self.assertNotEqual(refused.returncode, 0)
            self.assertFalse(window.exists())
            row = lease_build.rows(log)[-1]
            self.assertEqual((row["event"], row["mode"], row["first"]), ("refused", "lease", True))
            with self.assertRaises(AssertionError):
                lease_build.check_lease(log)
            log.unlink()
            # The prebuild runs the same command, stops it once the game is built, and opens nothing.
            window = tmp / "window-prebuild"
            built = lease_build.prebuild([*tool, window], tmp, env, log)
            self.assertEqual(built["event"], "prebuilt")
            self.assertIn("--bin", built["args"])
            self.assertFalse(window.exists(), "the prebuild opened the window")
            # Now fresh: the leased run builds nothing, opens its window, and a rebuild after an edit
            # inside the window is recorded, not refused.
            window = tmp / "window-leased"
            leased = subprocess.run([*tool, window, "edit"], env=lease_build.guard(dict(env, FAKE_FRESH="1"), log),
                                    capture_output=True, text=True)
            self.assertEqual(leased.returncode, 0, leased.stderr)
            self.assertTrue(window.exists())
            summary = lease_build.check_lease(log)
            self.assertEqual([row["subcommand"] for row in summary["first_builds_in_lease"]], ["check", "build"])
            self.assertEqual([row["compiled"] for row in summary["rebuilds_in_lease"]], [["dep", "game"]])

    def test_two_part_prebuild_waits_for_the_rules_result_only_when_agreed(self):
        import lease_build
        with tempfile.TemporaryDirectory() as tmp:
            tmp, env, tool = self._lease_build_rig(tmp)
            log = tmp / "joined.jsonl"
            proof = tmp / "checked"
            tool[-1] = """
import os, pathlib, subprocess, sys
key = "THRUM_LEASE_BUILD_JOIN"
assert os.environ[key] == "offer"
ack = str(os.getpid()) if sys.argv[2] != "other" else str(os.getppid())
cmd = [pathlib.Path(os.environ["RUSTC"]).with_name("cargo"), "build", "--lib",
       "--target-dir", "target/thrum-mac-reload", "--message-format=json"]
subprocess.run(cmd, check=True, env=dict(os.environ, **{key: ack}))
if sys.argv[2] == "fail":
    sys.exit("rules failed after the library build")
pathlib.Path(sys.argv[1]).touch()
"""
            with self.assertRaisesRegex(RuntimeError, "rules failed after the library build"):
                lease_build.prebuild([*tool, proof, "fail"], tmp, env, log)
            self.assertFalse(proof.exists())
            fallback = lease_build.prebuild([*tool, proof, "other"], tmp, env, log)
            self.assertFalse(fallback.get("joined"))
            self.assertFalse(proof.exists())
            joined = lease_build.prebuild([*tool, proof, "ok"], tmp, env, log)
            self.assertTrue(joined["joined"])
            self.assertTrue(proof.exists())
            self.assertNotIn(lease_build.JOIN, lease_build.guard(dict(env, THRUM_LEASE_BUILD_JOIN="offer"), log))

    def test_two_part_game_prebuild_stops_at_the_game_library_only(self):
        import lease_build
        with tempfile.TemporaryDirectory() as tmp:
            tmp, env, tool = self._lease_build_rig(tmp)
            log = tmp / "library.jsonl"
            tool[-1] = self.FAKE_TOOL.replace('"--bin", "game"', '"--lib", "--target-dir", "target/thrum-mac-reload"')
            window = tmp / "window"
            built = lease_build.prebuild([*tool, window], tmp, env, log)
            self.assertIn("--lib", built["args"])
            self.assertFalse(window.exists(), "a prebuild opened the two-part host")
            self.assertFalse(lease_build._game_build(dict(built, rc=1)))
            for other in (["build", "--lib"], ["build", "--lib", "--target-dir", "target/probe"]):
                self.assertFalse(lease_build._game_build(dict(built, args=other)))
            refused = subprocess.run([*tool, window], env=lease_build.guard(env, log), capture_output=True)
            self.assertNotEqual(refused.returncode, 0)
            self.assertFalse(window.exists())
            log.unlink()
            result = subprocess.run([*tool, window, "edit"], env=lease_build.guard(dict(env, FAKE_FRESH="1"), log),
                                    capture_output=True, text=True)
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertTrue(window.exists())
            summary = lease_build.check_lease(log)
            self.assertEqual([row["compiled"] for row in summary["rebuilds_in_lease"]], [["dep", "game"]])

    def test_guard_reads_cargo_text_output(self):
        import lease_build
        with tempfile.TemporaryDirectory() as tmp:
            tmp, env, _ = self._lease_build_rig(tmp)
            (tmp / "toolchain/cargo.body").write_text("#!/bin/sh\necho '   Compiling game v0.1.0' >&2\n")
            log = tmp / "builds.jsonl"
            result = subprocess.run(["cargo", "run", "-p", "game"], env=lease_build.guard(env, log),
                                    capture_output=True, text=True)
            self.assertEqual(result.returncode, lease_build.REFUSED_EXIT)
            self.assertEqual(lease_build.rows(log)[-1]["compiled"], ["game"])

    def test_no_kept_site_builds_inside_its_lease(self):
        scripts = self._scripts()
        for row in self.record():
            if row["outcome"] != "keeps_lease":
                continue
            with self.subTest(row=(row["script"], row["function"], row["occurrence"])):
                self.assertIn(row["in_lease"], ("nothing built", "guarded"), row)
                self.assertTrue(row["before_lease"].strip())
                text = " ".join([row["before_lease"], row.get("rebuilds", "")]).lower()
                for residual in ("residual", "stays inside", "stay inside", "compiles the game"):
                    self.assertNotIn(residual, text)
                source = (SCRIPTS_DIR.parent / row["script"]).read_text()
                if scripts[row["script"]].runs_tool:
                    self.assertEqual(row["in_lease"], "guarded", "a site that starts the SDK tool in its lease "
                                     "prebuilds and guards it")
                if row["in_lease"] == "guarded":
                    # Directly, or through sdk_outside_game.leased, which prebuilds and guards.
                    through_leased = "leased(" in source and "builds=" in source
                    self.assertTrue("lease_build.prebuild(" in source or through_leased, row)
                    self.assertTrue("lease_build.guard(" in source or through_leased, row)
                if row["function"] == "leased":
                    self.assertIn("lease_build.prebuild(", source)
                    self.assertIn("lease_build.guard(", source)

    def test_ad_hoc_rule_is_documented(self):
        root = SCRIPTS_DIR.parent
        for doc in ("docs/CAPTURE.md", "AGENTS.md"):
            with self.subTest(doc=doc):
                text = " ".join((root / doc).read_text().split())
                self.assertIn("does not test its window runs off-screen", text)
                self.assertIn("background_launch.py", text)


def load_tests(_loader, tests, _pattern):
    """The drills wait on real processes for most of their time, so a dozen of them run at once."""
    # The quick selection checks policy, caller syntax and fake tools. It has
    # no display host to wait for. Keep one source scan and leave the helper cold.
    if all(isinstance(case, (VirtualDisplayPolicyTests, LeaseCallerTests))
           or case._testMethodName == "test_host_connection_stays_open_until_the_helper_accepts_the_grant"
           for case in side_by_side.each(tests)):
        return tests
    chosen = side_by_side.of(tests)
    if chosen is not tests:
        os.environ[COMPILED] = str(helper_binary())
    return chosen


if __name__ == "__main__":
    unittest.main()
