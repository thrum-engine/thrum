"""Guard, pointer, display-sleeper, wake-gate and system-report tests for background_launch."""

from background_launch_test_support import *  # noqa: F403 -- shared test harness
from background_launch_test_support import _HELPER

class SleepAssertionTests(unittest.TestCase):
    """WP9: the helper holds the display-sleep assertion only if the recorded measurement needs it."""

    RECORD = SCRIPTS_DIR.parent / "tests/fixtures/platform-runtime-mac/lease-sleep-measurement.json"

    def decision(self):
        record = json.loads(self.RECORD.read_text())
        arms = {arm["arm"]: arm for arm in record["arms"]}
        self.assertEqual(set(arms), {"control", "asleep_before", "asleep_during"})
        control = arms["control"]
        self.assertTrue(control["assertion"])
        for name, arm in arms.items():
            with self.subTest(arm=name):
                samples = arm["panel_samples"]
                self.assertGreaterEqual(arm["interval_s"], 10)
                self.assertGreaterEqual(samples[-1]["t"] - samples[0]["t"], 10 - 0.5)
                for key in ("submissions", "display_link_callbacks", "capture_produced"):
                    self.assertIn(key, arm)
        drop = all(
            not arms[name]["assertion"]
            and all(sample["asleep"] for sample in arms[name]["panel_samples"])
            and arms[name]["submissions"] >= 0.9 * control["submissions"]
            and arms[name]["capture_produced"]
            for name in ("asleep_before", "asleep_during"))
        self.assertEqual(record["decision"], "drop" if drop else "keep")
        return drop

    def test_helper_and_launcher_follow_the_recorded_decision(self):
        drop = self.decision()
        self.assertEqual(background_launch.SLEEP_ASSERTION, not drop)
        self.assertEqual(background_launch.MAX_LIMIT,
                         2 * 60 * 60 if drop else background_launch.DEFAULT_LIMIT)
        with tempfile.TemporaryDirectory() as tmp:
            binary = background_launch._compile_helper(tmp)
            policy = json.loads(subprocess.check_output([binary, "policy"], text=True))
            if not drop:
                # A worker given the real binary must refuse it before trying a lease.
                with mock.patch.dict(_HELPER, clear=True), mock.patch.dict(os.environ, {COMPILED: str(binary)}):
                    with self.assertRaisesRegex(RuntimeError, "power-management"):
                        helper_binary()
        self.assertEqual(policy["sleep_assertion"], not drop)
        source = (SCRIPTS_DIR / "virtual_display.m").read_text()
        self.assertIn('@"sleep_assertion": @(kHoldsSleepAssertion)', source)
        if drop:
            self.assertNotIn("IOPMAssertion", source)
            self.assertNotIn("IOKit", source)


class CoveredWindowTests(unittest.TestCase):
    """WP18: the record of a game window behind the owner's windows, and the design's rule over it."""

    RECORD = SCRIPTS_DIR.parent / covered_window.RECORD

    @staticmethod
    def game(refresh=120, scale=2, **changes):
        figures = {"refresh_hz": refresh, "callbacks_per_s": refresh, "presented_per_s": refresh,
                   "one_period_share": 0.95,
                   "surface": {"point_extent": [640 / scale, 360 / scale], "pixel_extent": [640, 360], "scale": scale,
                               "asked_point_extent": [640 / scale, 360 / scale], "asked_pixel_extent": [640, 360],
                               "asked_scale": scale, "window_pixel_size": [640, 424]},
                   "captures": [{"produced": True, "width": 640, "height": 424, "blank": False, "digest": "a", "t": 0},
                                {"produced": True, "width": 640, "height": 424, "blank": False, "digest": "b", "t": 2}]}
        figures.update(changes)
        return figures

    def made_up_set(self, control=None, built_in=None):
        built_in = built_in or {}
        arms = [{"arm": "control", "games": [control or self.game(refresh=60)]}]
        for name in covered_window.BUILT_IN_ARMS:
            count = 2 if name == "two" else 1
            arms.append({"arm": name, "games": [built_in.get((name, index), self.game()) for index in range(count)]})
        return {"arms": arms}

    def below(self, bound):
        game = self.game()
        if bound == "cadence":
            game["presented_per_s"] = 0.89 * 120
        elif bound == "pacing":
            game["one_period_share"] = 0.89 * 0.95
        elif bound == "surface":
            game["surface"] = dict(game["surface"], pixel_extent=[639, 360])
        else:
            game["captures"] = [game["captures"][0], dict(game["captures"][1], digest="a")]
        return game

    def test_covered_window_rule_on_made_up_figures(self):
        # (1) Every game in the three built-in arms right gives `behind`.
        self.assertEqual(covered_window.decide([self.made_up_set()]), "behind")
        # (2) One game below one bound, for each bound in turn, gives `keep`.
        for bound in ("cadence", "pacing", "surface", "recording"):
            for where in (("covered", 0), ("behind", 0), ("two", 1)):
                with self.subTest(bound=bound, where=where):
                    taken = self.made_up_set(built_in={where: self.below(bound)})
                    self.assertFalse(covered_window.judge_set(taken["arms"])["void"])
                    self.assertEqual(covered_window.decide([taken]), "keep")
        # (3) A control that is not right makes its set void, and the next set decides.
        for bound in ("cadence", "surface", "recording"):
            with self.subTest(void_by=bound):
                control = self.below(bound)
                control["refresh_hz"] = 120
                void = self.made_up_set(control=control)
                self.assertTrue(covered_window.judge_set(void["arms"])["void"])
                self.assertEqual(covered_window.decide([void, self.made_up_set()]), "behind")
                kept = self.made_up_set(built_in={("covered", 0): self.below("cadence")})
                self.assertEqual(covered_window.decide([void, kept]), "keep")
        # A control below only the pacing bound does not void its set.
        self.assertFalse(covered_window.judge_set(self.made_up_set(control=self.below("pacing"))["arms"])["void"])
        # (4) Three void sets give `keep`.
        void = self.made_up_set(control=self.game(refresh=60, presented_per_s=10))
        self.assertEqual(covered_window.decide([void, void, void]), "keep")

    def test_covered_window_record_holds_every_arm_and_figure(self):
        record = json.loads(self.RECORD.read_text())
        self.assertEqual(covered_window.missing(record), [])
        self.assertEqual(record["rule"], covered_window.RULE)
        self.assertEqual(record["not_measured"], covered_window.NOT_MEASURED)
        self.assertTrue(record["built_in_screen"]["builtin"] and record["built_in_screen"]["main"])
        for taken in record["sets"]:
            for arm in taken["arms"]:
                with self.subTest(set=taken["set"], arm=arm["arm"]):
                    self.assertTrue(arm["panel_samples"] and arm["load_samples"])
                    self.assertFalse(any(row["builtin_asleep"] for row in arm["panel_samples"]))
                    self.assertEqual(arm["activations_of_measurement"], [])
                    for game in arm["games"]:
                        builtin = game["display"]["builtin"]
                        self.assertEqual(builtin, arm["arm"] != "control")
                        self.assertGreaterEqual(game["interval_s"], covered_window.MIN_INTERVAL_S - 1)

    def test_covered_window_outcome_follows_the_rule(self):
        record = json.loads(self.RECORD.read_text())
        self.assertIn(record["outcome"], ("behind", "keep"))
        self.assertEqual(record["outcome"], covered_window.decide(record["sets"]))
        for number, taken in enumerate(record["sets"], 1):
            judged = covered_window.judge_set(taken["arms"])
            self.assertEqual(taken["void"], judged["void"])
            # Sets stop at the first that is not void.
            self.assertEqual(judged["void"], number < len(record["sets"]))
        text = " ".join((SCRIPTS_DIR.parent / "docs/CAPTURE.md").read_text().split())
        self.assertIn(covered_window.RECORD, text)
        self.assertIn(f"outcome is `{record['outcome']}`", text)


BUILTIN = {"id": 1, "rect": [0, 0, 1728, 1117], "shared": False, "main": True, "mirrors": 0, "builtin": True}
SHARED_AT = lambda x, y: {"id": FAKE_ID, "rect": [x, y, 3456, 2234], "shared": True, "main": False, "mirrors": 0,
                          "builtin": False}
# The owner's arrangements the guard covers, each with the shared display where macOS put it: sharing an edge.
GUARD_CONFIGS = {
    "built-in screen alone": ([BUILTIN], (1728, 0)),
    "external display to the right": ([BUILTIN, {"id": 2, "rect": [1728, 0, 2560, 1440], "shared": False,
                                                 "main": False, "mirrors": 0, "builtin": False}], (4288, 0)),
    "external display above": ([BUILTIN, {"id": 2, "rect": [-416, -1440, 2560, 1440], "shared": False,
                                          "main": False, "mirrors": 0, "builtin": False}], (1728, 0)),
    "Screen Sharing Virtual Display only": ([{"id": 3, "rect": [0, 0, 1920, 1080], "shared": False, "main": True,
                                              "mirrors": 0, "builtin": False}], (1920, 0)),
}
LEASED_ENV = {"THRUM_VIRTUAL_DISPLAY_ID": str(FAKE_ID), "THRUM_DISPLAY": "Thrum Shared Display#area=1:0,0,1728,1117"}


