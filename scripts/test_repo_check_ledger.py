"""Adversarial fixtures for checks that guard subsequent agent contributions."""
import copy
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import tomllib
import unittest
from unittest.mock import patch

import cargo_cases
import cargo_profiles
import cargo_sources
import ledger
import repo_check
import sim2d_profile
from shape_fixtures import fixtures


def setUpModule():
    unittest.enterModuleContext(fixtures())


class RetainedTraces(unittest.TestCase):
    def test_require_the_registered_runs_even_when_only_a_retained_file_changes(self):
        with tempfile.TemporaryDirectory() as work:
            root = Path(work)
            trace = root / "patrol.txt"
            policy = {"patrol": {"conformance": {
                "traces": [{"retained": trace.name}], "sizes": [[1, 120], [6, 240]],
            }}}
            check = repo_check.retained_traces.check
            self.assertTrue(check(root, policy, [trace.name]))
            self.assertEqual([], check(root, policy, ["elsewhere.txt"]))
            one = ("fold 1 120 0000000000000001\n"
                   "checkpoint 1 120 0000000000000002\n")
            six = ("fold 6 240 0000000000000003\n"
                   "checkpoint 6 1 0000000000000004\n"
                   "checkpoint 6 240 0000000000000005\n")
            trace.write_text(one + six)
            self.assertEqual([], check(root, policy))
            for bad in ["", six.split("\n", 1)[1], six + six, six.replace("240", "245"),
                        six.replace("checkpoint 6 240", "checkpoint 6 1"),
                        six + "slice 6 1 0000000000000007\n", six + "slice 6 0 123\n"]:
                with self.subTest(rows=bad):
                    trace.write_text(one + bad)
                    for paths in (None, [trace.name]):
                        [error] = check(root, policy, paths)
                        self.assertIn(trace.name, error)


class PlatformSources(unittest.TestCase):
    def test_an_edit_to_either_consumer_checks_the_other(self):
        root = Path(__file__).resolve().parents[1]
        self.assertEqual(repo_check.check_platform_sources(root), [])
        paths = {
            "thrum-app/ios/build-simulator.sh": "new/bridge.swift",
            "thrum-cli/support/ios-main.swift": "protocol ThrumMobileApplication {}",
            "thrum-cli/src/launch/ios.rs": "static OTHER_SOURCE: &str = unrelated;",
            "thrum-cli/src/export/ios.rs": "fs::write(out, OTHER_SOURCE)",
            "thrum-game/src/game/play/web.rs": "struct ExportedStore {}",
            "tests/scene-kit/src/sky/browser.rs": "DevClient::new(BrowserFetch, origin)",
        }
        original = Path.read_text
        for path, replacement in paths.items():
            def changed(file, *args, **kwargs):
                target = root / path if path.startswith("tests/") else root / "crates" / path
                return replacement if file == target else original(file, *args, **kwargs)
            with self.subTest(path=path), patch.object(Path, "read_text", changed):
                self.assertEqual(len(repo_check.check_platform_sources(root)), 1)