class PointerGuardTests(unittest.TestCase):
    """WP19: the pointer guard, with the display list, window list, pointer and clock faked in a state folder of
    the test's own, so no test moves a real display or the real pointer."""

    def world(self, owners, shared_at, **extra):
        state = Path(tempfile.mkdtemp(prefix="wp19-", dir="/tmp")) / "pointer-guard"
        state.mkdir()
        self.addCleanup(shutil.rmtree, state.parent, True)
        world = {"displays": [dict(row, rect=list(row["rect"])) for row in owners] + [SHARED_AT(*shared_at)],
                 "pointer": [100, 100], "buttons": 0, "windows": [], "environments": {},
                 # As on the real system: a process that configured a display stops seeing later moves.
                 "configure_freezes": True, **extra}
        pointer_guard.paths(state)["world"].write_text(json.dumps(world))
        system = pointer_guard.system_for(state)
        self.assertIsInstance(system, pointer_guard.FileWorld)
        return state, system

    def edit(self, state, **changes):
        path = pointer_guard.paths(state)["world"]
        world = json.loads(path.read_text())
        world.update(changes)
        path.write_text(json.dumps(world))

    def guard(self, system, state):
        clock = [1000.0]
        return pointer_guard.Guard(system, state, clock=lambda: clock[0]), clock

    def run_for(self, guard, clock, seconds):
        end = clock[0] + seconds
        while clock[0] < end:
            if not guard.step():
                return False
            clock[0] += pointer_guard.POINTER_POLL
        return True

    def events(self, state, kind):
        path = pointer_guard.paths(state)["events"]
        rows = [json.loads(line) for line in path.read_text().splitlines()] if path.exists() else []
        return [row for row in rows if row["event"] == kind]

    def owners_and_shared(self, system):
        shared, owners, _ = pointer_guard.split(system.displays())
        return shared, owners

    def place(self, config):
        owners, at = GUARD_CONFIGS[config]
        state, system = self.world(owners, at)
        guard, clock = self.guard(system, state)
        self.run_for(guard, clock, 2)
        return state, system, guard, clock

    def assert_corner(self, system, owners_before):
        shared, owners = self.owners_and_shared(system)
        rects = [row["rect"] for row in owners]
        self.assertEqual(pointer_guard.arrangement(shared["rect"], rects)["touch"], "corner", (shared, rects))
        self.assertEqual([(row["id"], row["rect"], row["main"], row["mirrors"]) for row in owners],
                         [(row["id"], list(row["rect"]), row["main"], row["mirrors"]) for row in owners_before])
        return shared, owners

    def test_pointer_guard_1_places_the_shared_display_at_one_corner_moving_no_owner_display(self):
        for config, (owners, _) in GUARD_CONFIGS.items():
            with self.subTest(config=config):
                state, system, guard, _ = self.place(config)
                shared, _ = self.assert_corner(system, owners)
                places = self.events(state, "place")
                self.assertEqual(len(places), 1, places)
                self.assertEqual(places[0]["display"], FAKE_ID)
                self.assertEqual(guard.report["placement"]["shared_edge_points"], 0)
                self.assertIsNone(guard.report["refusal"])

    def test_pointer_guard_2_waits_while_a_run_window_is_on_the_shared_display(self):
        owners, at = GUARD_CONFIGS["built-in screen alone"]
        game = {"pid": 501, "layer": 0, "rect": [1800, 50, 640, 360]}
        finder = {"pid": 502, "layer": 0, "rect": [1779, 81, 920, 602]}
        menu = {"pid": 503, "layer": 24, "rect": [1728, 0, 3456, 30]}
        state, system = self.world(owners, at, windows=[game, finder, menu],
                                   environments={"501": LEASED_ENV, "502": {}, "503": {}})
        guard, clock = self.guard(system, state)
        self.run_for(guard, clock, 30)
        self.assertEqual(self.events(state, "place"), [])
        self.assertEqual(guard.report["waiting_for"], [501])
        self.assertEqual(system.displays()[-1]["rect"][:2], list(at))
        # An owner's window and the menu bar do not hold the display; the run's window going lets it move.
        self.edit(state, windows=[finder, menu])
        self.run_for(guard, clock, 6)
        self.assertEqual(len(self.events(state, "place")), 1)
        self.assert_corner(system, owners)
        self.assertEqual(guard.report["waiting_for"], [])
        # A window whose owner's environment cannot be read is treated as a run's.
        self.assertTrue(pointer_guard.run_window(game, lambda pid: None))

    def test_pointer_guard_3_places_again_after_a_reconfiguration_shares_an_edge(self):
        state, system, guard, clock = self.place("built-in screen alone")
        world = json.loads(pointer_guard.paths(state)["world"].read_text())
        external = {"id": 2, "rect": [1728, 0, 2560, 1440], "shared": False, "main": False, "mirrors": 0,
                    "builtin": False}
        world["displays"].insert(1, external)  # Plugged in: it now overlaps and shares edges with the shared display.
        world["displays"][-1]["rect"][:2] = [4288, 0]
        pointer_guard.paths(state)["world"].write_text(json.dumps(world))
        self.run_for(guard, clock, 6)
        self.assertEqual(len(self.events(state, "place")), 2)
        self.assert_corner(system, [BUILTIN, external])

    def test_pointer_guard_3_keeps_seeing_reconfigurations_after_its_own_placements(self):
        """The guard places the display; other processes move it to an edge, again and again; each time the guard
        places it again, and a pointer on the moved display comes back. The faked world freezes the display list of
        any process that configured a display, as CoreGraphics does, so a guard placing in its own process fails."""
        state, system, guard, clock = self.place("built-in screen alone")
        self.assertEqual(len(guard.report["placed"]), 1)
        self.assertEqual(system.frozen, None, "the guard's own process configured a display")
        for number, edge in enumerate(((1728, 0), (0, 1117), (-3456, 0), (1728, 0)), start=2):
            with self.subTest(edge=edge):
                world = json.loads(pointer_guard.paths(state)["world"].read_text())
                world["displays"][-1]["rect"][:2] = list(edge)
                world["pointer"] = [edge[0] + 864, edge[1] + 100] if edge[1] == 1117 else [edge[0] + 100, 500]
                # A run's window holds the display where it was moved, so the pointer's return is seen there.
                world["windows"] = [{"pid": 501, "layer": 0, "rect": [edge[0] + 32, edge[1] + 32, 640, 360]}]
                world["environments"] = {"501": LEASED_ENV}
                pointer_guard.paths(state)["world"].write_text(json.dumps(world))
                self.run_for(guard, clock, 1.0)
                self.assertTrue(pointer_guard.inside(system.pointer(), BUILTIN["rect"]), system.pointer())
                self.assertEqual(guard.report["placement"]["touch"], "edge")
                self.edit(state, windows=[])
                self.run_for(guard, clock, 6)
                self.assertEqual(len(self.events(state, "place")), number)
                self.assertEqual(len(guard.report["placed"]), number)
                self.assert_corner(system, [BUILTIN])
                self.assertEqual(guard.report["placement"]["touch"], "corner")
        # Every placement ran in a child, never in the guard's process.
        self.assertNotIn(os.getpid(), {row["pid"] for row in self.events(state, "place")})

    def test_pointer_guard_3_places_again_after_its_checkout_is_removed(self):
        """Builder and reviewer worktrees are removed while a guard they started runs on: the guard still places
        the display again after a reconfiguration, and still returns the pointer."""
        owners, at = GUARD_CONFIGS["built-in screen alone"]
        state, system = self.world(owners, at)
        checkout = state.parent / "checkout"
        (checkout / "scripts").mkdir(parents=True)
        shutil.copy2(SCRIPTS_DIR / "pointer_guard.py", checkout / "scripts/pointer_guard.py")
        # Started from inside the checkout, as a lease run there starts it.
        guard = subprocess.Popen([sys.executable, "-I", str(checkout / "scripts/pointer_guard.py"), "run", "--state",
                                  str(state)], cwd=checkout, stdin=subprocess.DEVNULL, start_new_session=True)
        self.addCleanup(lambda: guard.poll() is None and guard.kill())
        def placed(number):
            # The guard's record, written after its child finished and it read the result: the world is settled.
            try:
                record = json.loads(pointer_guard.paths(state)["status"].read_text())
            except (OSError, ValueError):
                return None
            return len(record["placed"]) == number and record["placement"]["touch"] == "corner" and record
        until(lambda: placed(1), "the first placement")
        shutil.rmtree(checkout)
        for number, edge in enumerate(((0, 1117), (1728, 0)), start=2):
            self.edit(state, displays=[BUILTIN, SHARED_AT(*edge)])
            until(lambda: placed(number), f"placement {number} with the checkout gone", seconds=8)
            self.assertEqual(pointer_guard.arrangement(system.displays()[-1]["rect"], [BUILTIN["rect"]])["touch"],
                             "corner")
        record = json.loads(pointer_guard.paths(state)["status"].read_text())
        self.assertIsNone(record["refusal"])
        self.assertEqual(len(record["placed"]), 3)
        self.edit(state, pointer=[2600, 1500])
        until(lambda: pointer_guard.inside(system.pointer(), BUILTIN["rect"]), "the pointer back", seconds=1.0)
        self.assertIsNone(guard.poll())
        guard.terminate()
        guard.wait(timeout=10)

    def test_pointer_guard_4_an_error_refusal_is_tried_again_after_a_minute(self):
        owners, at = GUARD_CONFIGS["built-in screen alone"]
        state, system = self.world(owners, at, place="refuse")
        guard, clock = self.guard(system, state)
        self.run_for(guard, clock, 30)
        self.assertEqual(len(self.events(state, "place")), 1)
        self.edit(state, place="accept")  # The displays wake: nothing in the arrangement changed.
        self.run_for(guard, clock, pointer_guard.ERROR_RETRY + 6)
        self.assertEqual(len(self.events(state, "place")), 2)
        self.assert_corner(system, owners)
        self.assertIsNone(guard.report["refusal"])

    def test_pointer_guard_8_a_newer_guard_replaces_a_running_older_one(self):
        owners, at = GUARD_CONFIGS["built-in screen alone"]
        state, _ = self.world(owners, at)
        old = subprocess.Popen(pointer_guard.command(state), stdin=subprocess.DEVNULL, start_new_session=True)
        self.addCleanup(lambda: old.poll() is None and old.kill())
        until(lambda: self.events(state, "place"), "the first guard placing the display")
        time.sleep(1.5)
        self.assertEqual(pointer_guard.ensure(state), {"pointer_guard": "running", "pid": old.pid})
        # Make the running guard's record say it is from older code, as a version-1 guard records none.
        status = pointer_guard.paths(state)["status"]
        record = json.loads(status.read_text())
        del record["version"]
        status.write_text(json.dumps(record))
        row = pointer_guard.ensure(state)
        self.assertEqual((row["pointer_guard"], row["replaced"]), ("replaced", {"pid": old.pid, "version": 1}))
        self.assertEqual(old.wait(timeout=5), 0)
        held, pid = until(lambda: pointer_guard.lock_owner(state)[0] and pointer_guard.lock_owner(state), "the new one")
        self.assertEqual(pid, row["pid"])
        until(lambda: json.loads(status.read_text()).get("pid") == pid, "the new guard's record")
        self.assertEqual(pointer_guard.ensure(state), {"pointer_guard": "running", "pid": pid})
        os.kill(pid, signal.SIGKILL)

    def test_pointer_guard_4_a_refused_placement_is_recorded_left_alone_and_the_pointer_still_returns(self):
        for mode, reason in (("refuse", "error"), ("snap", "macOS kept another arrangement"),
                             ("move-owner", "an owner's display moved")):
            with self.subTest(mode=mode):
                owners, at = GUARD_CONFIGS["external display to the right"]
                state, system = self.world(owners, at, place=mode)
                guard, clock = self.guard(system, state)
                self.run_for(guard, clock, 30)
                self.assertEqual(len(self.events(state, "place")), 1, "a refusal is not retried in a loop")
                self.assertIn(reason, guard.report["refusal"]["reason"])
                status = json.loads(pointer_guard.paths(state)["status"].read_text())
                self.assertEqual(status["refusal"], guard.report["refusal"])
                shared, owners_now = self.owners_and_shared(system)
                self.edit(state, pointer=[shared["rect"][0] + 500, shared["rect"][1] + 500])
                self.run_for(guard, clock, 1)
                point = system.pointer()
                self.assertTrue(any(pointer_guard.inside(point, row["rect"]) for row in owners_now), point)

    def test_pointer_guard_5_a_pointer_on_the_shared_display_is_back_within_one_second(self):
        for config in GUARD_CONFIGS:
            state, system, guard, clock = self.place(config)
            shared, owners = self.owners_and_shared(system)
            x, y, w, h = shared["rect"]
            areas = [(x + ax + aw / 2, y + ay + ah / 2) for ax, ay, aw, ah in display_host.AREAS]
            (cx, cy), = [tuple(point) for point in guard.report["placement"]["corner_points"]]
            near = (cx + (1 if cx == x else -1), cy + (1 if cy == y else -1))
            far = (x + w - 1 if cx == x else x, y + h - 1 if cy == y else y)
            for point in [*areas, near, far]:
                for buttons in (0, 1):
                    with self.subTest(config=config, point=point, buttons=buttons):
                        self.edit(state, pointer=list(point), buttons=buttons)
                        self.run_for(guard, clock, 1.0)
                        now = system.pointer()
                        self.assertTrue(any(pointer_guard.inside(now, row["rect"]) for row in owners), now)
                        self.assertEqual(self.events(state, "warp")[-1]["buttons"], buttons)

    def test_pointer_guard_6_a_pointer_on_an_owner_display_is_never_moved(self):
        for config in GUARD_CONFIGS:
            state, system, guard, clock = self.place(config)
            for touched in (False, True):  # Before any placement too: a fresh guard on an edge arrangement.
                _, owners = self.owners_and_shared(system)
                for row in owners:
                    x, y, w, h = row["rect"]
                    for point in ((x + w / 2, y + h / 2), (x, y), (x + w - 1, y), (x, y + h - 1),
                                  (x + w - 1, y + h - 1), (x + w / 2, y), (x + w / 2, y + h - 1), (x, y + h / 2),
                                  (x + w - 1, y + h / 2), (x + w - 0.01, y + h - 0.01)):
                        with self.subTest(config=config, display=row["id"], point=point):
                            self.edit(state, pointer=list(point))
                            self.run_for(guard, clock, 1.5)
                            self.assertEqual(tuple(system.pointer()), tuple(point))
                self.assertEqual(self.events(state, "warp"), [])
                if not touched:
                    owners_, at = GUARD_CONFIGS[config]
                    state, system = self.world(owners_, at, place="refuse")
                    guard, clock = self.guard(system, state)

    def test_pointer_guard_7_starts_only_with_the_display_online_and_exits_when_it_goes(self):
        owners, at = GUARD_CONFIGS["built-in screen alone"]
        state, system = self.world(owners, at)
        self.edit(state, displays=[BUILTIN])
        self.assertEqual(pointer_guard.run(state), 0)
        self.assertEqual(pointer_guard.lock_owner(state), (False, None))
        self.assertEqual(pointer_guard.ensure(state)["pointer_guard"], "not started")
        self.edit(state, displays=[BUILTIN, SHARED_AT(*at)])
        guard = subprocess.Popen(pointer_guard.command(state), stdin=subprocess.DEVNULL, start_new_session=True)
        self.addCleanup(lambda: guard.poll() is None and guard.kill())
        until(lambda: pointer_guard.lock_owner(state)[0], "the guard running")
        # The guard's record, written once its placement child has finished, so the edit below is not overwritten.
        until(lambda: pointer_guard.paths(state)["status"].exists() and
              json.loads(pointer_guard.paths(state)["status"].read_text() or "{}").get("placed"), "the guard placing the display")
        self.edit(state, displays=[BUILTIN])
        gone = time.monotonic()
        self.assertEqual(guard.wait(timeout=30), 0)
        self.assertLess(time.monotonic() - gone, 30)
        self.assertEqual(json.loads(pointer_guard.paths(state)["status"].read_text())["outcome"], "display_gone")
        # A private state folder with no faked world touches nothing real and starts nothing.
        bare = state.parent / "bare"
        self.assertIsNone(pointer_guard.system_for(bare))
        self.assertEqual(pointer_guard.ensure(bare)["pointer_guard"], "not started")

    def test_pointer_guard_7_returns_a_real_time_pointer_within_one_second(self):
        owners, at = GUARD_CONFIGS["built-in screen alone"]
        state, system = self.world(owners, at)
        guard = subprocess.Popen(pointer_guard.command(state), stdin=subprocess.DEVNULL, start_new_session=True)
        self.addCleanup(lambda: guard.poll() is None and guard.kill())
        until(lambda: self.events(state, "place"), "the guard placing the display")
        time.sleep(1.2)
        shared, _ = self.owners_and_shared(system)
        for buttons in (0, 1):
            self.edit(state, pointer=[shared["rect"][0] + 900, shared["rect"][1] + 600], buttons=buttons)
            moved = time.monotonic()
            until(lambda: pointer_guard.inside(system.pointer(), BUILTIN["rect"]), "the pointer back", seconds=1.0)
            self.assertLess(time.monotonic() - moved, 1.0)
        guard.terminate()
        guard.wait(timeout=10)

    def test_pointer_guard_8_three_starts_leave_one_guard(self):
        owners, at = GUARD_CONFIGS["built-in screen alone"]
        state, _ = self.world(owners, at)
        procs = [subprocess.Popen(pointer_guard.command(state), stdin=subprocess.DEVNULL, start_new_session=True)
                 for _ in range(3)]
        self.addCleanup(lambda: [proc.kill() for proc in procs if proc.poll() is None])
        until(lambda: sum(proc.poll() is not None for proc in procs) == 2, "two starts to lose the race")
        self.assertEqual(sorted(proc.returncode for proc in procs if proc.poll() is not None),
                         [pointer_guard.LOST_RACE_EXIT] * 2)
        survivor, = [proc for proc in procs if proc.poll() is None]
        self.assertEqual(pointer_guard.lock_owner(state), (True, survivor.pid))
        self.assertEqual(pointer_guard.ensure(state), {"pointer_guard": "running", "pid": survivor.pid})
        # Three ensures together also leave one.
        survivor.kill()
        survivor.wait()
        rows = [pointer_guard.ensure(state) for _ in range(3)]
        until(lambda: pointer_guard.lock_owner(state)[0], "one guard")
        time.sleep(1)
        live = [row["pid"] for row in rows if row.get("pid") and alive(row["pid"])]
        self.assertEqual(live, [pointer_guard.lock_owner(state)[1]])
        os.kill(live[0], signal.SIGKILL)

    def guarded_rig(self, **env):
        rig = Rig(self, **env)
        guard_state = rig.state / "pointer-guard"
        guard_state.mkdir(parents=True)
        owners, at = GUARD_CONFIGS["built-in screen alone"]
        world = {"displays": [BUILTIN, SHARED_AT(*at)], "pointer": [100, 100], "windows": [], "environments": {},
                 "configure_freezes": True}
        pointer_guard.paths(guard_state)["world"].write_text(json.dumps(world))
        return rig, guard_state

    def test_pointer_guard_8_a_lease_and_the_status_command_start_one_and_a_failed_start_is_reported(self):
        rig, guard_state = self.guarded_rig()
        first = rig.launch("first")
        first.ready()
        first.held()
        held, pid = until(lambda: pointer_guard.lock_owner(guard_state)[0] and pointer_guard.lock_owner(guard_state),
                          "the lease's guard")
        self.assertNotIn("pointer_guard_failed", first.text())
        second = rig.launch("second")
        second.ready()
        second.held()
        self.assertEqual(pointer_guard.lock_owner(guard_state), (True, pid), "a second lease starts no second guard")
        os.kill(pid, signal.SIGKILL)
        until(lambda: not pointer_guard.lock_owner(guard_state)[0], "the guard gone")
        report = rig.report()["pointer_guard"]
        self.assertEqual(report["start"]["pointer_guard"], "started")
        until(lambda: pointer_guard.lock_owner(guard_state)[0], "the status command's guard")
        for run in (first, second):
            run.release()
            self.assertEqual(run.wait(), 0, run.text())
        # A lease whose guard cannot start goes on and says so.
        failing, failing_state = self.guarded_rig(TEST_GUARD_FAIL="1")
        run = failing.launch("lease")
        run.ready()
        run.held()
        run.release()
        self.assertEqual(run.wait(), 0, run.text())
        row = run.row("pointer_guard_failed")
        self.assertIn("injected pointer guard failure", row["reason"])
        self.assertFalse(pointer_guard.lock_owner(failing_state)[0])

    def test_pointer_guard_9_killing_the_guard_leaves_the_host_display_and_leases(self):
        rig, guard_state = self.guarded_rig()
        first = rig.launch("first")
        lease = first.ready()
        first.held()
        _, pid = until(lambda: pointer_guard.lock_owner(guard_state)[0] and pointer_guard.lock_owner(guard_state),
                       "the guard")
        before = rig.status()
        os.kill(pid, signal.SIGKILL)
        until(lambda: not alive(pid), "the guard killed")
        time.sleep(1)
        after = rig.status()
        self.assertIsNotNone(after, "the host is still serving")
        self.assertEqual((after["display_id"], after["areas"]), (before["display_id"], before["areas"]))
        self.assertEqual(after["areas"][lease["area"] - 1]["state"], "held")
        self.assertIsNone(first.proc.poll())
        self.assertEqual(len(rig.events("create")), 1)
        second = rig.launch("second")
        second.ready()
        second.held()
        _, again = until(lambda: pointer_guard.lock_owner(guard_state)[0] and pointer_guard.lock_owner(guard_state),
                         "the next lease's guard")
        self.assertNotEqual(again, pid)
        for run in (first, second):
            run.release()
            self.assertEqual(run.wait(), 0, run.text())

    def test_pointer_guard_10_the_status_command_reports_the_guard_and_placement(self):
        rig, guard_state = self.guarded_rig()
        report = rig.report()["pointer_guard"]
        self.assertEqual(report["start"]["pointer_guard"], "started")
        until(lambda: self.events(guard_state, "place"), "the placement")
        time.sleep(0.5)
        report = rig.report()["pointer_guard"]
        self.assertTrue(report["running"])
        self.assertEqual(report["start"]["pointer_guard"], "running")
        self.assertEqual(report["placement"]["touch"], "corner")
        self.assertEqual(report["placement"]["shared"][:2], [1728, 1117])
        self.assertIsNone(report["refusal"])
        os.kill(report["pid"], signal.SIGKILL)
        world = json.loads(pointer_guard.paths(guard_state)["world"].read_text())
        world["displays"] = [BUILTIN]
        pointer_guard.paths(guard_state)["world"].write_text(json.dumps(world))
        report = rig.report()["pointer_guard"]
        self.assertFalse(report["running"])
        self.assertEqual(report["placement"], {"online": False})
        self.assertEqual(report["start"]["pointer_guard"], "not started")

    def test_pointer_guard_11_the_audit_names_a_checkout_whose_leases_start_no_guard(self):
        launcher = (SCRIPTS_DIR / "background_launch.py").read_text()
        self.assertEqual(launcher.count("        start_pointer_guard()\n"), 1)
        with tempfile.TemporaryDirectory(prefix="wp19-audit-") as directory:
            paths = {}
            for name in ("current", "no-guard-script", "lease-starts-none"):
                checkout = Path(directory) / name
                shutil.copytree(SCRIPTS_DIR, checkout / "scripts", ignore=shutil.ignore_patterns("__pycache__"))
                paths[name] = checkout
            (paths["no-guard-script"] / "scripts/pointer_guard.py").unlink()
            (paths["lease-starts-none"] / "scripts/background_launch.py").write_text(
                launcher.replace("        start_pointer_guard()\n", ""))
            result = subprocess.run([sys.executable, str(SCRIPTS_DIR / "display_host.py"), "audit", "--only", "--json",
                                     *map(str, paths.values())], capture_output=True, text=True, timeout=120)
        self.assertEqual(result.returncode, 1, result.stderr)
        rows = {Path(row["path"]).name: row for row in map(json.loads, result.stdout.splitlines())}
        self.assertEqual((rows["current"]["verdict"], rows["current"]["findings"]), ("pass", []))
        for name in ("no-guard-script", "lease-starts-none"):
            self.assertEqual(rows[name]["verdict"], "named", rows[name])
            self.assertTrue(any("start no pointer guard" in text for text in rows[name]["findings"]), rows[name])

    def test_pointer_guard_documented(self):
        capture = " ".join((SCRIPTS_DIR.parent / "docs/CAPTURE.md").read_text().split())
        for phrase in ("scripts/pointer_guard.py", "meets the owner's displays at one corner point",
                       "moved to the nearest point of the owner's screens within a second",
                       "a pointer on an owner's screen is never moved", "Its `pointer_guard` part says whether a pointer guard is running",
                       "names a checkout whose leases start no pointer guard"):
            self.assertIn(phrase, capture)

    def test_pointer_guard_uses_no_grant_and_reaches_nothing_of_the_host(self):
        source = (SCRIPTS_DIR / "pointer_guard.py").read_text()
        code = "\n".join(line for line in source.splitlines() if not line.lstrip().startswith("#"))
        code = re.sub(r'"""(.*?)"""', "", code, flags=re.S)
        for forbidden in ("CGEventTapCreate", "CGEventPost", "AXIsProcessTrusted", "AXUIElement", "CGDisplayCreateImage",
                          "CGWindowListCreateImage", "ScreenCaptureKit", "CGRequestScreenCaptureAccess",
                          "CGPreflight", "IOHIDRequestAccess", "IOPMAssertion", "caffeinate", "NSWindow", "AppKit",
                          "display_host", "socket", "CGDisplaySetDisplayMode", "CGConfigureDisplayMirrorOfDisplay",
                          "CGConfigureDisplayWithDisplayMode"):
            with self.subTest(call=forbidden):
                self.assertNotIn(forbidden, code)
        # Its one signal ends an older guard, the PID that holds the guard's own lock and wrote its status.
        self.assertEqual(code.count("kill("), 1)
        self.assertEqual(code.count("os.kill(pid, signal.SIGTERM)"), 1)
        self.assertEqual(code.count("CGConfigureDisplayOrigin(config"), 1)
        # The guard places only through its child; only the child's place_once configures a display.
        self.assertEqual(code.count("system.place("), 1)
        self.assertEqual(code.count("return system.place(display, origin)"), 1)
        self.assertEqual(code.count("self.placer("), 1)
        self.assertEqual(code.count("self.system.warp("), 1)


def sleeper_world(**changes):
    """A faked Mac for the display sleeper: the built-in panel lit, nothing holding the display, the owner away for
    twenty minutes under a ten-minute display-sleep time, and Screen Sharing not connected."""
    world = {"panel": {"online": True, "asleep": False}, "prevented": False, "user_active": False,
             "last_input": 1000.0 - 1200, "display_sleep_s": 600, "screen_sharing": False, "assertions": [],
             "after_sleep": "asleep"}
    world.update(changes)
    return world


LISTED = {
    "lease": {"pid": 51595, "process": "virtual-display", "type": "NoDisplaySleepAssertion",
              "name": "Thrum shared display lease"},
    "caffeinate": {"pid": 4923, "process": "caffeinate", "type": "PreventUserIdleDisplaySleep",
                   "name": "caffeinate command-line tool"},
    "another app": {"pid": 909, "process": "Google Chrome", "type": "NoDisplaySleepAssertion", "name": "Video Wake Lock"},
    "stale": {"pid": 661, "process": "coreaudiod", "type": "PreventUserIdleDisplaySleep",
              "name": "com.apple.audio.context217.preventuseridledisplaysleep"},
}


class DisplaySleeperTests(unittest.TestCase):
    """WP20: the display sleeper and the wake gate, with the panel's state, the system's assertion state, the owner's
    last input, the display-sleep time, the clock and the sleep call faked in a state folder of the test's own, so no
    test wakes or sleeps a real display."""

    def setUp(self):
        self.clock = [1000.0]

    def state(self, settings=None, **changes):
        state = Path(tempfile.mkdtemp(prefix="wp20-", dir="/tmp")) / "display-sleeper"
        state.mkdir()
        self.addCleanup(shutil.rmtree, state.parent, True)
        display_sleeper.paths(state)["world"].write_text(json.dumps(sleeper_world(**changes)))
        if settings is not None:
            display_sleeper.paths(state)["settings"].write_text(json.dumps(settings))
        return state

    def edit(self, state, **changes):
        path = display_sleeper.paths(state)["world"]
        world = json.loads(path.read_text())
        world.update(changes)
        path.write_text(json.dumps(world))

    def sleeper(self, state):
        system = display_sleeper.system_for(state, clock=lambda: self.clock[0])
        self.assertIsInstance(system, display_sleeper.FileWorld)
        return display_sleeper.Sleeper(system, state, clock=lambda: self.clock[0],
                                       now=lambda: 1.8e9 + self.clock[0])

    def run_for(self, sleeper, seconds, each=None):
        end = self.clock[0] + seconds
        while self.clock[0] < end:
            if each is not None:
                each()
            self.clock[0] += sleeper.step()

    def sleeps(self, state):
        path = display_sleeper.paths(state)["events"]
        rows = [json.loads(line) for line in path.read_text().splitlines()] if path.exists() else []
        return [row for row in rows if row["event"] == "sleep"]

    def logged(self, state, event):
        path = display_sleeper.paths(state)["log"]
        rows = [json.loads(line) for line in path.read_text().splitlines()] if path.exists() else []
        return [row for row in rows if row["event"] == event]

    def test_display_sleeper_1_sleeps_once_after_the_margin_and_none_before(self):
        state = self.state()
        sleeper = self.sleeper(state)
        start = self.clock[0]
        self.run_for(sleeper, 29)
        self.assertEqual(self.sleeps(state), [], "no sleep inside the margin")
        self.run_for(sleeper, 31)
        sleeps = self.sleeps(state)
        self.assertEqual(len(sleeps), 1, sleeps)
        self.assertGreaterEqual(sleeps[0]["t"] - start, display_sleeper.DEFAULTS["margin_s"])
        self.assertLessEqual(sleeps[0]["t"] - start, display_sleeper.DEFAULTS["margin_s"] + display_sleeper.POLL_LIT)
        self.run_for(sleeper, 600)
        self.assertEqual(len(self.sleeps(state)), 1, "an asleep panel is not slept again")
        self.assertEqual(len(self.logged(state, "sleep")), 1)

    def test_display_sleeper_1_a_changed_margin_is_read_on_the_next_pass(self):
        state = self.state(settings={"margin_s": 90})
        sleeper = self.sleeper(state)
        start = self.clock[0]
        self.run_for(sleeper, 120)
        self.assertGreaterEqual(self.sleeps(state)[0]["t"] - start, 90)

    def never_sleeps(self, state, seconds=3600, each=None):
        sleeper = self.sleeper(state)
        self.run_for(sleeper, seconds, each)
        self.assertEqual(self.sleeps(state), [])
        return sleeper

    def test_display_sleeper_2_no_sleep_while_anything_holds_or_the_owner_is_here(self):
        cases = {
            "owner's input newer than the owner-away time": ({}, display_sleeper.OWNER_HERE),
            "a lease's assertion": ({"prevented": True, "assertions": [LISTED["lease"]]}, display_sleeper.PREVENTED),
            "a caffeinate": ({"prevented": True, "assertions": [LISTED["caffeinate"]]}, display_sleeper.PREVENTED),
            "another app": ({"prevented": True, "assertions": [LISTED["another app"]]}, display_sleeper.PREVENTED),
            "user activity declared": ({"user_active": True}, display_sleeper.USER_ACTIVE),
            "Screen Sharing connected": ({"screen_sharing": True}, display_sleeper.SCREEN_SHARING),
            "the panel already asleep": ({"panel": {"online": True, "asleep": True}}, display_sleeper.PANEL_ASLEEP),
            "no built-in panel online": ({"panel": {"online": False, "asleep": None}}, display_sleeper.PANEL_ABSENT),
        }
        for label, (changes, reason) in cases.items():
            with self.subTest(label):
                self.clock[0] = 1000.0
                state = self.state(**changes)
                each = None
                if label.startswith("owner"):
                    # The owner touches the Mac every five minutes, inside the ten-minute owner-away time.
                    each = lambda: self.edit(state, last_input=self.clock[0] - (self.clock[0] % 300))
                sleeper = self.never_sleeps(state, each=each)
                self.assertIn(reason, sleeper.report["waiting_for"])

    def test_display_sleeper_2_no_sleep_while_the_wake_gate_is_held(self):
        state = self.state()
        with display_sleeper.wake_gate(state) as held:
            self.assertTrue(held)
            sleeper = self.never_sleeps(state, seconds=600)
        self.assertEqual(sleeper.report["waiting_for"], [display_sleeper.GATE_HELD])
        self.run_for(sleeper, 40)
        self.assertEqual(len(self.sleeps(state)), 1, "the gate let go, the margin runs and the sleep comes")

    def test_display_sleeper_3_any_condition_during_the_margin_starts_it_again(self):
        conditions = {"owner input": {"last_input": None}, "prevented": {"prevented": True},
                      "user activity": {"user_active": True}, "Screen Sharing": {"screen_sharing": True},
                      "panel asleep": {"panel": {"online": True, "asleep": True}},
                      "no panel": {"panel": {"online": False, "asleep": None}}, "gate": None}
        for label, change in conditions.items():
            with self.subTest(label):
                self.clock[0] = 1000.0
                state = self.state()
                sleeper = self.sleeper(state)
                self.run_for(sleeper, 20)
                if change is None:
                    with display_sleeper.wake_gate(state):
                        self.run_for(sleeper, 2)
                else:
                    if change.get("last_input", 0) is None:
                        change = {"last_input": self.clock[0]}
                        self.edit(state, **change)
                        self.run_for(sleeper, 2)
                        # The owner leaves: their input ages past the owner-away time only after ten minutes.
                        self.run_for(sleeper, 600)
                    else:
                        self.edit(state, **change)
                        self.run_for(sleeper, 2)
                        self.edit(state, **{key: sleeper_world()[key] for key in change})
                cleared = self.clock[0]
                self.run_for(sleeper, 28)
                self.assertEqual(self.sleeps(state), [], "the margin started again")
                self.run_for(sleeper, 10)
                sleeps = self.sleeps(state)
                self.assertEqual(len(sleeps), 1, label)
                self.assertGreaterEqual(sleeps[0]["t"] - cleared, 30 - display_sleeper.POLL_LIT)

    def test_display_sleeper_4_a_listed_assertion_with_display_sleep_not_prevented_does_not_stop_it(self):
        state = self.state(prevented=False, assertions=[LISTED["stale"], LISTED["another app"]])
        self.run_for(self.sleeper(state), 40)
        self.assertEqual(len(self.sleeps(state)), 1)

    def test_display_sleeper_5_the_owner_away_time_is_the_system_display_sleep_time(self):
        cases = [  # (display-sleep seconds, owner's input age, settings, sleeps)
            (600, 9 * 60, None, False), (600, 11 * 60, None, True), (120, 3 * 60, None, True),
            (0, 3 * 3600, None, False), (600, 6 * 60, {"owner_away_s": 300}, True),
            (600, 4 * 60, {"owner_away_s": 300}, False), (120, 3 * 60, {"owner_away_s": 300}, False)]
        for display_sleep, age, settings, sleeps in cases:
            with self.subTest(display_sleep=display_sleep, age=age, settings=settings):
                self.clock[0] = 1000.0
                state = self.state(settings=settings, display_sleep_s=display_sleep, last_input=1000.0 - age)
                sleeper = self.sleeper(state)
                # Forty seconds: input nine minutes old is still under ten minutes old at the margin's end.
                self.run_for(sleeper, 40)
                self.assertEqual(bool(self.sleeps(state)), sleeps, sleeper.report)
                if not sleeps:
                    reason = display_sleeper.NEVER if display_sleep == 0 else display_sleeper.OWNER_HERE
                    self.assertIn(reason, sleeper.report["waiting_for"])
        # With display sleep set to never, no sleep however long it runs.
        self.clock[0] = 1000.0
        self.never_sleeps(self.state(display_sleep_s=0), seconds=4 * 3600)

    def test_display_sleeper_6_an_unreadable_reading_means_no_sleep_a_record_and_a_next_pass(self):
        for reading in ("panel", "holds", "owner_idle", "display_sleep", "screen_sharing"):
            with self.subTest(reading):
                self.clock[0] = 1000.0
                state = self.state(fail=[reading])
                sleeper = self.never_sleeps(state, seconds=300)
                self.assertEqual(sleeper.report["last_failure"]["reading"], reading)
                self.assertIn(f"injected {reading} failure", sleeper.report["last_failure"]["error"])
                self.assertGreater(sleeper.report["failures"], 100, "each pass goes on")
                self.edit(state, fail=[])
                self.run_for(sleeper, 40)
                self.assertEqual(len(self.sleeps(state)), 1, "the next readable passes sleep the display")

    def test_display_sleeper_6_a_reading_that_fails_at_the_last_readings_means_no_sleep(self):
        state = self.state()
        sleeper = self.sleeper(state)
        self.run_for(sleeper, 28)
        calls = []
        original = sleeper.system.screen_sharing

        def fails_inside_the_gate():
            calls.append(display_sleeper.gate_held(state))
            raise OSError("injected late failure")
        sleeper.system.screen_sharing = fails_inside_the_gate
        self.run_for(sleeper, 4)
        self.assertEqual(self.sleeps(state), [])
        self.assertEqual(sleeper.report["last_failure"]["reading"], "screen_sharing")
        sleeper.system.screen_sharing = original
        self.run_for(sleeper, 40)
        self.assertEqual(len(self.sleeps(state)), 1)

    def test_display_sleeper_7_three_sleeps_answered_by_a_lit_panel_stand_it_down_until_the_owner_returns(self):
        state = self.state(after_sleep="lit")
        sleeper = self.sleeper(state)
        self.run_for(sleeper, 9 * 60)
        self.assertEqual(len(self.sleeps(state)), 3)
        stood = self.logged(state, "stood_down")
        self.assertEqual(len(stood), 1)
        self.assertIn("until", stood[0])
        self.assertEqual(sleeper.report["stood_down"]["until"], "the owner's next input")
        self.run_for(sleeper, 3600)
        self.assertEqual(len(self.sleeps(state)), 3, "no further sleep call until the owner's input")
        self.assertIn(display_sleeper.STOOD_DOWN, sleeper.report["waiting_for"])
        # The owner comes back, then leaves: after the owner-away time and the margin, the sleeper acts again.
        self.edit(state, last_input=self.clock[0], after_sleep="asleep")
        self.run_for(sleeper, 600 + 40)
        self.assertEqual(len(self.sleeps(state)), 4)
        self.assertIsNone(sleeper.report["stood_down"])
        self.assertEqual(len(self.logged(state, "resumed")), 1)

    def test_display_sleeper_7_a_panel_lit_by_a_hold_or_the_owner_is_no_bounce(self):
        for label, change in (("a lease", {"prevented": True}), ("user activity", {"user_active": True}),
                              ("the owner", None)):
            with self.subTest(label):
                self.clock[0] = 1000.0
                state = self.state()
                sleeper = self.sleeper(state)
                for _ in range(4):
                    self.run_for(sleeper, 40)
                    count = len(self.sleeps(state))
                    self.edit(state, panel={"online": True, "asleep": False},
                              **(change or {"last_input": self.clock[0]}))
                    self.run_for(sleeper, 3)
                    self.edit(state, **({key: sleeper_world()[key] for key in change} if change else
                                        {"last_input": self.clock[0] - 1200}))
                    self.assertGreaterEqual(count, 1)
                self.assertIsNone(sleeper.report["stood_down"], label)
                self.assertEqual(self.logged(state, "stood_down"), [])

    def test_display_sleeper_8_the_sleeper_holds_the_gate_alone_for_its_last_readings_and_the_call(self):
        state = self.state()
        self.run_for(self.sleeper(state), 40)
        sleeps = self.sleeps(state)
        self.assertEqual(len(sleeps), 1)
        self.assertTrue(sleeps[0]["gate_held"], "the sleep call was made with the gate held alone")
        self.assertFalse(display_sleeper.gate_held(state), "and the gate let go after it")

    def test_display_sleeper_8_a_lease_holds_the_gate_until_its_assertion_is_active(self):
        rig = Rig(self)
        sleeper_state = rig.state / "display-sleeper"
        sleeper_state.mkdir(parents=True)
        display_sleeper.paths(sleeper_state)["world"].write_text(json.dumps(sleeper_world()))
        sleeper = self.sleeper(sleeper_state)
        self.run_for(sleeper, 20)  # The margin is running.
        marker = rig.dir / "gate-pause"
        run = rig.launch("lease", env={"TEST_GATE_PAUSE": str(marker), "TEST_GATE_PAUSE_S": "1.5"})
        for stage in ("acquire", "transfer"):
            until(lambda: Path(f"{marker}.{stage}").exists(), f"the lease inside its gate ({stage})")
            self.assertTrue(display_sleeper.gate_held(sleeper_state), stage)
            # The margin runs out while the lease is inside the gate: no sleep call.
            self.run_for(sleeper, 15)
            self.assertEqual(self.sleeps(sleeper_state), [], stage)
            self.assertIn(display_sleeper.GATE_HELD, sleeper.report["waiting_for"])
        ready = run.ready()
        self.assertTrue(ready["sleep_assertion"], "the helper's assertion is active at ready")
        until(lambda: not display_sleeper.gate_held(sleeper_state), "the gate free once the helper is ready")
        self.assertNotIn("wake_gate_not_held", run.text())
        # Now the system shows the lease's assertion, which holds the display for the lease's life.
        self.edit(sleeper_state, prevented=True, assertions=[LISTED["lease"]])
        self.run_for(sleeper, 120)
        self.assertEqual(self.sleeps(sleeper_state), [])
        run.held()
        run.release()
        self.assertEqual(run.wait(), 0, run.text())
        source = (SCRIPTS_DIR / "background_launch.py").read_text()
        lease = source[source.index("def virtual_display("):source.index("class DisplayDeferred")]
        gate = lease.index("with wake_gate():")
        self.assertLess(gate, lease.index("_acquire(binary"))
        self.assertLess(lease.index("_acquire(binary"), lease.index("_transfer_grant(ours"))
        block = lease[gate:lease.index("lease_deadline = ")]
        self.assertIn("_transfer_grant(ours", block, "the gate is held until the helper reports ready")

    def sleeper_rig(self, **env):
        rig = Rig(self, **env)
        state = rig.state / "display-sleeper"
        state.mkdir(parents=True)
        # The owner is at the Mac, so no rig's sleeper sleeps anything.
        display_sleeper.paths(state)["world"].write_text(json.dumps(sleeper_world(idle_s=0.0, last_input=None)
                                                                     | {"after_sleep": "asleep"}))
        world = json.loads(display_sleeper.paths(state)["world"].read_text())
        world.pop("last_input")
        display_sleeper.paths(state)["world"].write_text(json.dumps(world))
        return rig, state

    def test_display_sleeper_9_three_starts_leave_one_sleeper(self):
        _, state = self.sleeper_rig()
        procs = [subprocess.Popen(display_sleeper.command(state), stdin=subprocess.DEVNULL, start_new_session=True)
                 for _ in range(3)]
        self.addCleanup(lambda: [proc.kill() for proc in procs if proc.poll() is None])
        until(lambda: sum(proc.poll() is not None for proc in procs) == 2, "two starts to lose the race")
        self.assertEqual(sorted(proc.returncode for proc in procs if proc.poll() is not None),
                         [display_sleeper.LOST_RACE_EXIT] * 2)
        survivor, = [proc for proc in procs if proc.poll() is None]
        self.assertEqual(display_sleeper.lock_owner(state), (True, survivor.pid))
        self.assertEqual(display_sleeper.ensure(state), {"display_sleeper": "running", "pid": survivor.pid})
        survivor.kill()
        survivor.wait()
        rows = [display_sleeper.ensure(state) for _ in range(3)]
        until(lambda: display_sleeper.lock_owner(state)[0], "one sleeper")
        time.sleep(1)
        live = [row["pid"] for row in rows if row.get("pid") and alive(row["pid"])]
        self.assertEqual(live, [display_sleeper.lock_owner(state)[1]])
        os.kill(live[0], signal.SIGKILL)

    def test_display_sleeper_9_a_lease_and_the_status_command_start_one_and_the_stop_command_ends_it(self):
        rig, state = self.sleeper_rig()
        first = rig.launch("first")
        first.ready()
        first.held()
        _, pid = until(lambda: display_sleeper.lock_owner(state)[0] and display_sleeper.lock_owner(state),
                       "the lease's sleeper")
        self.assertNotIn("display_sleeper_failed", first.text())
        second = rig.launch("second")
        second.ready()
        second.held()
        self.assertEqual(display_sleeper.lock_owner(state), (True, pid), "a second lease starts no second sleeper")
        stopped = subprocess.run([sys.executable, str(SCRIPTS_DIR / "display_sleeper.py"), "stop", "--state",
                                  str(state)], capture_output=True, text=True, timeout=30)
        self.assertEqual(stopped.returncode, 0, stopped.stdout + stopped.stderr)
        self.assertEqual(json.loads(stopped.stdout)["result"], "stopped")
        self.assertFalse(alive(pid))
        self.assertEqual(json.loads(display_sleeper.paths(state)["status"].read_text())["outcome"], "stopped")
        for run in (first, second):
            self.assertIsNone(run.proc.poll(), "the stop command ends no lease")
        report = rig.report()["display_sleeper"]
        self.assertEqual(report["start"]["display_sleeper"], "started")
        _, by_status = until(lambda: display_sleeper.lock_owner(state)[0] and display_sleeper.lock_owner(state),
                             "the status command's sleeper")
        display_sleeper.stop(state)
        third = rig.launch("third")
        third.ready()
        third.held()
        _, again = until(lambda: display_sleeper.lock_owner(state)[0] and display_sleeper.lock_owner(state),
                         "the next lease's sleeper")
        self.assertNotIn(again, (pid, by_status))
        for run in (first, second, third):
            run.release()
            self.assertEqual(run.wait(), 0, run.text())

    def test_display_sleeper_9_a_lease_whose_sleeper_cannot_start_goes_on_and_says_so(self):
        rig, state = self.sleeper_rig(TEST_SLEEPER_FAIL="1")
        run = rig.launch("lease")
        run.ready()
        run.held()
        run.release()
        self.assertEqual(run.wait(), 0, run.text())
        row = run.row("display_sleeper_failed")
        self.assertIn("injected display sleeper failure", row["reason"])
        self.assertFalse(display_sleeper.lock_owner(state)[0])

    def test_display_sleeper_10_killing_the_sleeper_leaves_the_host_display_guard_and_leases(self):
        rig, state = self.sleeper_rig()
        guard_state = rig.state / "pointer-guard"
        guard_state.mkdir(parents=True)
        owners, at = GUARD_CONFIGS["built-in screen alone"]
        pointer_guard.paths(guard_state)["world"].write_text(json.dumps(
            {"displays": [BUILTIN, SHARED_AT(*at)], "pointer": [100, 100], "windows": [], "environments": {}}))
        first = rig.launch("first")
        lease = first.ready()
        first.held()
        _, pid = until(lambda: display_sleeper.lock_owner(state)[0] and display_sleeper.lock_owner(state),
                       "the sleeper")
        _, guard = until(lambda: pointer_guard.lock_owner(guard_state)[0] and pointer_guard.lock_owner(guard_state),
                         "the guard")
        before = rig.status()
        os.kill(pid, signal.SIGKILL)
        until(lambda: not alive(pid), "the sleeper killed")
        time.sleep(1)
        after = rig.status()
        self.assertIsNotNone(after, "the host is still serving")
        self.assertEqual((after["display_id"], after["areas"]), (before["display_id"], before["areas"]))
        self.assertEqual(after["areas"][lease["area"] - 1]["state"], "held")
        self.assertIsNone(first.proc.poll())
        self.assertEqual(pointer_guard.lock_owner(guard_state), (True, guard), "the pointer guard runs on")
        self.assertFalse(display_sleeper.gate_held(state), "a killed sleeper leaves no gate held")
        self.assertEqual(len(rig.events("create")), 1)
        second = rig.launch("second")
        second.ready()
        second.held()
        _, again = until(lambda: display_sleeper.lock_owner(state)[0] and display_sleeper.lock_owner(state),
                         "the next lease's sleeper")
        self.assertNotEqual(again, pid)
        for run in (first, second):
            run.release()
            self.assertEqual(run.wait(), 0, run.text())

    def test_display_sleeper_11_the_status_command_and_the_log_report_the_sleeper(self):
        rig, state = self.sleeper_rig()
        display_sleeper.paths(state)["settings"].write_text(json.dumps({"margin_s": 45, "owner_away_s": 240}))
        report = rig.report()["display_sleeper"]
        self.assertEqual(report["start"]["display_sleeper"], "started")
        until(lambda: display_sleeper.paths(state)["status"].exists(), "the sleeper's first pass")
        time.sleep(0.5)
        report = rig.report()["display_sleeper"]
        self.assertTrue(report["running"])
        self.assertEqual((report["margin_s"], report["owner_away_s"], report["owner_away_s_in_force"]), (45, 240, 240))
        self.assertEqual(report["last_refusal"]["reasons"], [display_sleeper.OWNER_HERE])
        self.assertIsNone(report["last_sleep"])
        os.kill(report["pid"], signal.SIGKILL)
        # A sleep and a standing down are each one line of the per-user log, and the report shows the last sleep.
        own = self.state(after_sleep="lit")
        sleeper = self.sleeper(own)
        self.run_for(sleeper, 9 * 60)
        rows = [json.loads(line) for line in display_sleeper.paths(own)["log"].read_text().splitlines()]
        self.assertEqual([row["event"] for row in rows], ["sleep", "sleep", "sleep", "stood_down"])
        shown = display_sleeper.report(own)
        self.assertEqual(shown["sleeps"], 3)
        self.assertEqual(shown["last_sleep"]["owner_away_s"], 600)
        self.assertEqual(shown["stood_down"]["until"], "the owner's next input")
        self.assertEqual(shown["owner_away_s"], "macOS's display-sleep time")

    def test_display_sleeper_12_the_audit_names_a_checkout_whose_leases_start_no_sleeper(self):
        launcher = (SCRIPTS_DIR / "background_launch.py").read_text()
        self.assertEqual(launcher.count("        start_display_sleeper()\n"), 1)
        self.assertEqual(launcher.count("        with wake_gate():\n"), 1)
        with tempfile.TemporaryDirectory(prefix="wp20-audit-") as directory:
            paths = {}
            for name in ("current", "no-sleeper-script", "lease-starts-none", "lease-takes-no-gate"):
                checkout = Path(directory) / name
                shutil.copytree(SCRIPTS_DIR, checkout / "scripts", ignore=shutil.ignore_patterns("__pycache__"))
                paths[name] = checkout
            (paths["no-sleeper-script"] / "scripts/display_sleeper.py").unlink()
            (paths["lease-starts-none"] / "scripts/background_launch.py").write_text(
                launcher.replace("        start_display_sleeper()\n", ""))
            (paths["lease-takes-no-gate"] / "scripts/background_launch.py").write_text(
                launcher.replace("        with wake_gate():\n", "        if True:\n"))
            result = subprocess.run([sys.executable, str(SCRIPTS_DIR / "display_host.py"), "audit", "--only", "--json",
                                     *map(str, paths.values())], capture_output=True, text=True, timeout=120)
        self.assertEqual(result.returncode, 1, result.stderr)
        rows = {Path(row["path"]).name: row for row in map(json.loads, result.stdout.splitlines())}
        self.assertEqual((rows["current"]["verdict"], rows["current"]["findings"]), ("pass", []))
        for name, words in (("no-sleeper-script", "start no display sleeper"),
                            ("lease-starts-none", "start no display sleeper"),
                            ("lease-takes-no-gate", "take no wake gate")):
            self.assertEqual(rows[name]["verdict"], "named", rows[name])
            self.assertTrue(any(words in text for text in rows[name]["findings"]), rows[name])

    def test_display_sleeper_writes_no_setting_and_reaches_nothing_of_the_host(self):
        source = (SCRIPTS_DIR / "display_sleeper.py").read_text()
        code = "\n".join(line for line in source.splitlines() if not line.lstrip().startswith("#"))
        code = re.sub(r'"""(.*?)"""', "", code, flags=re.S)
        for forbidden in ("IOPMAssertionCreate", "IOPMAssertionDeclare", "caffeinate", "IOPMSetPMPreferences",
                          "IOPMSetActivePMPreferences", "sudo", "\"-a\"", "\"-c\"", "\"-b\"", "NSWindow", "AppKit",
                          "display_host", "pointer_guard", "socket", "CGEventPost", "AXIsProcessTrusted",
                          "IOHIDRequestAccess", "CGRequestScreenCaptureAccess", "killpg"):
            with self.subTest(call=forbidden):
                self.assertNotIn(forbidden, code)
        self.assertEqual(re.findall(r'"/usr/bin/pmset", "[^"]*"', code), ['"/usr/bin/pmset", "displaysleepnow"'])
        self.assertEqual(code.count("os.kill("), 1, "only the stop command signals, and only the sleeper's own PID")
        self.assertEqual(code.count("self.system.sleep()"), 1)
        # The one sleep call is made inside the gate, after the last readings.
        try_sleep = code[code.index("def try_sleep"):code.index("def watch_sleep")]
        self.assertLess(try_sleep.index("gate_alone(self.state)"), try_sleep.index("self.read(full=True)"))
        self.assertLess(try_sleep.index("self.read(full=True)"), try_sleep.index("self.system.sleep()"))

    def test_display_sleeper_documented(self):
        capture = " ".join((SCRIPTS_DIR.parent / "docs/CAPTURE.md").read_text().split())
        for phrase in ("scripts/display_sleeper.py", "sleep margin", "owner-away time", "wake gate",
                       "Its `display_sleeper` part says whether a display sleeper is running",
                       "whose leases start no display sleeper", "settings.json"):
            self.assertIn(phrase, capture)