class RuleProfile(unittest.TestCase):
    def test_every_engine_simulation_package_is_guarded(self):
        required = {"thrum-core", "thrum-sim2d", "thrum-sim3d", "thrum-dynamics3d",
                    "thrum-land", "thrum-nav", "thrum-npc"}
        registry = sim2d_profile.packages()
        self.assertLessEqual(required, sim2d_profile.profile_packages(registry).keys())
        self.assertEqual([], sim2d_profile.coverage_errors(registry))
        for name in sorted(required):
            altered = {**registry, name: registry[name].copy()}
            for flag in ("rule_package", "profile_base"):
                altered[name].pop(flag, None)
            self.assertIn(name, " ".join(sim2d_profile.coverage_errors(altered)))

    def test_the_kernel_has_no_permission_for_game_time_hash_tables_or_transcendentals(self):
        profile = tomllib.loads(sim2d_profile.kernel_profile())
        forbidden = {row["path"] for group, rows in profile.items()
                     if group.startswith("disallowed-") for row in rows}
        for path in ("std::time::Instant", "std::time::SystemTime", "std::env::var",
                     "std::collections::HashMap", "std::collections::HashSet", "std::thread_local",
                     "std::process::Command", "std::fs::File", "std::net::TcpStream",
                     "f32::powf", "f64::sin", "f32::exp", "f32::mul_add"):
            self.assertIn(path, forbidden)
        self.assertNotIn("f32::sqrt", forbidden)
        self.assertNotIn("std::sync::Mutex", forbidden)

    def test_simulation_refuses_os_and_device_imports_even_behind_cfg(self):
        imports = ("use wgpu as graphics;", "use std::{mem, os::unix::fs};",
                   "use metal::Device;", "use web_time::Instant as Mark;",
                   "use std::fs;", "use winit::window::Window;", "use std::net::{IpAddr};",
                   "use web_sys as browser;", "use std::time::{Duration, SystemTime};",
                   "use std::collections::{BTreeMap, HashMap as Unordered};",
                   "fn now(){ let _ = std::time::Instant::now(); }")
        with tempfile.TemporaryDirectory() as work:
            root = Path(work)
            path = "crates/thrum-nav/src/lib.rs"
            (root / path).parent.mkdir(parents=True)
            (root / path).write_text("".join(
                f"#[cfg(windows)] mod probe{n} {{ {source} }}\n" for n, source in enumerate(imports)
            ) + 'use std::time::Duration; // wgpu::Device\nconst NAME: &str = "std::fs";')
            errors = sim2d_profile.simulation_import_errors(root, [path])
            self.assertEqual(errors, [f"{path}:{n}: outside deterministic simulation"
                                      for n in range(1, len(imports) + 1)])

    def test_declaring_module_controls_import_and_layout_rules_on_an_unchanged_file(self):
        import rust_imports
        with tempfile.TemporaryDirectory() as work:
            root = Path(work)
            (root / "target").mkdir()
            parent = "crates/thrum-core/src/lib.rs"
            (root / parent).parent.mkdir(parents=True)
            for name in ("probe", "probe_tests"):
                body = f"crates/thrum-core/src/{name}.rs"
                (root / body).write_text("fn now(){ let _ = std::time::Instant::now(); }\n"
                                         "#[cfg(test)]\nfn helper(){}")
                for cfg in ("test", "windows", "test"):
                    (root / parent).write_text(f"#[cfg({cfg})] mod {name};")
                    for only in ([parent], [body], None):
                        sources = rust_imports.Sources(root)
                        sites = list(rust_imports.scan(root, [parent, body], only, sources=sources))
                        expected = [("simulation-import", body, 1)] if cfg == "windows" else []
                        self.assertEqual(sites, expected, (name, cfg, only))
                        errors, _ = repo_check.check_rust_layout(root, [root / body], sources.test_only)
                        self.assertEqual(bool(errors), cfg == "windows", (name, cfg, only))

    def test_formatting_does_not_skip_a_simulation_build(self):
        native = [("native", "dev")]
        browser = native + [("wasm32-unknown-unknown", "dev")]
        every = [(target, profile) for target in sim2d_profile.TARGETS for profile in sim2d_profile.PROFILES]
        cases = [
            ('#[cfg(\n target_arch = "wasm32"\n)] fn web() {}', browser),
            ('if cfg! { target_arch /* ) */ = "wasm32" } {}', browser),
            ('#[cfg_attr(\n debug_assertions, inline\n)] fn run() {}', every),
            ('#[cfg(all(\n target_arch = "wasm32",\n not(debug_assertions)\n))] fn run() {}', every),
            ('#[cfg(\n target_feature = "sse4.2"\n)] fn run() {}', every),
            ('#[cfg(\n target_os = "ios"\n)] fn run() {}', every),
            ('#[cfg(feature = "windows")] const NAME: &str = "cfg!(debug_assertions)";', native),
            ('// #[cfg(target_os = "ios")]\n#[cfg(test)] mod tests {}', native),
        ]
        with tempfile.TemporaryDirectory() as work:
            for source, expected in cases:
                with self.subTest(source=source):
                    (Path(work) / "lib.rs").write_text(source)
                    self.assertEqual(sim2d_profile.builds_that_differ(Path(work)), expected)

    def test_each_package_is_linted_once_for_each_build_its_source_can_tell_apart(self):
        sources = {
            "base": "",
            "plain": '#[cfg(test)] mod tests {} // cfg says nothing of a target',
            "browser": 'if cfg!(target_arch = "wasm32") {}\n#[cfg(not(target_arch="wasm32"))] fn native() {}',
            "every": '#[cfg(all(target_os = "ios", not(debug_assertions)))] fn device() {}',
            "game": "",
        }
        with tempfile.TemporaryDirectory() as work, patch.object(sim2d_profile, "ROOT", Path(work)):
            for name, source in sources.items():
                (Path(work) / name / "src").mkdir(parents=True)
                (Path(work) / name / "src/lib.rs").write_text(source)
            checked = {name: {"manifest": f"{name}/Cargo.toml", "rules_module": name == "game"} for name in sources}
            with (patch.object(sim2d_profile, "validated", return_value=checked),
                  patch.object(sim2d_profile, "lint_rules_modules") as games,
                  patch.object(sim2d_profile, "clippy", return_value=(0, "pass")) as lint):
                rows = sim2d_profile.check()
                games.assert_called_once_with({"game": Path(work) / "game"})
                ran = {call.args[1:3]: call.kwargs["members"] for call in lint.call_args_list}
                self.assertEqual(lint.call_count, len(ran))
                self.assertEqual(len(rows), 1 + sum(map(len, ran.values())))
                self.assertEqual(ran.pop(("native", "dev")), ["base", "plain", "browser", "every"])
                self.assertEqual(ran.pop(("wasm32-unknown-unknown", "dev")), ["browser", "every"])
                self.assertEqual(ran, {pair: ["every"] for pair in (
                    ("native", "release"), ("wasm32-unknown-unknown", "release"),
                    ("aarch64-apple-ios-sim", "dev"), ("aarch64-apple-ios-sim", "release"))})
                lint.return_value = 1, "a raw float"
                with self.assertRaisesRegex(RuntimeError, "a raw float"):
                    sim2d_profile.check()

    def test_a_games_rules_are_linted_apart_from_the_game(self):
        with tempfile.TemporaryDirectory() as work, patch.object(sim2d_profile, "ROOT", Path(work)):
            write = lambda path, text: ((Path(work) / path).parent.mkdir(parents=True, exist_ok=True),
                                        (Path(work) / path).write_text(text))
            write("Cargo.lock", "")
            write("arena/src/lib.rs", "mod rules; mod art; fn game() { add(rules_module!(crate::rules)) }")
            write("arena/src/rules.rs", "pub mod score;")
            write("arena/src/rules/score.rs", "pub fn add() {}")
            write("arena/src/art.rs", 'const MUD: &[u8] = include_bytes!("../assets/mud.map.png");')
            write("arena/clippy.toml", "")
            seen = {}

            def lint(manifest, *_):
                for path in manifest.parent.rglob("*"):
                    if path.is_file():
                        seen[path.relative_to(manifest.parent).as_posix()] = path.read_text()
                return 1, " --> arena/src/rules.rs:1:1"

            with (patch.object(sim2d_profile, "PROFILE", Path(work) / "arena/clippy.toml"),
                  patch.object(sim2d_profile, "clippy", side_effect=lint)):
                with self.assertRaisesRegex(RuntimeError, " --> arena/src/rules.rs:1:1"):
                    sim2d_profile.lint_rules_modules({"arena": Path(work) / "arena"})
                self.assertEqual(seen["arena/src/rules/score.rs"], "pub fn add() {}")
                self.assertNotIn("fn game", seen["arena/src/lib.rs"])
                self.assertIn(f'include_bytes!("{Path(work).resolve()}/arena/assets/mud.map.png")', seen["arena/src/art.rs"])
                write("arena/src/lib.rs", "fn game() { add(rules_module!(crate::other)) }")
                with self.assertRaisesRegex(RuntimeError, "arena: a game here declares"):
                    sim2d_profile.lint_rules_modules({"arena": Path(work) / "arena"})

    def test_a_package_that_breaks_the_profile_stops_the_check_before_any_lint(self):
        packages = {name: {"manifest": f"{name}/Cargo.toml", "rule_package": True} for name in ("first", "last")}
        with (patch.object(sim2d_profile, "packages", return_value=packages),
              patch.object(sim2d_profile, "package_configuration_errors",
                           side_effect=[[], ["missing profile configuration"]]),
              patch.object(sim2d_profile, "clippy") as lint):
            with self.assertRaisesRegex(RuntimeError, "last: missing profile configuration"):
                sim2d_profile.check()
            lint.assert_not_called()

    def test_refusal_probes_share_dependencies_but_each_compiles_its_own_library(self):
        names, builds = {}, set()

        def lint(path, target, profile, directory):
            name = tomllib.loads(path.read_text())["lib"]["name"]
            source = (path.parent / "src/lib.rs").read_text()
            self.assertEqual(names.setdefault(name, source), source)
            self.assertTrue(path.with_name("clippy.toml").is_file())
            builds.add(directory)
            if source == "refused" and target == "native" and profile == "dev":
                return 1, "expected refusal"
            return 0, "pass"

        with tempfile.TemporaryDirectory() as work, patch.object(sim2d_profile, "ROOT", Path(work)):
            fixture = Path(work) / ".config/sim2d-profile/fixtures.toml"
            fixture.parent.mkdir(parents=True)
            fixture.write_text('baseline = "allowed"\n[cases.bad]\nsource = "refused"\n'
                               'target = "native"\nprofile = "dev"\ndiagnostic = "expected refusal"\n')
            with patch.object(sim2d_profile, "clippy", side_effect=lint):
                self.assertEqual(12, len(sim2d_profile.controls()))
            self.assertEqual({"allowed", "refused"}, set(names.values()))
            self.assertEqual(1, len(builds))
            with patch.object(sim2d_profile, "clippy", return_value=(0, "pass")):
                with self.assertRaisesRegex(RuntimeError, "expected refusal"):
                    sim2d_profile.controls()
            self.assertEqual([], list((Path(work) / "tmp/sim2d").iterdir()))