GATHER_SCALE = 10.0


def late():
    """How many seconds after its time a program may start: more on a Mac with more to run than it has processors."""
    return 1.5 * max(1.0, os.getloadavg()[0] / os.cpu_count())


class WakeGateTests(unittest.TestCase):
    """WP21.1: a lease wakes a sleeping panel itself, through the wake gate, and leases that find it asleep gather and
    start together on one wake. The panel, its wake and cycle, Screen Sharing and the lease's gathering clock are
    faked in a state folder of the test's own (the clock runs ten times faster), so no test wakes a real display."""

    def rig(self, gather_s=60, **world):
        base = time.time()
        rig = Rig(self, TEST_GATHER_CLOCK=f"{base:.6f}:{GATHER_SCALE}")
        rig.base = base
        state = rig.state / "display-sleeper"
        state.mkdir(parents=True)
        # The owner is at the Mac, so the leases' own sleeper never sleeps the faked panel.
        faked = sleeper_world(**{"panel": {"online": True, "asleep": True}, "record_reads": True, "idle_s": 0.0,
                                 **world})
        faked.pop("last_input")
        display_sleeper.paths(state)["world"].write_text(json.dumps(faked))
        display_sleeper.paths(state)["settings"].write_text(json.dumps({"gather_s": gather_s}))
        rig.sleeper = state
        return rig

    def real(self, rig, fake):
        """The real time at which the gathering clock read ``fake``."""
        return rig.base + (fake - rig.base) / GATHER_SCALE

    def world(self, rig):
        return json.loads(display_sleeper.paths(rig.sleeper)["world"].read_text())

    def edit(self, rig, **changes):
        world = self.world(rig)
        world.update(changes)
        partial = display_sleeper.paths(rig.sleeper)["world"].with_suffix(".edit")
        partial.write_text(json.dumps(world))
        partial.replace(display_sleeper.paths(rig.sleeper)["world"])

    def events(self, rig, kind=None):
        path = display_sleeper.paths(rig.sleeper)["events"]
        rows = [json.loads(line) for line in path.read_text().splitlines() if line.strip()] if path.exists() else []
        return [row for row in rows if kind is None or row["event"] == kind]

    def finish(self, *runs):
        for run in runs:
            run.release()
        for run in runs:
            self.assertEqual(run.wait(), 0, run.text())

    def test_wake_gate_1_a_lease_finding_the_panel_asleep_wakes_it_once_inside_the_gate_and_starts_once_lit(self):
        rig = self.rig(gather_s=0)
        run = rig.launch("lease")
        ready = run.ready()
        record = run.held()
        wakes = self.events(rig, "wake")
        self.assertEqual(len(wakes), 1, wakes)
        self.assertEqual(wakes[0]["name"], "Thrum lease wake", "declared under Thrum's name")
        self.assertEqual(wakes[0]["pid"], run.proc.pid)
        self.assertTrue(wakes[0]["gate_held"], "the wake is made inside the gate")
        self.assertTrue(wakes[0]["lit"])
        self.assertLess(wakes[0]["unix"], record["t"], "the command starts only after the panel reports lit")
        reads = [row for row in self.events(rig, "panel") if row["pid"] == run.proc.pid]
        self.assertTrue(reads and all(row["gate_held"] for row in reads), "every reading of the panel is in the gate")
        self.assertTrue(reads[0]["asleep"], "the first reading found it asleep")
        self.assertTrue(ready["sleep_assertion"], "the helper's assertion is active at ready")
        released = self.events(rig, "wake_released")
        self.assertEqual([row["assertion"] for row in released], [wakes[0]["assertion"]])
        self.assertLess(released[0]["unix"], record["t"])
        self.assertEqual(self.world(rig)["wake_assertions"], [], "no declaration of the lease's remains")
        until(lambda: not display_sleeper.gate_held(rig.sleeper), "the gate free once the helper is ready")
        self.assertEqual((ready["panel"]["panel"], ready["panel"]["woke"], ready["panel"]["wakes"]),
                         ("asleep", True, 1))
        self.assertFalse(self.world(rig)["panel"]["asleep"])
        source = (SCRIPTS_DIR / "background_launch.py").read_text()
        lease = source[source.index("def virtual_display("):source.index("class DisplayDeferred")]
        block = lease[lease.index("with wake_gate():"):lease.index("lease_deadline = ")]
        self.assertLess(block.index("panel_for_start("), block.index("_acquire(binary"))
        self.assertLess(block.index("_transfer_grant(ours"), block.index("woken.release(assertion)"))
        self.finish(run)

    def test_wake_gate_2_a_lease_finding_the_panel_lit_makes_no_wake_and_waits_for_no_gather(self):
        rig = self.rig(panel={"online": True, "asleep": False})
        started = time.time()
        run = rig.launch("lease")
        ready = run.ready()
        record = run.held()
        self.assertEqual(self.events(rig, "wake"), [])
        self.assertEqual((ready["panel"]["panel"], ready["waited_s"], ready["panel"]["woke"]), ("lit", 0.0, False))
        self.assertLess(record["t"] - started, 60 / GATHER_SCALE / 2, "no gather time passed")
        self.assertEqual(display_sleeper.gathering(rig.sleeper), [])
        self.finish(run)

    def test_wake_gate_3_a_panel_dark_after_a_wake_is_cycled_and_woken_again_or_the_lease_ends_75(self):
        rig = self.rig(gather_s=0, wake="lit_after_cycle")
        run = rig.launch("cycled")
        ready = run.ready()
        run.held()
        self.assertEqual([row["event"] for row in self.events(rig) if row["event"] in ("wake", "cycle")],
                         ["wake", "cycle", "wake"])
        self.assertEqual((ready["panel"]["wakes"], ready["panel"]["cycled"]), (2, True))
        self.finish(run)

        rig = self.rig(gather_s=0, wake="dark")
        run = rig.launch("dark")
        self.assertEqual(run.wait(), 75, run.text())
        self.assertEqual([row["event"] for row in self.events(rig) if row["event"] in ("wake", "cycle")],
                         ["wake", "cycle", "wake"])
        deferred = run.row("deferred")
        self.assertEqual(deferred["operation"], "wake the built-in panel")
        self.assertIn("built-in panel", deferred["reason"])
        self.assertIsNone(rig.record("dark"), "its command never started")
        self.assertIsNone(run.row("ready"))
        self.assertEqual(self.world(rig)["wake_assertions"], [], "no declaration of its own remains")
        self.assertEqual(len(self.events(rig, "wake_released")), 2)
        status = rig.status()
        self.assertTrue(status is None or all(row["state"] == "free" for row in status["areas"]), status)
        self.assertEqual(rig.host_log("granted"), [], "it asked for no area")
        self.assertFalse(display_sleeper.gate_held(rig.sleeper))
        self.assertEqual(display_sleeper.gathering(rig.sleeper), [])

    def test_wake_gate_4_two_leases_asking_twenty_seconds_apart_start_together_sixty_seconds_after_the_first(self):
        rig = self.rig(gather_s=60)
        first = rig.launch("first")
        until(lambda: display_sleeper.gathering(rig.sleeper), "the first lease waiting")
        time.sleep(20 / GATHER_SCALE)
        second = rig.launch("second")
        one, two = first.ready(seconds=40), second.ready(seconds=40)
        a, b = first.held(), second.held()
        p1, p2 = one["panel"], two["panel"]
        self.assertEqual(p1["anchor"], p1["asked"], "the first lease's gather counts from its own asking")
        self.assertEqual(p2["anchor"], p1["asked"], "the second's counts from the first's")
        self.assertTrue(15 <= p2["asked"] - p1["asked"] <= 30, (p1, p2))
        self.assertEqual((p1["starts_by"], p2["starts_by"]), (p1["asked"] + 60, p1["asked"] + 60))
        self.assertTrue(60 <= one["waited_s"] <= 60 + 2 * GATHER_SCALE * 0.25, one["waited_s"])
        self.assertTrue(abs((p2["asked"] + two["waited_s"]) - (p1["asked"] + one["waited_s"])) <= GATHER_SCALE * 0.5)
        first_start = a["t"] - self.real(rig, p1["asked"])
        self.assertTrue(60 / GATHER_SCALE <= first_start <= 60 / GATHER_SCALE + late(), first_start)
        self.assertLess(abs(a["t"] - b["t"]), 1.0, "the two commands start at the same moment")
        wakes = self.events(rig, "wake")
        self.assertEqual(len(wakes), 1, "one wake for the two")
        self.assertEqual(sorted([p1["woke"], p2["woke"]]), [False, True])
        self.finish(first, second)

    def test_wake_gate_5_leases_start_as_soon_as_one_waits_for_each_run_area(self):
        rig = self.rig(gather_s=60)
        started = time.time()
        runs = [rig.launch(f"area{index}") for index in range(len(display_host.AREAS))]
        readies = [run.ready(seconds=40) for run in runs]
        records = [run.held() for run in runs]
        self.assertLess(max(record["t"] for record in records) - started, 60 / GATHER_SCALE * 0.75,
                        "they started well before the gather time")
        self.assertIn("areas", [ready["panel"]["started_by"] for ready in readies])
        self.assertEqual(len(self.events(rig, "wake")), 1)
        self.assertEqual(len({ready["area"] for ready in readies}), len(runs))
        self.finish(*runs)

    def test_wake_gate_6_waiting_leases_start_when_anything_else_lights_the_panel_with_no_wake_of_their_own(self):
        rig = self.rig(gather_s=60)
        runs = [rig.launch("one"), rig.launch("two")]
        until(lambda: len(display_sleeper.gathering(rig.sleeper)) == 2, "two leases waiting")
        lit_at = time.time()
        self.edit(rig, panel={"online": True, "asleep": False})
        readies = [run.ready() for run in runs]
        records = [run.held() for run in runs]
        self.assertLess(max(record["t"] for record in records) - lit_at, 60 / GATHER_SCALE / 2)
        self.assertEqual(self.events(rig, "wake"), [])
        self.assertEqual([ready["panel"]["started_by"] for ready in readies], ["lit", "lit"])
        self.assertEqual([ready["panel"]["woke"] for ready in readies], [False, False])
        self.finish(*runs)

    def test_wake_gate_7_with_the_gather_time_at_0_a_lease_wakes_and_starts_at_once(self):
        rig = self.rig(gather_s=0)
        started = time.time()
        run = rig.launch("lease")
        ready = run.ready()
        record = run.held()
        self.assertLess(ready["waited_s"], 1.0, ready["panel"])
        self.assertLess(record["t"] - started, 60 / GATHER_SCALE / 2)
        self.assertEqual(len(self.events(rig, "wake")), 1)
        self.finish(run)

    def test_wake_gate_8_a_leases_limit_counts_from_its_start_and_its_receipt_says_how_long_it_waited(self):
        rig = self.rig(gather_s=60)
        run = rig.launch("limited", args=("--limit", "3"))
        ready = run.ready(seconds=40)
        record = run.held()
        self.assertTrue(60 <= ready["waited_s"] <= 65, ready)
        self.assertEqual(ready["panel"]["waited_s"], ready["waited_s"])
        waited_real = record["t"] - self.real(rig, ready["panel"]["asked"])
        self.assertGreater(waited_real, 3, "it waited longer than its limit before it started")
        self.assertTrue(2.5 <= ready["lease_deadline"] - record["t"] <= 3.0, (ready["lease_deadline"], record["t"]))
        self.assertEqual(run.wait(), background_launch.LEASE_ENDED_EXIT, run.text())
        ended = time.time()
        self.assertGreater(ended - record["t"], 2.5, "the limit ran from the start, not from the asking")
        self.assertEqual(run.row("released")["reason"], "limit")

    def test_wake_gate_9_a_waiting_lease_interrupted_or_whose_run_is_gone_leaves_and_the_others_start_on_time(self):
        rig = self.rig(gather_s=60)
        interrupted = rig.launch("interrupted")
        until(lambda: display_sleeper.gathering(rig.sleeper), "the first lease waiting")
        anchor = display_sleeper.gathering(rig.sleeper)[0]["asked"]
        parent = ("import subprocess, sys\n"
                  "launcher = subprocess.Popen(sys.argv[2:], stderr=open(sys.argv[1], 'w'))\n"
                  "print(launcher.pid, flush=True)\n"
                  "import time; time.sleep(600)\n")
        log = rig.dir / "orphan.log"
        proc = subprocess.Popen([sys.executable, "-c", parent, str(log), sys.executable,  # noqa: SIM115 -- subprocess lifetime managed by test harness
                                 str(rig.dir / "launcher_driver.py"), "--", sys.executable, str(rig.dir / "hold.py"),
                                 "orphan", str(rig.dir)],
                                env=rig.env, stdout=subprocess.PIPE, text=True, start_new_session=True)
        rig.runs.append(Run(rig, "orphan-parent", proc, log))
        orphan = int(proc.stdout.readline())
        stays = rig.launch("stays")
        until(lambda: len(display_sleeper.gathering(rig.sleeper)) == 3, "three leases waiting")
        os.kill(interrupted.proc.pid, signal.SIGTERM)
        proc.kill()
        proc.wait(timeout=5)
        self.assertEqual(interrupted.wait(), background_launch.LEASE_ENDED_EXIT, interrupted.text())
        self.assertIn("lease ended: signal", interrupted.text())
        until(lambda: not alive(orphan), "the orphaned lease's end")
        self.assertIn("lease ended: run_gone", log.read_text())
        until(lambda: len(display_sleeper.gathering(rig.sleeper)) == 1, "one lease left waiting")
        ready = stays.ready(seconds=40)
        record = stays.held()
        self.assertEqual(ready["panel"]["anchor"], anchor, "the one left still counts from the first's asking")
        self.assertEqual(ready["panel"]["starts_by"], anchor + 60)
        start = record["t"] - self.real(rig, anchor)
        self.assertTrue(60 / GATHER_SCALE <= start <= 60 / GATHER_SCALE + late(), start)
        self.assertIsNone(rig.record("interrupted"))
        self.assertIsNone(rig.record("orphan"))
        self.assertEqual(len(self.events(rig, "wake")), 1)
        self.finish(stays)

    def test_wake_gate_10_a_nested_lease_and_one_under_screen_sharing_or_with_no_panel_neither_wake_nor_wait(self):
        rig = self.rig(gather_s=60)
        nested = rig.launch("nested", env={"THRUM_DISPLAY": "Thrum Shared Display#area=1:0,0,960,540",
                                           "THRUM_VIRTUAL_DISPLAY_ID": str(FAKE_ID)})
        started = time.time()
        record = nested.held()
        self.assertLess(record["t"] - started, 60 / GATHER_SCALE / 2)
        self.assertIsNone(nested.row("ready"), "a nested lease asks for nothing")
        self.finish(nested)
        for name, world, panel in (("sharing", {"screen_sharing": True}, "screen_sharing"),
                                   ("no-panel", {"panel": {"online": False, "asleep": None}}, "absent")):
            rig = self.rig(gather_s=60, **world)
            started = time.time()
            run = rig.launch(name)
            ready = run.ready()
            record = run.held()
            self.assertEqual((ready["panel"]["panel"], ready["waited_s"]), (panel, 0.0), name)
            self.assertLess(record["t"] - started, 60 / GATHER_SCALE / 2, name)
            self.assertEqual(self.events(rig, "wake"), [], name)
            self.finish(run)

    def test_wake_gate_11_the_status_command_prints_the_gather_time_and_the_leases_waiting(self):
        rig = self.rig(gather_s=60)
        runs = [rig.launch("one"), rig.launch("two")]
        until(lambda: len(display_sleeper.gathering(rig.sleeper)) == 2, "two leases waiting")
        shown = rig.report()["display_sleeper"]
        self.assertEqual(shown["gather_s"], 60)
        waiting = shown["leases_waiting"]
        self.assertEqual(sorted(row["pid"] for row in waiting), sorted(run.proc.pid for run in runs))
        self.assertTrue(all(row["starts_by"] == waiting[0]["anchor"] + 60 for row in waiting), waiting)
        for run in runs:
            run.ready(seconds=40)
        self.assertEqual(rig.report()["display_sleeper"]["leases_waiting"], [])
        self.finish(*runs)

    def test_wake_gate_documented(self):
        capture = " ".join((SCRIPTS_DIR.parent / "docs/CAPTURE.md").read_text().split())
        for phrase in ("wakes nothing itself", "gather time", "gather_s", "leases_waiting"):
            self.assertIn(phrase, capture)