class PublishedManifests(unittest.TestCase):
    def test_outside_exact_version_requires_a_reason(self):
        declared = {"requirement": "=1.2.3"}
        exact = {"name": "outside", "req": "=1.2.3"}
        check = repo_check.published_external_error
        self.assertIn("must use a range", check("engine", exact, declared, {}, {"1.2.3"}))
        self.assertIsNone(check("engine", exact, declared, {"outside": "Backend ABI"}, {"1.2.3"}))
        self.assertIsNone(check("engine", dict(exact, req="^1.2.3"), declared, {}, {"1.2.3"}))
        self.assertIsNone(check("engine", dict(exact, req="^1.2.3"), declared, {}, {"1.2.3+spec-1.1.0"}))
        self.assertIn("must resolve", check("engine", dict(exact, req="^1.2.3"), declared, {}, {"1.2.4"}))

    def test_mixed_engine_versions_are_refused(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "Cargo.toml").write_text('[workspace.package]\nversion = "0.1.0"\n')
            dep = {"name": "core", "req": "=0.2.0", "path": str(root / "core"), "kind": None}
            metadata = {"workspace_members": ["sdk", "core"], "packages": [
                {"id": "sdk", "name": "sdk", "dependencies": [dep]},
                {"id": "core", "name": "core", "dependencies": []},
            ]}
            policy = {"published_manifests": {"roots": ["sdk"]}}
            check = lambda: repo_check.check_published_manifests(root, metadata, policy)
            self.assertEqual(check(), ["sdk: published engine dependency core must use =0.1.0"])
            dep["req"] = "=0.1.0"
            self.assertEqual(check(), [])


    def test_wgpu_ranges_are_refused(self):
        for name in ("wgpu", "wgpu-core", "wgpu-hal"):
            with self.subTest(name=name):
                exact = {"name": name, "req": "=30.0.1"}
                declared = {"requirement": "=30.0.1"}
                reason = {name: "Metal release pin"}
                check = repo_check.published_external_error
                self.assertIsNone(check("engine", exact, declared, reason, {"30.0.1"}))
                self.assertIn("must keep exact pin", check(
                    "engine", dict(exact, req="^30.0.1"), declared, reason, {"30.0.1"}))

    def test_versioned_dev_edge_ships_but_path_only_does_not(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "Cargo.toml").write_text('[workspace.package]\nversion = "0.1.0"\n')
            manifest = root / "thrum-engine/Cargo.toml"
            manifest.parent.mkdir()
            dep = {"name": "core", "rename": "internal", "req": "*",
                   "path": str(root / "core"), "kind": "dev"}
            metadata = {"workspace_members": ["sdk", "core"], "packages": [
                {"id": "sdk", "name": "sdk", "manifest_path": str(manifest), "dependencies": [dep]},
                {"id": "core", "name": "core", "dependencies": []},
            ]}
            # Both crates are already release roots. Only the dev requirement changes.
            policy = {"published_manifests": {"roots": ["sdk", "core"]}}
            for req, suffix, passes in (
                ("*", "", True), ("*", ', version = "*"', False),
                ("^0.1.0", ', version = "0.1.0"', False), ("=0.1.0", ', version = "=0.1.0"', True),
            ):
                with self.subTest(req=req, suffix=suffix):
                    dep["req"] = req
                    manifest.write_text("[target.'cfg(unix)'.dev-dependencies]\n"
                                        f'internal = {{ package = "core", path = "../core"{suffix} }}\n')
                    errors = repo_check.check_published_manifests(root, metadata, policy)
                    self.assertEqual(errors, [] if passes else [
                        "sdk: published engine dependency core must use =0.1.0"])