class SystemReportTests(unittest.TestCase):
    """WP17: Mac power, process and log readers decode raw stdout/stderr with UTF-8 replacement."""

    @staticmethod
    def _emit_bytes(expected_prefix, stdout_bytes, stderr_bytes=b"", returncode=0):
        real_run = subprocess.run

        def fake_run(args, *positional, **kwargs):
            if list(args[:len(expected_prefix)]) != list(expected_prefix):
                raise AssertionError(f"unexpected command {args!r}, expected prefix {expected_prefix!r}")
            emitter = (
                "import sys; "
                f"sys.stdout.buffer.write({stdout_bytes!r}); "
                f"sys.stderr.buffer.write({stderr_bytes!r}); "
                f"sys.exit({returncode!r})"
            )
            return real_run([sys.executable, "-c", emitter], *positional, **kwargs)

        return fake_run

    def test_assertion_readers_return_only_requested_pid_with_malformed_bytes(self):
        import check_background_windows
        import check_background_windows_core

        stdout = (
            b"2026-12-14 12:00:00 +0000\n"
            b"Listed by owning process:\n"
            b"   pid 111(App\xa5Name): [0x00000001] 00:01:00 PreventUserIdleDisplaySleep named: \"Other \xa5 Hold\"\n"
            b"   pid 4242(virtual-display): [0x00000002] 00:00:05 PreventUserIdleDisplaySleep named: \"Lease \xff Hold\"\n"
            b"   pid 9999(Other): [0x00000003] 00:00:01 PreventUserIdleSystemSleep named: \"After\"\n"
        )
        stderr = b"pmset stderr noise \xa5\xff\n"
        fake = self._emit_bytes(["/usr/bin/pmset", "-g", "assertions"], stdout, stderr)

        with mock.patch.object(subprocess, "run", side_effect=fake):
            idle_rows = assertions_owned_by([4242])
        with mock.patch.object(check_background_windows_core.subprocess, "run", side_effect=fake):
            helper_rows = check_background_windows.helper_assertions(4242)
            owned_rows = check_background_windows.owned_assertions({4242})

        for rows in (idle_rows, helper_rows, owned_rows):
            self.assertEqual(len(rows), 1, rows)
            self.assertIn("pid 4242(virtual-display)", rows[0])
            self.assertIn("Lease \ufffd Hold", rows[0])
            self.assertNotIn("pid 111", rows[0])

    def test_assertion_readers_return_empty_for_unrelated_malformed_assertion(self):
        import check_background_windows
        import check_background_windows_core

        stdout = (
            b"Listed by owning process:\n"
            b"   pid 111(App\xa5Name): [0x00000001] 00:01:00 PreventUserIdleDisplaySleep named: \"Other \xa5 Hold\"\n"
        )
        stderr = b"pmset warning \xa5\n"
        fake = self._emit_bytes(["/usr/bin/pmset", "-g", "assertions"], stdout, stderr)

        with mock.patch.object(subprocess, "run", side_effect=fake):
            self.assertEqual(assertions_owned_by([4242]), [])
        with mock.patch.object(check_background_windows_core.subprocess, "run", side_effect=fake):
            self.assertEqual(check_background_windows.helper_assertions(4242), [])
            self.assertEqual(check_background_windows.owned_assertions({4242}), [])

    def test_wake_check_finds_outside_user_activity_with_malformed_bytes(self):
        import check_background_windows
        import check_background_windows_core

        since = datetime.datetime(2026, 12, 14, 12, 0, 0, tzinfo=datetime.timezone.utc)
        stdout = (
            b"2026-12-14 11:59:59 +0000 Assertions PID 10(Old\xa5App) Created UserIsActive \"Before\"\n"
            b"2026-12-14 12:00:01 +0000 Assertions PID 20(Noise\xa5App) Created PreventUserIdleSystemSleep \"Noise \xff\"\n"
            b"2026-12-14 12:00:02 +0000 Assertions PID 30(virtual-display) Created UserIsActive \"Thrum shared display lease \xa5\"\n"
            b"2026-12-14 12:00:03 +0000 Assertions PID 40(WindowServer) Created UserIsActive \"HID \xa5 Activity\"\n"
        )
        stderr = b"pmset log warning \xa5\xff\n"
        fake = self._emit_bytes(["/usr/bin/pmset", "-g", "log"], stdout, stderr)

        with mock.patch.object(check_background_windows_core.subprocess, "run", side_effect=fake):
            wakes = check_background_windows.outside_wakes(since)

        self.assertEqual(len(wakes), 1, wakes)
        self.assertIn("Created UserIsActive", wakes[0])
        self.assertIn("HID \ufffd Activity", wakes[0])

    def test_process_scan_finds_foreign_helper_with_malformed_bytes(self):
        import check_background_windows
        import check_background_windows_core

        own_tmp = str(check_background_windows.ROOT / "tmp/virtual-display/virtual-display").encode("utf-8")
        own_state = str(background_launch.state_directory() / "virtual-display").encode("utf-8")
        stdout = (
            b"  101 /Applications/Bad\xa5App.app/Contents/MacOS/Bad\xffApp --flag\n"
            + b"  202 " + own_tmp + b" lease 1\n"
            + b"  203 " + own_state + b" display 2\n"
            + b" 9001 /other/checkout/tmp/virtual-display/virtual-display lease arg-\xa5\n"
            + b" 9002 /usr/bin/tail -f /tmp/log-\xff.txt\n"
        )
        stderr = b"ps stderr \xa5\xff\n"
        fake = self._emit_bytes(["/bin/ps", "-axww", "-o", "pid=,command="], stdout, stderr)

        with mock.patch.object(check_background_windows_core.subprocess, "run", side_effect=fake):
            found = check_background_windows.foreign_helpers()

        self.assertEqual(
            found,
            [{"pid": 9001, "command": "/other/checkout/tmp/virtual-display/virtual-display lease arg-\ufffd"}],
        )

    def test_input_idle_seconds_survives_malformed_bytes(self):
        import check_background_windows
        import check_background_windows_core

        stdout = (
            b"  | \"Bad\xa5Property\" = \"value\xff\"\n"
            b"  | \"HIDIdleTime\" = 12000000000\n"
        )
        stderr = b"ioreg stderr \xa5\n"
        fake = self._emit_bytes(["/usr/sbin/ioreg", "-c", "IOHIDSystem", "-d", "4"], stdout, stderr)

        with mock.patch.object(check_background_windows_core.subprocess, "run", side_effect=fake):
            self.assertEqual(check_background_windows.input_idle_seconds(), 12.0)

    def test_colorsync_reading_counts_in_window_requests_with_malformed_bytes(self):
        now = 1_797_250_000.5

        def stamp(offset_s):
            return datetime.datetime.fromtimestamp(now - offset_s).strftime("%Y-%m-%d %H:%M:%S.%f").encode("ascii")

        stdout = (
            b"Timestamp               Ty Process[PID:TID]\n"
            + stamp(25.0) + b" Df colorsync.displayservices[80:1] XPC_DISPLAY_INFO_REQUEST old\n"
            + stamp(5.0) + b" Df colorsync.displayservices[80:1] unrelated \xa5 message\n"
            + stamp(4.0) + b" Df colorsync.displayservices[80:1] XPC_DISPLAY_INFO_REQUEST from Bad\xa5App\xff\n"
            + stamp(2.0) + b" Df colorsync.displayservices[80:1] XPC_DISPLAY_INFO_REQUEST clean\n"
        )
        stderr = b"log stderr \xa5\xff\n"
        fake = self._emit_bytes(["/usr/bin/log", "show"], stdout, stderr)

        with (mock.patch.object(display_host.time, "time", return_value=now),
              mock.patch.object(display_host.subprocess, "run", side_effect=fake)):
            reading = display_host.colorsync_reading(window=10)

        self.assertEqual(reading["requests"], 2)
        self.assertEqual(reading["value"], 0.2)

    def test_colorsync_reading_nonzero_exit_still_raises_unavailable_with_malformed_stderr(self):
        stderr = b"log failure \xa5\xff detail\n"
        fake = self._emit_bytes(["/usr/bin/log", "show"], b"", stderr, returncode=1)

        with mock.patch.object(display_host.subprocess, "run", side_effect=fake):
            with self.assertRaises(display_host.ReadingUnavailable) as raised:
                display_host.colorsync_reading(window=10)

        self.assertIn("log show exited 1", str(raised.exception))
        self.assertIn("detail", str(raised.exception))