class LedgerShape(unittest.TestCase):
    """Each fault the compact maturity ledger's check refuses, on a ledger right but for that fault."""

    def setUp(self):
        self.directory = tempfile.TemporaryDirectory()
        self.root = Path(self.directory.name)

    def tearDown(self):
        self.directory.cleanup()

    def ledger(self):
        return {
            "schema_version": 2, "reading": "One row for each capability.",
            "targets": ["mac-metal", "chrome-webgpu"], "state_vocabulary": copy.deepcopy(ledger.VOCABULARY),
            "responsibilities": [{"id": "E1", "name": "Environment"}],
            "capabilities": [
                {"id": "clear_sky", "name": "A clear sky", "responsibility": "E1", "modules": ["SKY"],
                 "implementation": "partial", "correctness": "passed", "visuals": "inspected",
                 "device": {"mac-metal": "under_load"}, "rests_on": ["SKY:WP1"], "waits_on": ["SKY:WP3 measures it in Chrome"]},
                {"id": "night_sky", "name": "A night sky", "responsibility": "E1", "modules": [],
                 "implementation": "not_started", "correctness": "not_run", "visuals": "not_reviewed",
                 "device": {}, "rests_on": []}],
            "techniques": [{"technique": "Analytic sky", "source": "https://example.org", "owner": "render",
                            "capability": "clear_sky"}],
        }

    def faults(self, value, text=None):
        return ledger.check(self.root, ledger.layout(value) if text is None else text)

    def refused(self, value, *words, text=None):
        errors = self.faults(value, text)
        self.assertTrue(errors, "the fault was not refused")
        joined = "\n".join(errors)
        for word in words:
            self.assertIn(word, joined)
        return joined

    def test_ledger_right_but_for_nothing_passes(self):
        self.assertEqual(self.faults(self.ledger()), [])

    def test_ledger_refuses_top_level_key_outside_the_seven(self):
        value = self.ledger()
        value["history"] = ["landed"]
        self.refused(value, "top-level key history", "the ledger holds only")

    def test_ledger_refuses_key_of_the_old_shape_with_the_five_rules(self):
        value = self.ledger()
        value["water_in_play"] = {"scope": "a landing entry"}
        self.refused(value, "water_in_play", "five rules", "MATURITY.md")
        value = self.ledger()
        value["capabilities"][0]["status_record"] = "Done by review"
        self.refused(value, "clear_sky", "status_record", "five rules")

    def test_ledger_refuses_an_unknown_row_field(self):
        value = self.ledger()
        value["capabilities"][0]["colour"] = "blue"
        self.refused(value, "maturity row clear_sky", "colour", "use only")

    def test_ledger_refuses_row_missing_a_required_field(self):
        value = self.ledger()
        del value["capabilities"][0]["visuals"]
        self.refused(value, "maturity row clear_sky", "visuals is missing")

    def test_ledger_sends_what_a_game_can_use_to_the_book(self):
        value = self.ledger()
        value["capabilities"][0]["reach"] = "sdk skies"
        self.refused(value, "maturity row clear_sky", "field reach is gone", "book/not-built.md")

    def test_ledger_refuses_state_outside_the_vocabulary(self):
        value = self.ledger()
        value["capabilities"][0]["correctness"] = "mostly"
        self.refused(value, "maturity row clear_sky", "'mostly' is not a state", "passed")
        value = self.ledger()
        value["capabilities"][0]["device"]["mac-metal"] = "fast"
        self.refused(value, "maturity row clear_sky", "'fast'", "under_load")

    def test_ledger_refuses_device_target_outside_targets(self):
        value = self.ledger()
        value["capabilities"][0]["device"]["iphone"] = "function_only"
        self.refused(value, "maturity row clear_sky", "'iphone' is not in targets", "mac-metal")

    def test_ledger_refuses_row_over_850_characters(self):
        value = self.ledger()
        value["capabilities"][0]["note"] = "x" * 850
        self.refused(value, "maturity row clear_sky", "over 850", "shorten the note")

    def test_ledger_refuses_technique_over_400_characters(self):
        value = self.ledger()
        value["techniques"][0]["technique"] = "y" * 400
        self.refused(value, "over 400", "shorten it")

    def test_ledger_refuses_technique_naming_no_row(self):
        value = self.ledger()
        value["techniques"][0]["capability"] = "sunsets"
        self.refused(value, "'sunsets' is no row", "name the id of the row")

    def test_ledger_refuses_file_over_50000_bytes(self):
        value = self.ledger()
        row = value["capabilities"][1]
        value["capabilities"] += [dict(row, id=f"night_sky_{n}", note="z" * 560) for n in range(80)]
        self.assertTrue(all(len(json.dumps(r)) <= 850 for r in value["capabilities"]))
        self.refused(value, "over 50000", "merge rows that stand alike")

    def test_ledger_refuses_id_used_twice(self):
        value = self.ledger()
        value["capabilities"][1]["id"] = "clear_sky"
        self.refused(value, "maturity row clear_sky", "used twice", "another id")

    def test_ledger_refuses_responsibility_not_listed(self):
        value = self.ledger()
        value["capabilities"][0]["responsibility"] = "Z9"
        self.refused(value, "maturity row clear_sky", "'Z9' is not listed", "from responsibilities")

    def test_ledger_takes_what_a_state_rests_on_as_plain_text(self):
        value = self.ledger()
        value["capabilities"][0]["rests_on"] = ["crates/thrum-sky/tests/it/noon.rs", "1b7647014"]
        self.assertEqual(self.faults(value), [])
        value["capabilities"][0]["rests_on"] = "a sentence"
        self.refused(value, "maturity row clear_sky", "rests_on is a list")
        value["capabilities"][0]["rests_on"] = []
        self.refused(value, "maturity row clear_sky", "needs rests_on")

    def test_ledger_refuses_a_layout_other_than_the_one_layout(self):
        value = self.ledger()
        self.refused(value, "not in the one layout", "ledger.py --layout", text=json.dumps(value, indent=2) + "\n")

    def test_ledger_layout_puts_each_row_on_a_line_and_leaves_a_laid_out_file_as_it_is(self):
        text = ledger.layout(self.ledger())
        lines = text.splitlines()
        rows = [line for line in lines if line.startswith('{"id": ') and '"rests_on"' in line]
        self.assertEqual(len(rows), 2)
        self.assertEqual(lines[lines.index(rows[0]) + 1], "")
        path = self.root / ledger.LEDGER
        path.parent.mkdir(parents=True)
        path.write_text(text, encoding="utf-8")
        with patch.object(ledger, "ROOT", self.root):
            self.assertEqual(ledger.main(["--layout"]), 0)
        self.assertEqual(path.read_text(encoding="utf-8"), text)

    def test_landed_ledger_holds_its_shape(self):
        root = Path(__file__).resolve().parents[1]
        self.assertEqual(ledger.check(root), [])




class StructuralGuardrails(unittest.TestCase):
    def test_file_line_limit_rejects_files_over_2000_lines_and_skips_vendor(self):
        with tempfile.TemporaryDirectory() as work:
            root = Path(work)
            (root / "crates/demo/src").mkdir(parents=True)
            (root / "scripts").mkdir(parents=True)
            (root / "vendor/third").mkdir(parents=True)
            (root / "crates/demo/src/ok.rs").write_text("fn ok() {}\n" * 2000, encoding="utf-8")
            (root / "crates/demo/src/too_big.rs").write_text("fn big() {}\n" * 2001, encoding="utf-8")
            (root / "scripts/big.mjs").write_text("export const x = 1;\n" * 2001, encoding="utf-8")
            (root / "vendor/third/huge.rs").write_text("fn v() {}\n" * 3000, encoding="utf-8")
            errors = repo_check.check_file_line_limits(
                root,
                [
                    "crates/demo/src/ok.rs",
                    "crates/demo/src/too_big.rs",
                    "scripts/big.mjs",
                    "vendor/third/huge.rs",
                ],
            )
            self.assertEqual(len(errors), 2, errors)
            self.assertTrue(any("crates/demo/src/too_big.rs: 2001 total lines exceeds 2000" in e for e in errors))
            self.assertTrue(any("scripts/big.mjs: 2001 total lines exceeds 2000" in e for e in errors))

    def test_script_cycles_rejects_circular_python_imports(self):
        with tempfile.TemporaryDirectory() as work:
            root = Path(work)
            (root / "scripts").mkdir()
            a = root / "scripts/alpha.py"
            b = root / "scripts/beta.py"
            c = root / "scripts/leaf.py"
            a.write_text("import beta\n", encoding="utf-8")
            b.write_text("from alpha import x\n", encoding="utf-8")
            c.write_text("x = 1\n", encoding="utf-8")
            errors = repo_check.check_script_cycles(root, [a, b, c])
            self.assertEqual(len(errors), 1, errors)
            self.assertIn("alpha.py, beta.py", errors[0])
            b.write_text("from leaf import x\n", encoding="utf-8")
            self.assertEqual(repo_check.check_script_cycles(root, [a, b, c]), [])

    def test_script_boundaries_rejects_scripts_importing_from_site(self):
        with tempfile.TemporaryDirectory() as work:
            root = Path(work)
            (root / "scripts").mkdir()
            (root / "scripts/bad.mjs").write_text("import { x } from '../site/foo.mjs';\n", encoding="utf-8")
            (root / "scripts/bad.py").write_text("from site.build import render\n", encoding="utf-8")
            (root / "scripts/good.mjs").write_text("import { x } from './helper.mjs';\n", encoding="utf-8")
            errors = repo_check.check_script_boundaries(
                root, ["scripts/bad.mjs", "scripts/bad.py", "scripts/good.mjs"]
            )
            self.assertEqual(len(errors), 2, errors)
            self.assertTrue(any("scripts/bad.mjs:1:" in e for e in errors))
            self.assertTrue(any("scripts/bad.py:1:" in e for e in errors))

    def test_wgsl_perf_rejects_switch_early_return_and_small_const_pow(self):
        with tempfile.TemporaryDirectory() as work:
            root = Path(work)
            (root / "crates/demo/src").mkdir(parents=True)
            bad = root / "crates/demo/src/bad.wgsl"
            good = root / "crates/demo/src/good.wgsl"
            bad.write_text(
                "fn f(k: u32, x: f32) -> f32 {\n"
                "    switch k {\n"
                "        case 0u: { return pow(x, 2.0); }\n"
                "        default: { return 1.0; }\n"
                "    }\n"
                "}\n",
                encoding="utf-8",
            )
            good.write_text(
                "fn f(k: u32, x: f32) -> f32 {\n"
                "    // switch k { case 0u: { return pow(x, 2.0); } }\n"
                "    var out = 1.0;\n"
                "    switch k {\n"
                "        case 0u: { out = x * x; }\n"
                "        default: { out = pow(x, 0.75); }\n"
                "    }\n"
                "    return out;\n"
                "}\n",
                encoding="utf-8",
            )
            errors = repo_check.check_wgsl_perf(
                root, ["crates/demo/src/bad.wgsl", "crates/demo/src/good.wgsl"]
            )
            self.assertEqual(len(errors), 3, errors)
            self.assertTrue(any("bad.wgsl:3: avoid `return` inside a `switch`" in e for e in errors))
            self.assertTrue(any("bad.wgsl:3: avoid `pow(x, small_const)`" in e for e in errors))
            self.assertTrue(any("bad.wgsl:4: avoid `return` inside a `switch`" in e for e in errors))
