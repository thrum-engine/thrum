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


class RepositoryChecks(unittest.TestCase):
    def test_owner_links_survive_only_while_they_lead_to_private_declarations(self):
        import runtime_owners as owners

        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory).resolve()
            guide = root / owners.GUIDE
            guide.parent.mkdir(parents=True)
            source = root / "run.rs"
            old = root / "game.rs"
            old.write_text("pub use run::WorldRun;")
            routes = {"WorldRun": "run.rs"}
            guide.write_text("[WorldRun](../../../run.rs)")
            body = ('struct WorldRun<T> {\n#[doc = "pub x"] /* pub */\npub(self) local: T,\n'
                    'callback: fn(T) -> bool,\n}\nstruct Other { pub value: bool }')
            source.write_text(body)
            self.assertEqual(owners.check(root, routes), [])
            for wide in ["pub", "pub(crate)", "pub /*temporary*/ (super)", "pub(in crate::game)"]:
                source.write_text(body.replace("pub(self)", wide))
                errors = owners.check(root, routes)
                self.assertEqual(len(errors), 1)
                self.assertIn("run.rs:3: keep WorldRun fields private", errors[0])
            source.write_text(body)
            guide.write_text("[WorldRun](../../../game.rs)")
            self.assertIn("link WorldRun", owners.check(root, routes)[0])
            guide.write_text("Ask the owner.")
            self.assertIn("link WorldRun", owners.check(root, routes)[0])
            guide.write_text("[WorldRun](../../../run.rs)")
            source.write_text('// struct WorldRun {}\n#[cfg(test)] mod tests { struct WorldRun {} }')
            self.assertIn("missing the WorldRun", owners.check(root, routes)[0])
            source.unlink()
            self.assertIn("missing the WorldRun", owners.check(root, routes)[0])

    def test_only_a_production_module_owner_can_satisfy_the_link(self):
        import runtime_owners as owners

        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory).resolve()
            guide = root / owners.GUIDE
            guide.parent.mkdir(parents=True)
            guide.write_text("[WorldRun](../../../run.rs)")
            source = root / "run.rs"
            routes = {"WorldRun": "run.rs"}
            body = "struct WorldRun { field: u8 }"
            for example in ["#[cfg(test)] " + body, "#[cfg_attr(all(), cfg(test))] " + body,
                            "fn example() {" + body + "}", "mod sample {" + body + "}",
                            "macro_rules! example { () => {" + body + "} }"]:
                source.write_text(example)
                self.assertIn("missing the WorldRun", owners.check(root, routes)[0], example)
            source.write_text("struct r#WorldRun<const N: usize = { 1 + 1 }> {\n"
                              "pub(in self) local: u8,\npub(crate) wide: [u8;N],\n}")
            self.assertIn("run.rs:3: keep WorldRun fields private", owners.check(root, routes)[0])
            source.write_text(source.read_text().replace("pub(crate)", "pub(self)"))
            self.assertEqual(owners.check(root, routes), [])
            inventory = owners.rust_imports.Sources(root)
            inventory.test_only.add("run.rs")
            self.assertIn("missing the WorldRun", owners.check(root, routes, sources=inventory)[0])

    def test_owner_cache_keeps_only_current_declarations(self):
        import runtime_owners as owners

        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory).resolve()
            guide = root / owners.GUIDE
            guide.parent.mkdir(parents=True)
            guide.write_text("[WorldRun](../../../run.rs) [View](../../../view.rs)")
            (root / "target").mkdir()
            (root / "view.rs").write_text("struct View { value:u64 }")
            source = root / "run.rs"
            source.write_text("struct WorldRun {     value:u64 }")
            routes = {"WorldRun": "run.rs", "View": "view.rs"}
            parse = owners.rust_imports.parse
            with patch.object(owners.rust_imports, "parse", wraps=parse) as reader:
                self.assertEqual(owners.check(root, routes), [])
                self.assertEqual(owners.check(root, routes), [])
                self.assertEqual(reader.call_count, 1)
                source.write_text("struct WorldRun { pub value:u64 }")
                self.assertIn("fields private", owners.check(root, routes)[0])
                self.assertEqual(reader.call_count, 2)
                source.write_text("struct WorldRun {     value:u64 }")
                self.assertEqual(owners.check(root, routes), [])
                self.assertEqual(reader.call_count, 3)
                (root / "target/owner-declarations.json").write_bytes(b"partial")
                self.assertEqual(owners.check(root, routes), [])
                self.assertEqual(reader.call_count, 4)
                source.unlink()
                self.assertIn("missing the WorldRun", owners.check(root, routes)[0])

    def test_compiler_route_resolves_the_method_on_game(self):
        import runtime_owners as owners

        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory).resolve()
            guide = root / owners.GUIDE
            guide.parent.mkdir(parents=True)
            guide.write_text("[Game::compile](../../../compile.rs)")
            source = root / "compile.rs"
            routes = {"Game::compile": "compile.rs"}
            source.write_text('impl Game { /* fn compile() {} */ }\nimpl Other { fn compile() {} }')
            self.assertIn("missing Game::compile", owners.check(root, routes)[0])
            source.write_text("impl Game { pub(in crate::game) fn compile(&self) {} }")
            self.assertEqual(owners.check(root, routes), [])

            for code in ["impl Game { #[cfg(test)] fn compile() {} }",
                         "#[cfg(test)] impl Game { fn compile() {} }",
                         "impl Game { fn sample() { fn compile() {} } }",
                         "impl Make for Game { fn compile() {} }",
                         "macro_rules! sample { () => { impl Game { fn compile() {} } } }"]:
                source.write_text(code)
                self.assertIn("missing Game::compile", owners.check(root, routes)[0], code)
            source.write_text("impl crate::Game { fn compile<T>(&self) {} }")
            self.assertEqual(owners.check(root, routes), [])

    def test_changed_destination_checks_the_unchanged_contributor_link(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory).resolve()
            skill = root / ".agents/skills/thrum-engineering"
            page = skill / "references/patterns.md"
            page.parent.mkdir(parents=True)
            index = skill / "SKILL.md"
            index.write_text("[Tests](references/patterns.md#tests)\n")
            target = page.relative_to(root).as_posix()
            known = [index.relative_to(root).as_posix(), target]

            def changed():
                remaining = [target] if page.is_file() else []
                return repo_check.changed_links(root, [target], remaining, known)

            page.write_text("## Tests\n")
            self.assertEqual(changed(), [])
            page.write_text("## Testing\n")
            self.assertIn("missing anchor", " ".join(changed()))
            page.rename(page.with_name("idioms.md"))
            self.assertIn("missing/outside local link", " ".join(changed()))
            self.assertEqual(repo_check.changed_links(root, ["lib.rs"], ["lib.rs"], known), [])

    def test_worked_rust_excerpt_tracks_code_changes_without_counting_indentation(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            folder = root / ".agents/skills/thrum-engineering/references"
            folder.mkdir(parents=True)
            page = folder / "rust-code.md"
            source = root / "crates/render/src/view.rs"
            source.parent.mkdir(parents=True)
            source.write_text("fn draw() {\n    let id = view.id();\n    show(id);\n}\n")
            example = "```rust\n// From crates/render/src/view.rs\nlet id = view.id();\nshow(id);\n```\n"
            page.write_text(example + "```rust\nillustration();\n```\n")
            self.assertEqual(repo_check.check_contributor_examples(root), [])
            source.write_text("let id = view.id();\nchanged();\nshow(id);\n")
            self.assertIn("Rust excerpt differs", " ".join(repo_check.check_contributor_examples(root)))
            page.write_text(example.replace("crates/render/src/view.rs", "crates/../file.rs"))
            self.assertIn("expected a repository Rust path", " ".join(repo_check.check_contributor_examples(root)))
            page.write_text(example.rsplit("```", 1)[0])
            self.assertIn("close the Rust excerpt", " ".join(repo_check.check_contributor_examples(root)))

    def test_rust_excerpt_keeps_its_source_when_the_fence_changes(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            folder = root / ".agents/skills/thrum-engineering/references"
            folder.mkdir(parents=True)
            page = folder / "patterns.md"
            source = root / "crates/render/src/view.rs"
            source.parent.mkdir(parents=True)
            source.write_text("let id = view.id();\n")
            for marker, language in (("```", "rust,no_run"), ("~~~~", "rs"), ("````", "rust")):
                with self.subTest(marker=marker, language=language):
                    block = f"{marker}{language}\n\n// From crates/render/src/view.rs\nlet id = view.id();\n{marker}\n"
                    page.write_text(block)
                    self.assertEqual(repo_check.check_contributor_examples(root), [])
                    page.write_text(block.replace("view.id()", "view.index()"))
                    self.assertIn("Rust excerpt differs", " ".join(repo_check.check_contributor_examples(root)))
            page.write_text("````markdown\n```rust\n// From crates/render/src/view.rs\nexample();\n```\n````\n")
            self.assertEqual(repo_check.check_contributor_examples(root), [])

    def test_markdown_walk_keeps_local_docs_but_excludes_nested_git_roots(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory).resolve()
            (root / ".git").mkdir()
            local = root / ".claude" / "notes.md"
            local.parent.mkdir()
            local.write_text("[broken local link](missing.md)\n")
            for name, worktree in (("worktrees/g5", True), ("clone", False)):
                nested = root / ".claude" / name
                nested.mkdir(parents=True)
                if worktree:
                    (nested / ".git").write_text("gitdir: /some/main/.git/worktrees/g5\n")
                else:
                    (nested / ".git").mkdir()
                (nested / "README.md").write_text("[unfinished](missing.md)\n")
            files = repo_check.markdown_files(root)
            self.assertEqual(files, [local])
            errors, count = repo_check.check_links(root.resolve(), files)
            self.assertEqual(count, 1)
            self.assertEqual(len(errors), 1)

    def test_current_engine_pages_reject_retired_names_even_in_code_and_link_labels(self):
        with tempfile.TemporaryDirectory() as work:
            root = Path(work)
            page = root / "docs" / "views.md"
            page.parent.mkdir()
            page.write_text("# Views\n[FrameHost](#views)\n```rust\nlet _: DeviceSite;\n```\n"
                            "SkyGame with SceneContributions.\nUse thrum_app::sky::run or Game::supports_edr.")
            for path in ["README.md", "tests/grove/README.md", "book/rendering.md"]:
                guide = root / path
                guide.parent.mkdir(parents=True, exist_ok=True)
                guide.write_text("Use SkyGame.")
                self.assertEqual(repo_check.check_links(root, [guide]),
                                 ([f"{path}:1: example uses retired engine type SkyGame"], 0))
                guide.write_text("Use FixtureScene.")
                self.assertEqual(repo_check.check_links(root, [guide]), ([], 0))
            history = root / "history.md"
            history.write_text("FrameHost")
            for files in ([page], [history, page]):
                errors, count = repo_check.check_links(root, files)
                self.assertEqual(count, 1)
                self.assertEqual(len(errors), 6, errors)
                for line, name in [(2, "FrameHost"), (4, "DeviceSite"), (6, "SkyGame"),
                                   (6, "SceneContributions"), (7, "thrum_app::sky"), (7, "Game::supports_edr")]:
                    self.assertTrue(any(f"docs/views.md:{line}:" in error and name in error for error in errors))
            page.write_text("RenderWorld and RenderView use DeviceContext. See tests/scene-kit for FixtureScene.")
            self.assertEqual(repo_check.check_links(root, [history, page]), ([], 0))

    def test_shared_destination_keeps_each_fragment_and_rechecks_the_current_inventory(self):
        with tempfile.TemporaryDirectory() as work:
            root = Path(work).resolve()
            page = root / "index.md"
            topic = root / "docs" / "Topic.md"
            topic.parent.mkdir()
            page.write_text("[docs](docs/)\n[first](docs/Topic.md#part)\n[second](docs/Topic.md#part-1)\n")
            topic.write_text("# Part\n# Part\n")
            known = ["index.md", "docs/Topic.md"]
            self.assertEqual(repo_check.check_links(root, [page], known), ([], 3))
            topic.write_text("# Part\n# Next\n")
            self.assertEqual(repo_check.check_links(root, [page], known),
                             (["missing anchor: index.md: docs/Topic.md#part-1"], 3))
            wrong_case = ["index.md", "docs/topic.md"]
            missing = "missing/outside local link: index.md: docs/Topic.md#part"
            self.assertEqual(repo_check.check_links(root, [page], wrong_case), ([missing, missing + "-1"], 3))

    def test_links_reject_missing_file_anchor_and_escape(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory).resolve()
            page = root / "index.md"
            page.write_text('# Here\n[ok](#here)\n[no](missing.md)\n[bad](#absent)\n[out](../outside.md)\n```md\n[example](ignored.md)\n```\n')
            errors, count = repo_check.check_links(root, [page])
            self.assertEqual(count, 4)
            self.assertEqual(len(errors), 3)
            self.assertTrue(any("missing anchor" in e for e in errors))

    def test_script_that_imports_a_deleted_neighbour_is_named(self):
        with tempfile.TemporaryDirectory() as folder:
            scripts = Path(folder) / "scripts"
            scripts.mkdir()
            (scripts / "helper.py").write_text("import json\n")
            user = scripts / "user.py"
            user.write_text("import os.path\nimport numpy\nfrom helper import x\nfrom gone import y\n")
            self.assertEqual(repo_check.check_script_imports(Path(folder), [user]),
                             ["scripts/user.py:4: imports gone, which does not exist"])

    def test_script_imports_visit_match_arms_and_handlers(self):
        text = """\
async def read(value):
    try:
        match value:
            case None:
                import missing_arm as load
            case _:
                from . import sibling
    except ImportError:
        from fallback.module import load
    return "import not_an_import"
"""
        self.assertEqual(sorted(repo_check.import_sites(text)), [[5, "missing_arm"], [9, "fallback.module"]])

    def test_cached_script_imports_follow_content_and_the_current_neighbours(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            scripts = root / "scripts"
            scripts.mkdir()
            (root / "target").mkdir()
            helper, user = scripts / "helper.py", scripts / "user.py"

            def check():
                return repo_check.check_script_imports(root, [user])

            helper.touch()
            user.write_text("from helper import x\n")
            self.assertEqual(check(), [])
            helper.unlink()
            self.assertEqual(check(), ["scripts/user.py:1: imports helper, which does not exist"])
            helper.touch()
            self.assertEqual(check(), [])
            stamp = user.stat()
            user.write_text("from absent import x\n")
            os.utime(user, ns=(stamp.st_atime_ns, stamp.st_mtime_ns))
            self.assertEqual(check(), ["scripts/user.py:1: imports absent, which does not exist"])
            (root / "target/script-imports.json").write_text("interrupted")
            self.assertEqual(check(), ["scripts/user.py:1: imports absent, which does not exist"])
            user.write_text("example = 'from absent import x'\n")
            self.assertEqual(check(), [])

    def test_contributor_examples_survive_only_while_their_sources_exist(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            skill = root / ".agents/skills/thrum-engineering"
            refs = skill / "references"
            refs.mkdir(parents=True)
            (skill / "SKILL.md").write_text("---\nname: thrum-engineering\ndescription: Help contributors\n---\n")
            page = refs / "patterns.md"
            source = root / "crates/render/src/view.rs"
            source.parent.mkdir(parents=True)
            source.touch()
            (root / "history.md").write_text("FrameHost")
            page.write_text("Copy from `crates/render/src/view.rs`.\n```rust\nlet a: RenderView;\n```\n")
            self.assertEqual(repo_check.check_skills(root), [])
            source.unlink()
            self.assertIn("missing example source crates/render/src/view.rs", " ".join(repo_check.check_skills(root)))
            page.write_text("```rust\nlet a: FrameHost;\n```\n")
            self.assertIn("patterns.md:2: example uses retired engine type FrameHost", " ".join(repo_check.check_skills(root)))

    def test_cached_source_checks_follow_bytes_and_production_ownership(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory).resolve()
            (root / "target").mkdir()
            (root / "Cargo.toml").write_text("[workspace]\n")
            channel = repo_check.rust_compiler.CHANNEL
            (root / "rust-toolchain.toml").write_text(f'[toolchain]\nchannel="{channel}"\n')
            name = "crates/thrum-game/src/watch.rs"
            source = root / name
            source.parent.mkdir(parents=True)
            plain = "#[cfg(test)]\nfn probe() {}\n// cargo +custom\n"
            source.write_text(plain)

            def check(roles):
                facts = repo_check.FileChecks(repo_check.rust_imports.Sources(root))
                errors, _ = repo_check.check_rust_layout(root, [source], roles, read=facts.read)
                errors += repo_check.rust_compiler.disagreements(root, [name], read=facts.read)
                facts.save()
                return errors

            self.assertEqual(check({name}), [])
            with patch.object(repo_check, "code_lines", side_effect=AssertionError("warm scan")):
                error, = check(set())
                self.assertIn("may gate only a test module", error)
            stamp = source.stat()
            source.write_text(plain.replace("custom", "stable"))
            os.utime(source, ns=(stamp.st_atime_ns, stamp.st_mtime_ns))
            error, = check({name})
            self.assertIn(f"{name}:3:", error)
            (root / "target/repository-files.json").write_text("interrupted")
            self.assertEqual(check({name}), [error])

    def test_cached_test_features_follow_the_current_parent_and_tier(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory).resolve()
            (root / "target").mkdir()
            folder = root / "crates/game"
            source = folder / "src"
            source.mkdir(parents=True)
            parent = source / "lib.rs"
            child = source / "checks.rs"
            parent.write_text("mod checks;\n")
            package = {"id": "game", "name": "game", "manifest_path": str(folder / "Cargo.toml"),
                       "features": {"probe": []}, "dependencies": [],
                       "targets": [{"kind": ["lib"], "name": "game", "src_path": str(parent)}]}
            metadata = {"workspace_members": ["game"], "packages": [package]}

            def check(tier=""):
                facts = repo_check.FileChecks(repo_check.rust_imports.Sources(root))
                errors = repo_check.check_feature_tests(root, metadata, tier, read=facts.read)
                facts.save()
                return errors

            child.write_text('#[cfg(feature = "probe")]\nfn inspect() {}\n')
            self.assertEqual(check(), [])
            parent.write_text("#[cfg(test)]\nmod checks;\n")
            error, = check()
            self.assertIn("checks.rs:1", error)
            self.assertEqual(check("game features=probe lib\n"), [])
            self.assertEqual(check(), [error])
            child.unlink()
            self.assertEqual(check(), [])
            child.write_text('#[cfg(feature = "probe")]\nfn inspect() {}\n')
            self.assertEqual(check(), [error])
            parent.write_text("mod checks;\n")
            self.assertEqual(check(), [])

    def test_rust_layout_rejects_test_items_in_production_and_bare_ignore(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory).resolve()
            src = root / "crates/core/src/lib.rs"
            src.parent.mkdir(parents=True)
            src.write_text(
                "#[cfg(test)]\nmod tests;\n"
                "#[cfg(test)]\n#[path = \"x.rs\"]\npub(crate) mod observer {}\n"
                "#[cfg(test)]\nfn probe() {}\n"
                "#[test]\n#[ignore = \"device only\"]\nfn reasoned() {}\n"
                "#[test]\n#[ignore]\nfn bare() {}\n"
            )
            integration = root / "crates/core/tests/it.rs"
            integration.parent.mkdir()
            integration.write_text("#[cfg(test)]\nfn helper() {}\n")
            errors, notes = repo_check.check_rust_layout(root, repo_check.rust_files(root))
            self.assertEqual(len(errors), 2)
            self.assertEqual(notes, [])
            self.assertTrue(any("lib.rs:6" in e and "test module" in e for e in errors))
            self.assertTrue(any("lib.rs:12" in e and "needs a reason" in e for e in errors))

    def test_the_engine_names_types_as_a_game_does(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            source = root / "crates/thrum-game/src/save"
            source.mkdir(parents=True)
            compilers = "let name = std::any::type_name::<T>();"
            (source.parent / "names.rs").write_text(compilers)
            (source / "kept.rs").write_text("let name = crate::names::type_name::<T>();")
            self.assertEqual(repo_check.check_engine_names(root), [])
            for text in (compilers, "use std::any::{Any, type_name};"):
                (source / "kept.rs").write_text(text)
                self.assertEqual(len(repo_check.check_engine_names(root)), 1)

    def test_file_size_counts_code_only_and_separates_note_from_limit(self):
        note_at, limit = repo_check.FILE_LINES["production"]
        body = "fn f() {}\n"
        padding = "\n// comment\n" * limit
        inline_tests = "#[cfg(test)]\nmod tests {\n" + body * limit + "}\n"
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory).resolve()
            src = root / "crates/core/src"
            src.mkdir(parents=True)
            (src / "small.rs").write_text(body * note_at + padding + inline_tests)
            (src / "noted.rs").write_text(body * (note_at + 1))
            (src / "large.rs").write_text(body * (limit + 1))
            (src / "tests.rs").write_text(body * (limit + 1))
            errors, notes = repo_check.check_rust_layout(root, repo_check.rust_files(root))
            self.assertEqual([e.split(":")[0] for e in errors], ["crates/core/src/large.rs"])
            self.assertEqual([n.split(":")[0] for n in notes], ["crates/core/src/noted.rs", "crates/core/src/tests.rs"])

    def test_explicit_and_duplicate_heading_anchors(self):
        self.assertEqual(repo_check.anchors('# One\n# One\n<a id="manual"></a>\n'), {'one', 'one-1', 'manual'})

    def test_compiler_boundaries_survive_workspace_policy_edits(self):
        names = ("unsafe_code", "unreachable_pub", "private_interfaces", "private_bounds")
        with tempfile.TemporaryDirectory() as work:
            root = Path(work)
            cargo = root / "Cargo.toml"
            def check(levels):
                body = "".join(f"{key} = {value}\n" for key, value in levels.items())
                cargo.write_text("[workspace.lints.rust]\n" + body)
                return repo_check.check_workspace_lints(root)

            self.assertEqual(len(check({})), len(names))
            allowed = dict.fromkeys(names, '"deny"')
            self.assertEqual(check(allowed), [])
            for name in names:
                for value in ('"forbid"', '{ level = "deny", priority = -1 }'):
                    self.assertEqual(check(allowed | {name: value}), [])
                for value in ('"warn"', '{ level = "allow" }'):
                    errors = check(allowed | {name: value})
                    self.assertEqual(len(errors), 1)
                    self.assertIn(name, errors[0])

    def test_even_registered_build_and_conditional_dependencies_must_be_acyclic(self):
        with tempfile.TemporaryDirectory() as work:
            root = Path(work).resolve()
            packages = []
            policy = {"packages": {}}
            for name in ("data", "tools", "view"):
                path = root / name / "Cargo.toml"
                path.parent.mkdir()
                path.write_text("[package]\nversion.workspace=true\nedition.workspace=true\n"
                                "rust-version.workspace=true\npublish.workspace=true\n[lints]\nworkspace=true\n")
                packages.append({"id": name, "name": name, "manifest_path": str(path), "dependencies": []})
                policy["packages"][name] = {"manifest": f"{name}/Cargo.toml", "allowed_workspace_dependencies": []}
            edges = policy["packages"]
            metadata = {"workspace_members": list(edges), "packages": packages}
            packages[0]["dependencies"] = [{"name": "tools", "kind": "build", "path": str(root / "tools"),
                                            "rename": "generator", "target": "cfg(windows)"}]
            edges["data"]["build_workspace_dependencies"] = ["tools"]
            packages[1]["dependencies"] = [{"name": "view", "path": str(root / "view"), "optional": True}]
            edges["tools"]["allowed_workspace_dependencies"] = ["view"]
            packages[2]["dependencies"] = [{"name": "data", "kind": "dev", "path": str(root / "data")}]
            edges["view"]["dev_only_workspace_dependencies"] = ["data"]
            self.assertEqual(repo_check.check_packages(root, metadata, policy), [])
            del edges["view"]["dev_only_workspace_dependencies"]
            for kind, permission in [(None, "allowed_workspace_dependencies"), ("build", "build_workspace_dependencies")]:
                with self.subTest(kind=kind):
                    packages[2]["dependencies"][0]["kind"] = kind
                    edges["view"][permission] = ["data"]
                    errors = repo_check.check_packages(root, metadata, policy)
                    self.assertEqual(len(errors), 1)
                    self.assertIn("workspace dependency cycle", errors[0])
                    route = errors[0].split(" through ")[1].split(" -> ")
                    self.assertEqual(route[0], route[-1])
                    self.assertEqual(set(zip(route, route[1:])), {("data", "tools"), ("tools", "view"), ("view", "data")})
                    edges["view"][permission] = []

    def test_dependency_policy_catches_renamed_target_build_edge(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory).resolve()
            packages = []
            policy = {"packages": {}}
            for name in ("core", "tools"):
                path = root / name / "Cargo.toml"
                path.parent.mkdir()
                path.write_text('[package]\nversion.workspace=true\nedition.workspace=true\nrust-version.workspace=true\npublish.workspace=true\n[lints]\nworkspace=true\n')
                packages.append({"id": name, "name": name, "manifest_path": str(path), "dependencies": []})
                policy["packages"][name] = {"manifest": f"{name}/Cargo.toml", "allowed_workspace_dependencies": []}
            metadata = {"workspace_members": ["core", "tools"], "packages": packages}
            self.assertEqual(repo_check.check_packages(root, metadata, policy), [])
            packages[0]["dependencies"] = [{"name": "tools", "rename": "innocent_alias", "path": str(root / "tools"), "kind": "build", "target": 'cfg(windows)'}]
            self.assertIn("forbidden workspace dependency: core -> tools", repo_check.check_packages(root, metadata, policy))
            rule = policy["packages"]["core"]
            def check():
                return repo_check.check_packages(root, metadata, policy)
            rule["allowed_workspace_dependencies"] = ["tools"]
            self.assertTrue(any("unregistered build dependency" in e for e in check()))
            rule["allowed_workspace_dependencies"] = []
            rule["build_workspace_dependencies"] = ["tools"]
            self.assertEqual(check(), [])
            edge = packages[0]["dependencies"][0]
            packages[0]["dependencies"].append(dict(edge, kind=None))
            self.assertTrue(any("forbidden workspace dependency" in e for e in check()))
            rule["allowed_workspace_dependencies"] = ["tools"]
            self.assertEqual(check(), [])
            packages[0]["dependencies"].pop()
            self.assertTrue(any("unused normal" in e for e in check()))
            del rule["build_workspace_dependencies"]
            rule["dev_only_workspace_dependencies"] = ["tools"]
            self.assertTrue(any("both lists" in e for e in check()))
            rule["allowed_workspace_dependencies"] = []
            edge["kind"] = "dev"
            self.assertEqual(check(), [])
            for kind in (None, "build"):
                with self.subTest(kind=kind):
                    packages[0]["dependencies"] = [edge, dict(edge, kind=kind)]
                    self.assertIn(f"test-only workspace dependency: core -> tools ({kind or 'normal'} on cfg(windows))", check())
            del policy["packages"]["tools"]
            self.assertTrue(any("registry mismatch" in e for e in repo_check.check_packages(root, metadata, policy)))

    def test_only_reuses_tree_data_when_every_input_matches_and_rechecks_policy(self):
        with tempfile.TemporaryDirectory() as tmp, patch("dev_features.subprocess.run") as cargo:
            root = Path(tmp)
            (root / "target").mkdir()
            manifests = ["Cargo.toml", "Cargo.lock", "patched/Cargo.toml"]
            (root / "patched").mkdir()
            for name in manifests:
                (root / name).write_text("first")
            meta = {"workspace_members": ["cli"], "packages": [
                {"id": "cli", "name": "thrum-cli", "manifest_path": str(root / "Cargo.toml")}]}

            def check(expected, quick=True):
                read = repo_check.dev_features.tree_reader(root, meta, manifests, quick=quick)
                return repo_check.check_feature_trees(
                    root, "stable", [("cli", "thrum-cli", None, expected)], metadata=meta, read=read)

            expected = {"thrum-cli"}
            cargo.return_value = subprocess.CompletedProcess([], 0, "thrum-cli v1.0.0", "")
            self.assertEqual(check(expected), [])
            self.assertTrue(check(expected | {"thrum-link"}))
            self.assertEqual(cargo.call_count, 1)
            for name in manifests:
                path = root / name
                before = path.stat()
                path.write_text("other")
                os.utime(path, ns=(before.st_atime_ns, before.st_mtime_ns))
                self.assertEqual(check(expected), [])
            self.assertEqual(cargo.call_count, 4)
            self.assertEqual(check(expected, quick=False), [])
            self.assertEqual(cargo.call_count, 5)
            next((root / "target").glob("tree-*.json")).write_text("partial")
            cargo.return_value = subprocess.CompletedProcess([], 1, "", "broken")
            self.assertIn("broken", str(check(expected)))
            self.assertIn("broken", str(check(expected)))
            self.assertEqual(cargo.call_count, 7)

    def test_profiles_include_workspace_members_regardless_of_package_name(self):
        members = {"core": "thrum-core", "viewer": "town", "tool": "xtask", "external": "serde"}
        meta = {"workspace_members": ["core", "viewer", "tool"], "packages": [
            {"id": key, "name": value} for key, value in members.items()
        ]}
        tree = "\n".join(f"{p} v1.0.0" for p in members.values())
        read = lambda *a, **k: subprocess.CompletedProcess([], 0, tree, "")
        for features in ("", None):
            with self.subTest(features=features):
                profile = ("tiny", "thrum-core", features, {"thrum-core"})
                self.assertEqual(repo_check.check_feature_trees(
                    ".", "stable", [profile], metadata=meta, read=read), [
                        "tiny: unexpected package town", "tiny: unexpected package xtask",
                    ])

    @patch("repo_check.subprocess.run")
    def test_exact_engine_trees_catch_transitive_features_and_device_packages(self, run):
        for profile in cargo_profiles.profiles(repo_check.ROOT):
            name, package, features, expected = profile
            full = set(expected)
            if "thrum-render" in full:
                full.add("wgpu")

            def check(packages):
                output = "\n".join(f"{p} v0.1.0" for p in packages)
                run.reset_mock()
                run.return_value = subprocess.CompletedProcess([], 0, output, "")
                meta = {"workspace_members": [], "packages": []}
                errors = repo_check.check_feature_trees(".", "stable", [profile], metadata=meta)
                run.assert_called_once()
                flags = run.call_args.args[0]
                self.assertIn(package, flags)
                self.assertNotIn("--workspace", flags)
                if features is None:
                    self.assertIn("--all-targets", flags)
                    self.assertNotIn("--edges", flags)
                else:
                    self.assertIn("--no-default-features", flags)
                    if name.endswith("-tests"):
                        self.assertNotIn("--edges", flags)
                    else:
                        self.assertIn("normal", flags)
                    web = name in {"flat-shell", "flat", "indoor", "weather", "water", "weather-water"}
                    self.assertIn("wasm32-unknown-unknown" if web else "all", flags)
                    if features:
                        self.assertIn(features, flags)
                return "\n".join(errors)

            self.assertEqual(check(full), "", name)
            if package == "thrum-core":
                for pool in ("rayon", "rayon-core"):
                    self.assertIn(f"competing worker pool {pool}", check(full | {pool}))
            self.assertIn("thrum-extra", check(full | {"thrum-extra"}))
            self.assertIn("missing", check(full - {package}))
            if "wgpu" not in full:
                for offender in ("wgpu", "wgpu-hal", "winit", "cpal", "thrum-audio", "thrum-render"):
                    self.assertIn(f"device dependency {offender}", check(full | {offender}))

    def test_headless_tests_reject_a_device_pulled_only_by_a_dev_dependency(self):
        profiles = {row[0]: row for row in cargo_profiles.profiles(repo_check.ROOT)}
        for name, features in (("headless", ""), ("multiplayer", "multiplayer")):
            runtime, tests = profiles[name], profiles[f"{name}-tests"]
            self.assertEqual(tests[1:3], ("thrum-game", features))
            self.assertEqual(tests[3], runtime[3] | {"thrum-named", "thrum-test-support", "thrum-transport"})

            def resolve(command, **_kwargs):
                self.assertIn("--no-default-features", command)
                self.assertEqual(command[command.index("--target") + 1], "all")
                if features:
                    self.assertEqual(command[command.index("--features") + 1], features)
                else:
                    self.assertNotIn("--features", command)
                # A headless game links no devices. A test helper can still enable
                # wgpu/noop through its own features in the same resolution.
                tree = runtime[3] if "--edges" in command else tests[3] | {"wgpu"}
                output = "\n".join(f"{p} v0.1.0" for p in tree)
                return subprocess.CompletedProcess(command, 0, output, "")

            errors = repo_check.check_feature_trees(".", "stable", [runtime, tests], read=resolve, metadata={"workspace_members": [], "packages": []})
            self.assertEqual(errors, [f"{name}-tests: device dependency wgpu"])

    def test_independent_web_profiles_are_present_and_disjoint(self):
        profiles = {label: (set(features.split(",")), set(packages))
                    for label, _, features, packages in cargo_profiles.profiles(repo_check.ROOT) if features}
        flat, allowed = profiles["flat"]
        self.assertEqual(flat, {"multiplayer", "interface", "sound"})
        self.assertTrue({"thrum-ui", "thrum-render", "thrum-audio", "thrum-network"} <= allowed)
        self.assertTrue({"thrum-asset-gpu", "thrum-sim3d", "thrum-land", "thrum-animation", "thrum-water",
                         "thrum-clouds", "thrum-dynamics3d", "thrum-nav-overlay"}.isdisjoint(allowed))
        base, packages = profiles["indoor"]
        self.assertEqual(base, {"multiplayer", "play", "ui", "sound", "pinned-metal"})
        self.assertTrue({"weather", "water", "outdoors"}.isdisjoint(base))
        self.assertTrue({"thrum-water", "thrum-clouds", "thrum-rain-model"}.isdisjoint(packages))
        for label, feature, only, absent in [
            ("weather", "weather", "thrum-clouds", "thrum-water"),
            ("water", "water", "thrum-water", "thrum-clouds"),
        ]:
            features, closed = profiles[label]
            self.assertEqual(features, base | {feature})
            self.assertIn(only, closed)
            self.assertNotIn(absent, closed)
        for group in [0, 1]:
            self.assertEqual(profiles["weather-water"][group],
                             profiles["weather"][group] | profiles["water"][group])

    def test_the_shipping_contract_runs_against_the_cli_library(self):
        row = cargo_cases.PAGE_FEATURE_TEST
        for path in (*cargo_profiles.PAGE_INPUTS, "crates/thrum-cli/src/engine/tests.rs"):
            self.assertEqual(cargo_cases.for_changes([path]), (row,), path)
        with patch("cargo_cases.subprocess.run") as run:
            run.return_value = subprocess.CompletedProcess([], 0, f"test {row.name} ... ok\n", "")
            self.assertEqual(cargo_cases.run(".", [row]), [])
            self.assertIn("--lib", run.call_args.args[0])
            self.assertNotIn("--test", run.call_args.args[0])

    def test_a_missing_or_duplicate_page_recipe_is_not_a_smaller_success(self):
        with tempfile.TemporaryDirectory() as directory:
            spec = Path(directory) / cargo_profiles.PAGE_SPEC
            spec.parent.mkdir(parents=True)
            data = (repo_check.ROOT / cargo_profiles.PAGE_SPEC).read_text()
            entries = data.splitlines(keepends=True)
            for change in (data + entries[0], "".join(entries[1:]), data.replace("\t", " ", 1)):
                spec.write_text(change)
                with self.assertRaises(ValueError):
                    cargo_profiles.profiles(directory)

    def test_one_lake_and_late_join_use_distinct_features_in_the_integration_target(self):
        for path in ("crates/thrum-game/tests/water3d.rs", "crates/thrum-game/tests/it.rs"):
            cases = [row for row in cargo_cases.for_changes([path]) if row.name.startswith("water3d::")]
            self.assertEqual([row.features for row in cases], ["default", "default,multiplayer"])
            for row in cases:
                with self.subTest(path=path, features=row.features), patch("cargo_cases.subprocess.run") as run:
                    run.return_value = subprocess.CompletedProcess([], 0, f"test {row.name} ... ok\n", "")
                    self.assertEqual(cargo_cases.run(".", [row]), [])
                    args = run.call_args.args[0]
                    self.assertIn("--no-default-features", args)
                    self.assertEqual(args[args.index("--features") + 1], row.features)
                    self.assertEqual(args[args.index("--test") + 1], "it")
                    self.assertNotIn("--lib", args)

    def test_the_sdk_fixture_is_compiled_with_and_without_multiplayer(self):
        for file in ("test-fixtures/level_file.rs", "test-fixtures/main.rs", "tests/scenery3d.rs"):
            cases = cargo_cases.for_changes(["crates/thrum-game/" + file])
            self.assertEqual([(case.name, case.integration, case.features) for case in cases], [
                (cargo_cases.LEVEL, "it", "default"), (cargo_cases.LEVEL, "it", "default,multiplayer"),
            ], file)
        selected = cargo_cases.for_changes(["crates/thrum-game/test-fixtures/other.rs"])
        self.assertEqual([case.features for case in selected], ["default"])
        self.assertEqual(cargo_cases.for_changes(["scripts/cargo_cases.py"]), cargo_cases.ISOLATED_TESTS)

    def test_a_case_with_the_same_name_in_two_binaries_has_two_owners(self):
        library = cargo_cases.Case("demo", "", "load::reads")
        suite = cargo_cases.Case("demo", "", "load::reads", integration="it")
        for path, expected in (("src/load.rs", library), ("tests/load.rs", suite)):
            self.assertEqual(cargo_cases.for_changes(["crates/demo/" + path], [library, suite]), (expected,))
        self.assertIn("--lib", library.command())
        self.assertNotIn("--lib", suite.command())
        args = suite.command()
        self.assertEqual(args[args.index("--test") + 1], "it")

    def test_quick_selects_the_case_in_its_own_file_or_a_parent(self):
        cases = cargo_cases.ISOLATED_TESTS
        cli = tuple(row for row in cases if row.package == "thrum-cli" and row.integration)
        self.assertTrue({"cloth", "figures", "sound_catalog", "effect_files_cli"} <=
                        {row.name.split("::")[0] for row in cli})
        for row in cli:
            module = row.name.split("::")[0]
            path = f"crates/thrum-cli/tests/{module}.rs"
            self.assertEqual(cargo_cases.for_changes([path, path]), (row,))
        self.assertEqual(cargo_cases.for_changes(["crates/thrum-cli/tests/it.rs"]), cli)
        def group(prefix):
            return tuple(row for row in cases if row.name.startswith(prefix))

        self.assertEqual(cargo_cases.for_changes(["crates/thrum-game/src/game/assets.rs"]),
                         group("game::assets::"))
        for tail in ["recording/sent.rs", "recording/sent/tests.rs", "recording/sent/mod.rs"]:
            path = "crates/thrum-game/src/game/" + tail
            self.assertEqual(cargo_cases.for_changes([path]), group("game::recording::sent::"))
        for tail in ["play/hosted.rs", "play/hosted/outdoors.rs"]:
            path = "crates/thrum-game/src/game/" + tail
            self.assertEqual(cargo_cases.for_changes([path]), group("game::play::hosted::outdoors::"))
        self.assertEqual(cargo_cases.for_changes(["tools/dev-features/Cargo.toml"]), cases)
        self.assertEqual(cargo_cases.for_changes(["crates/thrum-game/src/game/screen.rs"]), ())

    def test_feature_off_selection_follows_the_outdoor_producers(self):
        def selected(path):
            rows = cargo_cases.for_quick([path])
            return {case.name.split("::")[-1]: case.features for case in rows
                    if case.name.startswith("game::play::hosted::outdoors::")}

        wood = {"drawing_a_wood_needs_only_play": "play,ui,sound"}
        sky = {"a_game_with_weather_says_which_feature_draws_it": "water"}
        lake = {"a_game_with_water_says_which_feature_draws_it": "weather"}
        src = "crates/thrum-game/src/"
        for path in ("game/host/scene/definition.rs", "game/host/scene.rs", "game/host/compile.rs",
                     "game/definition.rs", "game/screen/recipe.rs"):
            self.assertEqual(selected(src + path), sky, path)
        for path in ("level3d/land.rs", "level3d/shown.rs", "level3d.rs"):
            self.assertEqual(selected(src + path), wood | lake, path)
        for path in (src + "game/play/hosted/outdoors/wood.rs", "crates/thrum-asset-gpu/src/wood.rs"):
            self.assertEqual(selected(path), wood, path)
        self.assertEqual(selected(src + "game/play/hosted/outdoors.rs"), wood | sky | lake)
        self.assertEqual(selected(src + "game/play/hosted/outdoors/rain.rs"), {})

    def test_every_named_feature_case_has_a_source_that_triggers_it(self):
        root = Path(__file__).resolve().parents[1]
        cases = cargo_cases.ISOLATED_TESTS
        found = set()

        # A single changed path can select a case by exact name or by a declared folder.
        # Test the real selector on those paths, keeping source and integration targets apart.
        roots = tuple(f"crates/{case.package}/{case.directory}/" for case in cases)
        paths = {path for case in cases for path in case.source_paths if path.startswith(roots)}
        for folder in [path for path in paths if path.endswith("/")]:
            paths.update(p.relative_to(root).as_posix() for p in (root / folder).rglob("*.rs"))
        for path in paths:
            if path.endswith(".rs") and (root / path).is_file():
                text = (root / path).read_text()
                for row in cargo_cases.for_changes([path]):
                    if "fn " + row.name.split("::")[-1] + "(" in text:
                        found.add(row)
        self.assertEqual(found, set(cases))

    def test_only_stays_static_and_quick_propagates_an_isolated_failure(self):
        source = "crates/thrum-cli/tests/cloth.rs"
        with patch("repo_check.only", return_value=[]), patch("cargo_cases.run") as run:
            with patch.object(sys, "argv", ["repo_check.py", "--only", source]):
                self.assertEqual(repo_check.main(), 0)
                run.assert_not_called()
            with patch.object(sys, "argv", ["repo_check.py", "--quick", source]):
                run.return_value = ["the required case was filtered out"]
                with patch("sys.stderr"):
                    self.assertEqual(repo_check.main(), 1)
                run.assert_called_once_with(repo_check.ROOT, cargo_cases.for_changes([source]))

    def test_quick_selects_stage_observers_and_their_providers_once(self):
        self.enterContext(patch("repo_check.only", return_value=[]))
        self.enterContext(patch("sys.stdout"))
        run = self.enterContext(patch("cargo_cases.run", return_value=[]))

        def selected(paths):
            run.reset_mock()
            with patch.object(sys, "argv", ["repo_check.py", "--quick", *paths]):
                self.assertEqual(repo_check.main(), 0)
            self.assertLessEqual(run.call_count, 1)
            return run.call_args.args[1] if run.called else ()

        names = {case.name for case in cargo_cases.STAGE_BUDGETS}
        for path, prefix in [
            ("crates/thrum-render/src/synthetic/scene_graph/attachment.rs", cargo_cases.FORWARD_TESTS),
            ("crates/thrum-render/src/features/metalfx.rs", cargo_cases.FORWARD_TESTS),
            ("crates/thrum-render/src/synthetic/taau.rs", cargo_cases.FORWARD_TESTS),
            ("crates/thrum-render/src/resources/native.rs", cargo_cases.FORWARD_TESTS),
            ("crates/thrum-test-support/src/no_gpu.rs", "binding::tests::portable_layout_validation"),
            ("crates/thrum-land-gpu/src/grass.rs", "beside::grass_and_ground"),
            ("crates/thrum-land-gpu/src/grow.wgsl", "beside::grass_and_ground"),
            ("crates/thrum-land-gpu/src/making.rs", "beside::grass_and_ground"),
            ("crates/thrum-render/src/synthetic/forward/bindings.rs", "beside::grass_and_ground"),
            ("crates/thrum-render/src/binding.rs", "binding::tests::"),
            ("crates/thrum-render/src/visibility.rs", "visibility::tests::"),
            ("crates/thrum-render/src/visibility.wgsl", "visibility::tests::"),
            ("crates/thrum-render/src/visibility/secondary.rs", "visibility::tests::"),
            ("crates/thrum-render/src/visibility/casters.rs", "visibility::tests::"),
            ("crates/thrum-render/src/records/view.wgsl", "synthetic::view::temporal_tests::"),
            ("crates/thrum-render/src/records/view_aux.wgsl", "synthetic::view::temporal_tests::"),
            ("crates/thrum-render/src/environment_light.wgsl", "synthetic::shadow::tests::rained::"),
            ("crates/thrum-render/src/synthetic/shadow/rained.rs", "synthetic::shadow::tests::rained::"),
            ("crates/thrum-render/src/records/instance.wgsl", "contracts::abi_encodes"),
            ("crates/thrum-render/src/records/material.wgsl", "contracts::abi_encodes"),
            ("crates/thrum-render/src/records/material.wgsl", "draw::model::tests::"),
            ("crates/thrum-asset-gpu/src/skin/draw.rs", "cooked_view_gpu::tier_dissolve::cooked_models"),
            ("crates/thrum-asset-gpu/src/instances/draw.rs", "cooked_view_gpu::tier_dissolve::cooked_models"),
            ("crates/thrum-asset-gpu/src/material.rs", "cooked_view_gpu::tier_dissolve::cooked_models"),
            ("crates/thrum-asset-gpu/tests/cooked_view_gpu/support.rs", "cooked_view_gpu::tier_dissolve::cooked_models"),
            ("crates/thrum-asset-gpu/src/draw.rs", "draw::model::tests::"),
            ("crates/thrum-asset-gpu/src/draw/model.rs", "draw::model::tests::"),
            ("crates/thrum-render/src/records/serials.wgsl", "visibility::tests::"),
            ("crates/thrum-render/src/capabilities/device.rs", "binding::tests::"),
            ("crates/thrum-render/src/synthetic/preparation/lighting.rs", "binding::tests::"),
            ("crates/thrum-render/src/synthetic/preparation/lighting.rs",
             cargo_cases.LIGHT_TESTS + "the_look_gives_way_where_a_device_reads_no_more_images"),
            ("crates/thrum-water/src/prepare/portable.rs",
             cargo_cases.LIGHT_TESTS + "cooked_draws_fit_the_selected_sky_for_every_camera_layout"),
            ("crates/thrum-render/src/synthetic/preparation/light_group_binding.rs", cargo_cases.WATER_TESTS),
            ("crates/thrum-render/src/synthetic/secondary_views.rs", cargo_cases.SECONDARY_TESTS),
            ("crates/thrum-render/src/synthetic/monitor_sheet.rs", cargo_cases.SECONDARY_TESTS),
            ("crates/thrum-render/src/synthetic/surfaces.rs", cargo_cases.SECONDARY_TESTS),
            ("crates/thrum-render/src/sun_path.rs", cargo_cases.LIGHT_TESTS),
            ("crates/thrum-render/src/wetness.rs", cargo_cases.LIGHT_TESTS),
            ("crates/thrum-render/src/light_group.rs", cargo_cases.LIGHT_TESTS),
            ("crates/thrum-render/src/graph.rs", "graph::tests::"),
            ("crates/thrum-render/src/features/surface.rs", cargo_cases.WATER_TESTS),
            ("crates/thrum-render/src/synthetic/forward/rain_rings.wgsl", cargo_cases.LIGHT_TESTS),
            ("crates/thrum-render/src/sprite/hook.rs", "sprite::graph::tests::sprite_hooks"),
            ("crates/thrum-render/src/cloud_sea/gpu.rs", "prepared_in_place_gpu::liquid_navigation"),
            ("crates/thrum-render/src/shaders/display.rs", "hook::tests::"),
            ("crates/thrum-shader-check/src/reserved.rs", "hook::tests::"),
            ("crates/thrum-shader-check/src/source.rs", "hook::tests::"),
            ("crates/thrum-shader-check/src/preamble.rs", "hook::tests::"),
            ("crates/thrum-shader-check/src/source.rs", "tests::the_fragment_cost_limit"),
            ("crates/thrum-shader-check/src/preamble.rs", "tests::the_fragment_cost_limit"),
            ("crates/thrum-clouds/src/shade/preparation.rs", "portable_limits_gpu::ground_fog"),
            ("crates/thrum-clouds/tests/placed_fixture.rs", "portable_limits_gpu::ground_fog"),
            ("crates/thrum-asset-gpu/src/wood/programs.rs", "portable_limits_gpu::ground_fog"),
            ("crates/thrum-asset-gpu/src/draw/foliage/impostor.rs", "draw::foliage::impostor::tests::foliage_materials"),
            ("crates/thrum-clouds/src/layer.wgsl", "layer::tests::"),
            ("crates/thrum-water/src/map_gpu/unjoined_flow.wgsl", cargo_cases.WATER_TESTS),
            ("crates/thrum-test-support/src/frame/fixture.rs", "prepare::budget_tests::"),
            ("crates/thrum-water/src/optics/reflection.wgsl", "prepare::budget_tests::"),
            ("crates/thrum-render/src/synthetic/forward/rain_rings.wgsl", "prepare::budget_tests::"),
            ("crates/thrum-shader-check/src/weight.rs", "prepare::budget_tests::"),
            ("crates/thrum-water/src/optics/scenery.wgsl", cargo_cases.WATER_TESTS + "only_falling_films"),
            ("crates/thrum-render/src/rain/gpu.rs", "beside::grass_and_ground"),
            ("crates/thrum-sea/src/rain.rs", "underwater::lens_admission::rain_flow"),
            ("crates/thrum-sea/src/filtered.rs", "underwater::lens_admission::rain_flow"),
            ("crates/thrum-nav-overlay/src/gpu.rs", "prepared_in_place_gpu::liquid_navigation"),
            ("crates/thrum-render/src/drawn3d/gpu.rs", "prepared_in_place_gpu::liquid_navigation"),
            ("crates/thrum-water/src/liquid/background.rs", "prepared_in_place_gpu::liquid_navigation"),
            ("crates/thrum-water/src/records.rs", "prepared_in_place_gpu::liquid_navigation"),
            ("crates/thrum-water/src/prepare/passes.rs", "prepared_in_place_gpu::liquid_navigation"),
            ("crates/thrum-test-support/examples/weigh_shader.rs", "weight::tests::"),
            ("scripts/shader_weights.mjs", "weight::tests::"),
            ("crates/thrum-shader-check/src/weight.rs", "tests::the_fragment_cost_limit"),
        ]:
            with self.subTest(path=path):
                cases = selected([path, path])
                self.assertEqual(len(set(cases)), len(cases))
                self.assertTrue(any(row.name.startswith(prefix) for row in cases))
                self.assertLess({row.name for row in cases}, names)
        for path in ["book/example.md", "crates/thrum-render/src/synthetic-peer/file.rs",
                     "crates/thrum-game/src/game/screen.rs", "crates/thrum-water-model/src/map.rs"]:
            self.assertEqual(selected([path]), (), path)
        all_cases = selected(["scripts/cargo_cases.py"])
        cut = len(cargo_cases.ISOLATED_TESTS)
        self.assertEqual(all_cases[:cut], cargo_cases.ISOLATED_TESTS)
        self.assertEqual([row.name for row in all_cases[cut:]], [row.name for row in cargo_cases.STAGE_BUDGETS])
        for case in all_cases[cut:]:
            self.assertNotIn("--no-default-features", case.command())
        for case in cargo_cases.ISOLATED_TESTS + cargo_cases.STAGE_BUDGETS:
            self.assertIn("--no-default-features", case.command())

    def test_quick_requires_the_checker_and_assembled_river_even_if_one_proof_was_removed(self):
        source = "crates/thrum-shader-check/src/weight.rs"
        expected = [case for case in cargo_cases.STAGE_BUDGETS if case.package == "thrum-shader-check"]
        self.assertEqual(len(expected), 2)
        expected.append(next(case for case in cargo_cases.STAGE_BUDGETS if case.name.startswith("prepare::budget_tests::")))
        with patch("repo_check.only", return_value=[]), patch("cargo_cases.subprocess.run") as run:
            with patch.object(sys, "argv", ["repo_check.py", "--only", source]):
                self.assertEqual(repo_check.main(), 0)
                run.assert_not_called()
            for omitted in expected:
                with self.subTest(omitted=omitted.name), patch("sys.stderr"), patch.object(
                        sys, "argv", ["repo_check.py", "--quick", source, source]):
                    def passes(args, **_):
                        output = "".join(f"test {row.name} ... ok\n" for row in expected
                                         if row.name in args and row != omitted)
                        return subprocess.CompletedProcess(args, 0, output, "")
                    run.side_effect = passes
                    self.assertEqual(repo_check.main(), 1)
                    self.assertEqual(run.call_count, 2)
                    by_package = {}
                    for launch in run.call_args_list:
                        args = launch.args[0]
                        self.assertIn("--exact", args)
                        self.assertNotIn("--no-default-features", args)
                        by_package[args[args.index("--package") + 1]] = args
                    for case in expected:
                        self.assertEqual(by_package[case.package].count(case.name), 1)
                    run.reset_mock()

    def test_grouped_budget_cases_cannot_mask_a_filtered_out_neighbour(self):
        cases = [
            cargo_cases.Case("tools", "", "tests::visible"),
            cargo_cases.Case("tools", "", "tests::missing"),
            cargo_cases.Case("tools", "play", "tests::visible"),
            cargo_cases.Case("tools", "", "tests::visible", integration="it"),
        ]
        ok = "test tests::visible ... ok\n"
        with patch("cargo_cases.subprocess.run") as run:
            run.return_value = subprocess.CompletedProcess([], 0, ok, "")
            errors = cargo_cases.run(".", cases)
        self.assertEqual(len(errors), 1)
        self.assertIn("expected one passing tests::missing, found 0", errors[0])
        self.assertEqual(run.call_count, 3)
        self.assertIn("tests::missing", run.call_args_list[0].args[0])
        for call in run.call_args_list:
            self.assertIn("--no-default-features", call.args[0])
            self.assertIn("--exact", call.args[0])

    def test_isolated_feature_case_must_execute_exactly_once(self):
        cases = [cargo_cases.Case("a-package", "play", "tests::visible")]
        ok = "test tests::visible ... ok\n"
        for code, output, passes in [
            (0, ok, True), (0, ok * 2, False), (1, ok, False),
            (0, "running 0 tests\n", False), (0, "test tests::visible ... ignored\n", False),
            (0, "test other::tests::visible ... ok\n", False),
        ]:
            with self.subTest(output=output), patch("cargo_cases.subprocess.run") as run:
                run.return_value = subprocess.CompletedProcess([], code, output, "")
                self.assertEqual(not cargo_cases.run(".", cases), passes)
                args = run.call_args.args[0]
                self.assertEqual(args[args.index("--package"):args.index("--")],
                                 ["--package", "a-package", "--lib", "--no-default-features",
                                  "--features", "play", "tests::visible"])
                self.assertIn("--exact", args)
                self.assertNotIn("--workspace", args)

    def test_workspace_registry_refuses_game_declaration(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory).resolve()
            path = root / "examples" / "showcase" / "Cargo.toml"
            path.parent.mkdir(parents=True)
            path.write_text('[package]\nversion.workspace=true\nedition.workspace=true\nrust-version.workspace=true\npublish.workspace=true\n[lints]\nworkspace=true\n')
            metadata = {"workspace_members": ["showcase"], "packages": [
                {"id": "showcase", "name": "showcase", "manifest_path": str(path), "dependencies": []}]}
            base_policy = {"packages": {"showcase": {"manifest": "examples/showcase/Cargo.toml",
                                                     "allowed_workspace_dependencies": []}}}
            self.assertEqual(repo_check.check_packages(root, metadata, base_policy), [])
            with_boundary = copy.deepcopy(base_policy)
            with_boundary["boundaries"] = {"external_game": "showcase", "game_manifest": "examples/showcase/Cargo.toml"}
            self.assertTrue(any("games live outside this workspace" in e
                                for e in repo_check.check_packages(root, metadata, with_boundary)))
            with_role = copy.deepcopy(base_policy)
            with_role["packages"]["showcase"]["role"] = "game"
            self.assertTrue(any("cannot declare itself a game" in e
                                for e in repo_check.check_packages(root, metadata, with_role)))
            with_flag = copy.deepcopy(base_policy)
            with_flag["packages"]["showcase"]["game"] = True
            self.assertTrue(any("cannot declare itself a game" in e
                                for e in repo_check.check_packages(root, metadata, with_flag)))

    def test_unregistered_manifest_is_rejected_without_a_folder_count_limit(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory).resolve()
            registered = root / "crates" / "core" / "Cargo.toml"
            registered.parent.mkdir(parents=True)
            registered.write_text("[package]\nname='core'\n")
            metadata = {"workspace_members": ["core"], "packages": [
                {"id": "core", "name": "core", "manifest_path": str(registered)}]}
            self.assertEqual(repo_check.check_manifest_inventory(root, metadata), [])
            extra = root / "crates" / "new_module" / "Cargo.toml"
            extra.parent.mkdir()
            extra.write_text("[package]\nname='new_module'\n")
            self.assertEqual(repo_check.check_manifest_inventory(root, metadata),
                             ["unregistered package manifest: crates/new_module/Cargo.toml"])

    def test_the_crate_a_game_names_is_apart_and_at_the_engines_version(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory).resolve()
            (root / "Cargo.toml").write_text("[workspace.package]\nversion = '0.2.0'\n")
            metadata = {"workspace_members": [], "packages": []}
            for name in repo_check.APART:
                apart = root / name
                apart.parent.mkdir(parents=True)
                apart.write_text("[package]\nname = 'thrum'\nversion = '0.2.0'\n[workspace]\n")
                self.assertEqual(repo_check.check_manifest_inventory(root, metadata), [])
                apart.write_text("[package]\nname = 'thrum'\nversion = '0.1.0'\n[dependencies]\nlog = '1'\n")
                errors = repo_check.check_manifest_inventory(root, metadata)
                self.assertEqual(len(errors), 2)
                self.assertIn("version must be the engine's, 0.2.0", errors[0])
                apart.unlink()

    def test_long_test_must_sit_in_a_listed_binary_that_holds_only_long_tests(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory).resolve()
            tests = root / "crates" / "core" / "tests"
            (tests / "support").mkdir(parents=True)
            soak = tests / "support" / "soak.rs"
            soak.write_text("mod fly;\n#[test]\nfn quick() {}\n")
            (tests / "support" / "fly.rs").write_text(
                "#[test]\n#[ignore = \"long: ./dev long-tests runs it\"]\nfn hour() {}\n")
            other = tests / "other.rs"
            other.write_text("#[test]\n#[ignore = \"needs a cooked store\"]\nfn cooked() {}\n")
            metadata = {"workspace_members": ["core"], "packages": [{
                "id": "core", "name": "core", "targets": [
                    {"kind": ["test"], "name": "soak", "src_path": str(soak)},
                    {"kind": ["test"], "name": "other", "src_path": str(other)}]}]}
            listed = "# comment\ncore soak release\n"
            check = repo_check.check_long_tests
            self.assertEqual(check(root, metadata, listed), [])
            unlisted = check(root, metadata, "")
            self.assertEqual(len(unlisted), 1)
            self.assertIn("crates/core/tests/support/fly.rs:2: long test hour", unlisted[0])
            self.assertIn(".config/long-tests.txt", unlisted[0])
            other.write_text("#[test]\n#[ignore = \"long: drift after an hour\"]\nfn probe() {}\n")
            self.assertTrue(any("long test probe" in e for e in check(root, metadata, listed)))
            soak.write_text("mod fly;\n#[test]\n#[ignore = \"measurement\"]\nfn timing() {}\n")
            other.write_text("")
            mixed = check(root, metadata, listed)
            self.assertEqual(len(mixed), 1)
            self.assertIn("ignored test timing is in core soak", mixed[0])
            malformed = check(root, metadata, "core soak fast\ncore gone debug\n")
            self.assertTrue(any(e.startswith(".config/long-tests.txt:1: expected `<package> <test binary>[::<module>] release|debug`") for e in malformed))
            self.assertIn(".config/long-tests.txt: core has no test binary gone", malformed)

    def test_a_long_test_line_may_name_one_module_of_a_binary(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory).resolve()
            tests = root / "crates" / "core" / "tests"
            (tests / "soak").mkdir(parents=True)
            it = tests / "it.rs"
            it.write_text("mod soak;\nmod quick;\n")
            (tests / "soak.rs").write_text("mod fly;\n")
            long_test = "#[test]\n#[ignore = \"long: drift only an hour shows\"]\nfn hour() {}\n"
            (tests / "soak" / "fly.rs").write_text(long_test)
            # Another module's ignored test is no concern of the line.
            (tests / "quick.rs").write_text("#[test]\n#[ignore = \"measurement\"]\nfn timing() {}\n")
            metadata = {"workspace_members": ["core"], "packages": [{
                "id": "core", "name": "core", "targets": [
                    {"kind": ["test"], "name": "it", "src_path": str(it)}]}]}
            check = repo_check.check_long_tests
            self.assertEqual(check(root, metadata, "core it::soak release\n"), [])
            self.assertEqual(check(root, metadata, "core it::soak release\ncore it::gone debug\n"),
                             [".config/long-tests.txt: core has no module gone in its test binary it"])
            (tests / "quick.rs").write_text(long_test)
            errors = check(root, metadata, "core it::soak release\n")
            self.assertEqual(len(errors), 1, errors)
            self.assertIn("crates/core/tests/quick.rs:2: long test hour", errors[0])
            (tests / "soak.rs").write_text("#[test]\n#[ignore = \"measurement\"]\nfn timing() {}\n")
            self.assertIn("ignored test timing is in core it::soak",
                          "".join(check(root, metadata, "core it::soak release\n")))

    def test_source_file_reachability_follows_the_changed_parent_and_cfg_paths(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory).resolve()
            package = root / "crates/engine"
            src = package / "src"
            (src / "rules").mkdir(parents=True)
            (src / "platform").mkdir()
            (src / "entry.rs").write_text('mod rules;\nmod platform;\ninclude!("constants.rs");\n')
            (src / "constants.rs").write_text("const TWO: usize = 2;")
            parent = src / "rules.rs"
            parent.write_text("#[cfg(test)]\nmod tests;\n")
            child = src / "rules/tests.rs"
            child.write_text("#[test]\nfn a_rule_runs() {}")
            (src / "platform.rs").write_text(
                '#[cfg_attr(all(target_arch = "aarch64", target_feature = "neon"),\n'
                '    path = "platform/neon.rs")]\n'
                '#[cfg_attr(target_arch = "wasm32", path = "platform/web.rs")]\n'
                '#[cfg_attr(not(any(target_arch = "aarch64", target_arch = "wasm32")), '
                'path = "platform/other.rs")]\npub(crate) mod register;\n')
            for name in ("neon", "web", "other"):
                (src / "platform" / f"{name}.rs").write_text("")
            metadata = {"workspace_members": ["engine"], "packages": [{
                "id": "engine", "name": "engine", "manifest_path": str(package / "Cargo.toml"),
                "targets": [{"src_path": str(src / "entry.rs"), "kind": ["lib"]}]}]}
            check = repo_check.check_source_modules
            self.assertEqual(check(root, metadata), [])
            parent.write_text('// mod tests;\nconst SAMPLE: &str = "mod tests;";\n')
            self.assertEqual(check(root, metadata, only=["crates/other/src/lib.rs"]), [])
            for paths in (None, ["crates/engine/src/rules.rs"], ["crates/engine/Cargo.toml"]):
                errors = check(root, metadata, only=paths)
                self.assertEqual(len(errors), 1, errors)
                self.assertIn("crates/engine/src/rules/tests.rs", errors[0])
            parent.write_text('#[path = "rules/tests.rs"]\nmod contract;\n')
            self.assertEqual(check(root, metadata), [])
            (src / "rules/contract.rs").write_text("")
            (src / "ignored.rs").write_text('r#"include!("ignored.rs");"#')
            self.assertEqual(len(check(root, metadata)), 2)

    def test_source_links_use_rustc_directories_and_ignore_strings_and_comments(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory).resolve()
            files = {
                "entry.rs": 'mod /* comment */ r#type; #[path = r"other/side.rs"] mod alias; '
                            'include!(r#"generated/constants.rs"#); '
                            'const LENGTH: usize = include!("generated/length.rs"); '
                            '#[path="nested"] mod wrapper { mod child; } '
                            'const TEXT: &str = "mod phantom;"; // mod leftover;',
                "type.rs": "mod child;", "type/child.rs": "",
                "other/side.rs": "mod leaf;", "other/leaf.rs": "",
                "generated/constants.rs": "mod leaf;", "generated/leaf.rs": "", "generated/length.rs": "7",
                "nested/child.rs": "mod deep;", "nested/child/deep.rs": "",
            }
            for name, text in {**files, "phantom.rs": "", "leftover.rs": "", "other/side/leaf.rs": ""}.items():
                path = root / name
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text(text)
            reached = repo_check.module_files(root / "entry.rs")
            self.assertEqual(set(reached), {root / name for name in files})
            selected = repo_check.module_files(root / "entry.rs", "alias")
            self.assertEqual(set(selected), {root / "other/side.rs", root / "other/leaf.rs"})

    def test_only_cargo_inputs_and_the_source_inventory_authorize_target_reuse(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory).resolve()
            (root / "target").mkdir()
            (root / "src").mkdir()
            manifest = root / "Cargo.toml"
            manifest.write_text("[package]")
            entry = "src/lib.rs"
            (root / entry).write_text("mod main;")
            known = ["Cargo.toml", entry]
            package = {"id": "p", "name": "p", "manifest_path": str(manifest),
                       "dependencies": [{"name": "core"}], "targets": [{"src_path": str(root / entry), "kind": ["lib"]}]}
            metadata = {"workspace_members": ["p"], "packages": [package]}
            with patch.object(repo_check, "workspace_metadata", return_value=(metadata, None)) as cargo:
                def check(expected):
                    self.assertEqual(repo_check.source_targets(root, known), metadata)
                    self.assertEqual(cargo.call_count, expected)

                check(1)
                (root / entry).write_text("mod game;")
                check(1)
                (root / "src/main.rs").write_text("fn main() {}")
                known.append("src/main.rs")
                check(2)
                (root / known.pop()).unlink()
                check(3)
                before = manifest.stat()
                manifest.write_text("[profile]")
                os.utime(manifest, ns=(before.st_atime_ns, before.st_mtime_ns))
                check(4)
                (root / ".cargo").mkdir()
                (root / ".cargo/config.toml").write_text("[build]")
                check(5)
                with patch.dict(os.environ, {"CARGO_BUILD_TARGET": "test-target"}):
                    check(6)
                    check(6)
                    (root / "target/source-targets.json").write_text("truncated")
                    check(7)

    def test_targets_outside_the_inventory_force_cargo_to_recheck(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory).resolve()
            (root / "target").mkdir()
            package = {"id": "p", "name": "p", "manifest_path": str(root / "Cargo.toml"), "targets": []}
            metadata = {"workspace_members": ["p"], "packages": [package]}
            with patch.object(repo_check, "workspace_metadata", return_value=(metadata, None)) as cargo:
                for _ in range(2):
                    self.assertEqual(repo_check.source_targets(root, ["src/lib.rs"]), metadata)
                self.assertEqual(cargo.call_count, 2)

    def test_untracked_sources_and_deleted_parent_edges_share_the_changed_file_guard(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory).resolve()
            (root / "target").mkdir()
            package = root / "crates/thrum-game"
            source = package / "src"
            source.mkdir(parents=True)
            meta = {"workspace_members": ["game"], "packages": [{
                "id": "game", "name": "game", "manifest_path": str(package / "Cargo.toml"),
                "targets": [{"src_path": str(source / "lib.rs"), "kind": ["lib"]}]}]}
            only = ["crates/thrum-game/src/lib.rs"]

            def check():
                paths = repo_check.shape_rules.files_in(root)
                sources = repo_check.rust_imports.Sources(root)
                sites = list(repo_check.rust_imports.scan(root, paths, only, sources=sources))
                modules = repo_check.module_reader(root, meta, sources, paths, only)
                return sites, repo_check.check_source_modules(root, meta, modules, only)

            parent = source / "lib.rs"
            parent.write_text("#[cfg(test)] mod definition; mod host;")
            (source / "host.rs").write_text("pub struct H;")
            (source / "definition.rs").write_text("use crate::host::H;")
            self.assertEqual(check(), ([], []))
            parent.write_text("mod definition; mod host;")
            self.assertEqual(check(), ([("module-direction", "crates/thrum-game/src/definition.rs", 1)], []))
            parent.write_text("mod host;")
            self.assertIn("definition.rs: no Cargo target", " ".join(check()[1]))
            (source / "definition.rs").unlink()
            self.assertEqual(check(), ([], []))

    def test_shared_inventory_covers_untracked_licence_files_in_engine_packages(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory).resolve()
            (root / ".config").mkdir()
            (root / ".config/ported.toml").write_text("work = []")
            for folder in ("crates", "tools", "examples"):
                (root / folder).mkdir()
                (root / folder / "LICENSE-new").touch()
            errors = repo_check.ported.check(root, repo_check.shape_rules.files_in(root))
            self.assertEqual({e.split()[0] for e in errors}, {"crates/LICENSE-new", "tools/LICENSE-new"})

    def test_test_file_no_target_compiles_fails_and_names_where_to_declare_it(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory).resolve()
            tests = root / "crates" / "core" / "tests"
            (tests / "support").mkdir(parents=True)
            (tests / "lanes").mkdir()
            (tests / "fixtures").mkdir()
            it = tests / "it.rs"
            it.write_text("mod support;\nmod clock;\nmod nested {\n    mod deep;\n}\n")
            # A helper only a declared file reaches, and one only a helper's inline module reaches.
            (tests / "clock.rs").write_text("use crate::support;\nmod lanes {\n    mod lane;\n}\n#[test]\nfn ticks() {}\n")
            (tests / "clock").mkdir()
            (tests / "clock" / "lanes").mkdir()
            (tests / "clock" / "lanes" / "lane.rs").write_text("#[test]\nfn lane() {}\n")
            (tests / "support.rs").write_text("pub(crate) mod world;\n// mod commented_out;\n")
            (tests / "support" / "world.rs").write_text("pub(crate) fn world() {}\n")
            (tests / "nested").mkdir()
            (tests / "nested" / "deep.rs").write_text("#[test]\nfn deep() {}\n")
            # A bench whose files sit in `tests/` compiles them.
            (tests / "fixtures" / "bench.rs").write_text("fn main() {}\n")
            manifest = root / "crates" / "core" / "Cargo.toml"
            manifest.write_text("[package]\n")
            metadata = {"workspace_members": ["core"], "packages": [{
                "id": "core", "name": "core", "manifest_path": str(manifest), "targets": [
                    {"kind": ["lib"], "name": "core", "src_path": str(root / "crates/core/src/lib.rs")},
                    {"kind": ["test"], "name": "it", "src_path": str(it)},
                    {"kind": ["bench"], "name": "bench", "src_path": str(tests / "fixtures" / "bench.rs")}]}]}
            check = repo_check.check_test_files_compiled
            self.assertEqual(check(root, metadata), [])
            # A file left out of `it`, one only a comment names, and one in a folder nothing declares.
            (tests / "drift.rs").write_text("#[test]\nfn drifts() {}\n")
            (tests / "support" / "commented_out.rs").write_text("")
            (tests / "lanes" / "lane.rs").write_text("#[test]\nfn lane() {}\n")
            errors = check(root, metadata)
            self.assertEqual(len(errors), 3, errors)
            self.assertTrue(errors[0].startswith("crates/core/tests/drift.rs: no test target of core compiles this file"))
            self.assertIn("declare it as `mod drift;` in crates/core/tests/it.rs", errors[0])
            self.assertIn("as a [[test]] in crates/core/Cargo.toml", errors[0])
            self.assertTrue(errors[1].startswith("crates/core/tests/lanes/lane.rs: "))
            self.assertTrue(errors[2].startswith("crates/core/tests/support/commented_out.rs: "))
            # Declared in the package's `it` target, the file passes; so does one with a target of its own.
            it.write_text(it.read_text() + "mod drift;\n")
            (tests / "support" / "commented_out.rs").unlink()
            metadata["packages"][0]["targets"].append(
                {"kind": ["test"], "name": "lanes", "src_path": str(tests / "lanes" / "lane.rs")})
            self.assertEqual(check(root, metadata), [])

    def test_sibling_sources_share_path_resolution_in_one_inventory(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory).resolve()
            first, second = root / "a.rs", root / "b.rs"
            first.touch()
            second.touch()
            with patch.object(Path, "resolve", autospec=True, side_effect=Path.resolve) as walk:
                resolve = repo_check.source_resolver()
                self.assertEqual([resolve(p) for p in (first, second, first)], [first, second, first])
                if os.name == "nt":
                    self.assertEqual(walk.call_count, 2)
                else:
                    walk.assert_called_once_with(root)

    @unittest.skipIf(os.name == "nt", "creating symlinks may require privileges")
    def test_compiled_tests_follow_a_retargeted_file_alias(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory).resolve()
            tests = root / "tests"
            tests.mkdir()
            entry, other = root / "main.rs", root / "other.rs"
            entry.touch()
            other.touch()
            target = {"kind": ["test"], "src_path": str(entry)}
            metadata = {"workspace_members": ["p"], "packages": [{
                "id": "p", "name": "p", "manifest_path": str(root / "Cargo.toml"), "targets": [target]}]}
            alias = tests / "run.rs"
            alias.symlink_to(entry)
            check = repo_check.check_test_files_compiled
            self.assertEqual(check(root, metadata), [])
            alias.unlink()
            alias.symlink_to(other)
            self.assertIn("tests/run.rs: no test target", " ".join(check(root, metadata)))
            target["src_path"] = str(other)
            self.assertEqual(check(root, metadata), [])

    def test_feature_gated_test_must_be_covered_by_the_main_tier_list(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory).resolve()
            render, game = root / "crates" / "render", root / "examples" / "game"
            (render / "tests").mkdir(parents=True)
            (render / "src" / "tests").mkdir(parents=True)
            (game / "tests" / "stage").mkdir(parents=True)
            seam = render / "tests" / "seam.rs"
            seam.write_text("#![cfg(feature = \"counters\")]\n#[test]\nfn seam() {}\n")
            unit = render / "src" / "tests" / "device.rs"
            unit.write_text("#[cfg(all(test, feature = \"counters\"))]\nfn probe() {}\n")
            stage = game / "tests" / "stage" / "main.rs"
            stage.write_text("#[cfg(\n    feature = \"probe\",\n)]\nmod gated;\n")
            (game / "tests" / "stage" / "gated.rs").write_text("#[test]\nfn gated() {}\n")
            fault = game / "tests" / "fault.rs"
            fault.write_text("#[test]\nfn fault() {}\n")
            # Every test build has this helper, so its features gate no test.
            helper = render / "src" / "tests" / "helper.rs"
            helper.write_text("#[cfg(any(\n    all(feature = \"unlisted\", unix),\n    test\n))]\nfn helper() {}\n")
            plain = game / "tests" / "plain.rs"
            plain.write_text("#[test]\nfn plain() { assert!(cfg!(test)); }\n")
            on = game / "tests" / "on.rs"
            on.write_text("#[cfg(feature = \"always\")]\n#[test]\nfn on() {}\n")

            def target(name, path, required=()):
                return {"kind": ["test"], "name": name, "src_path": str(path), "required-features": list(required)}

            metadata = {"workspace_members": ["render", "game"], "packages": [
                {"id": "render", "name": "render", "manifest_path": str(render / "Cargo.toml"),
                 "features": {"counters": []}, "dependencies": [],
                 "targets": [{"kind": ["lib"], "name": "render", "src_path": str(render / "src" / "lib.rs")},
                             target("seam", seam)]},
                {"id": "game", "name": "game", "manifest_path": str(game / "Cargo.toml"),
                 "features": {"probe": [], "always": [], "default": ["always"]}, "dependencies": [
                     {"name": "render", "features": [], "optional": False, "target": None}],
                 "targets": [target("stage", stage), target("fault", fault, ["render/fault"]),
                             target("plain", plain), target("on", on)]}]}
            check = repo_check.check_feature_tests
            listed = ("render features=counters\n"
                      "game features=probe stage\n"
                      "game features=render/fault fault\n")
            self.assertEqual(check(root, metadata, listed), [])
            # A new gated file in a package listed whole is covered with no edit to the list.
            (render / "tests" / "zz_probe_gpu.rs").write_text("#[cfg(feature = \"counters\")]\n#[test]\nfn z() {}\n")
            metadata["packages"][0]["targets"].append(target("zz_probe_gpu", render / "tests" / "zz_probe_gpu.rs"))
            self.assertEqual(check(root, metadata, listed), [])
            # A new gated file in a package listed by binary names the file, the feature and the list.
            newer = game / "tests" / "newer.rs"
            newer.write_text("#[test]\n#[cfg(feature = \"probe\")]\nfn newer() {}\n")
            metadata["packages"][1]["targets"].append(target("newer", newer))
            errors = check(root, metadata, listed)
            self.assertEqual(len(errors), 1)
            self.assertIn("examples/game/tests/newer.rs:2", errors[0])
            self.assertIn("feature probe", errors[0])
            self.assertIn(".config/long-tests.txt", errors[0])
            self.assertEqual(check(root, metadata, listed.replace("probe stage", "probe stage newer")), [])
            # A required feature the list lacks fails; so does every gated file once its line goes.
            metadata["packages"][1]["targets"][2]["required-features"] = ["probe"]
            errors = check(root, metadata, listed.replace("probe stage", "probe stage newer"))
            self.assertEqual(len(errors), 1)
            self.assertIn("[[test]] plain: requires feature probe", errors[0])
            # Cargo builds a target only with all its required features, so one line must give them all.
            metadata["packages"][1]["targets"][2]["required-features"] = ["probe", "render/fault"]
            split = listed.replace("probe stage", "probe stage newer plain").replace("fault fault", "fault fault plain")
            self.assertEqual(len(check(root, metadata, split)), 1)
            self.assertEqual(check(root, metadata, split + "game features=probe,render/fault plain\n"), [])
            metadata["packages"][1]["targets"][2]["required-features"] = []
            bare = check(root, metadata, "")
            self.assertEqual(sorted(e.split(":")[0] for e in bare), sorted([
                "crates/render/src/tests/device.rs", "crates/render/tests/seam.rs",
                "crates/render/tests/zz_probe_gpu.rs", "examples/game/Cargo.toml [[test]] fault",
                "examples/game/tests/newer.rs", "examples/game/tests/stage/main.rs"]))
            # A library test module is covered only by a whole entry.
            self.assertTrue(any("src/tests/device.rs" in e
                                for e in check(root, metadata, "render features=counters seam zz_probe_gpu\n")))
            # The list's own lines are checked against the workspace.
            wrong = check(root, metadata, listed + "game features=nothing stage\nnone features=x\ngame features=probe gone\n")
            self.assertIn(".config/long-tests.txt:4: game has no feature nothing", wrong)
            self.assertIn(".config/long-tests.txt:5: no workspace package none", wrong)
            self.assertIn(".config/long-tests.txt:6: game has no test binary gone", wrong)

    def test_feature_gated_library_test_code_must_be_covered(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory).resolve()
            source = root / "examples" / "game" / "src"
            (source / "host").mkdir(parents=True)
            lib = source / "lib.rs"
            lib.write_text("mod host;\n#[cfg(test)]\nmod checks;\n#[cfg(feature = \"probe\")]\npub fn probe() {}\n")
            # Production code behind a feature, a brace in a string, and a gated test in the inline module.
            scene = source / "host" / "scene.rs"
            scene.write_text(
                "#[cfg(feature = \"probe\")]\npub fn live() { let _ = \"}\"; }\n"
                "#[cfg(test)]\nmod tests {\n    fn brace() -> &'static str { \"{\" }\n"
                "    #[cfg(all(feature = \"probe\", not(target_arch = \"wasm32\")))]\n    #[test]\n    fn gated() {}\n}\n"
                "#[cfg(feature = \"other\")]\npub fn after() {}\n")
            (source / "host.rs").write_text("pub mod scene;\n")
            checks = source / "checks.rs"
            checks.write_text("#[test]\nfn plain() {}\n")
            metadata = {"workspace_members": ["game"], "packages": [
                {"id": "game", "name": "game", "manifest_path": str(root / "examples" / "game" / "Cargo.toml"),
                 "features": {"probe": [], "other": [], "off": []}, "dependencies": [],
                 "targets": [{"kind": ["rlib", "cdylib"], "name": "game", "src_path": str(lib)}]}]}
            check = repo_check.check_feature_tests
            # Production cfgs (lib.rs, `live`, `after`) are not test code; the inline gated test is.
            errors = check(root, metadata, "")
            self.assertEqual(len(errors), 1)
            self.assertIn("examples/game/src/host/scene.rs:6", errors[0])
            self.assertIn("feature probe", errors[0])
            self.assertIn("`lib`", errors[0])
            self.assertEqual(check(root, metadata, "game features=probe lib\n"), [])
            self.assertEqual(check(root, metadata, "game features=probe\n"), [])
            # Another binary's line does not cover the library's tests.
            metadata["packages"][0]["targets"].append(
                {"kind": ["test"], "name": "other_bin", "src_path": str(root / "examples" / "game" / "tests" / "o.rs")})
            self.assertEqual(len(check(root, metadata, "game features=probe other_bin\n")), 1)
            # A `#[cfg(test)] mod checks;` file is test code whole, and so is a `#[test]` item's cfg.
            checks.write_text("#[cfg(feature = \"other\")]\n#[test]\nfn gated() {}\n")
            lib.write_text(lib.read_text() + "#[test]\n#[cfg(feature = \"off\")]\nfn top() {}\n")
            errors = check(root, metadata, "game features=probe lib\n")
            self.assertEqual(sorted(e.split(":")[0] for e in errors),
                             ["examples/game/src/checks.rs", "examples/game/src/lib.rs"])
            # A feature under `not(...)` only turns a test off, so it needs no line.
            checks.write_text("#[cfg(not(feature = \"other\"))]\n#[test]\nfn ungated() {}\n")
            lib.write_text(lib.read_text().replace("cfg(feature = \"off\")", "cfg(test)"))
            self.assertEqual(check(root, metadata, "game features=probe lib\n"), [])
            self.assertIn(".config/long-tests.txt:1: game has no test binary gone",
                          check(root, metadata, "game features=probe gone\n"))

    def test_shipping_runtime_closures_reject_target_specific_authoring_and_sqlite(self):
        mac = "aarch64-apple-darwin"
        ios = "aarch64-apple-ios"
        with patch.object(repo_check.subprocess, "run") as run:
            def cargo_tree(command, **_kwargs):
                package = command[command.index("--package") + 1]
                target = command[command.index("--target") + 1]
                self.assertEqual(command[command.index("--edges") + 1], "normal")
                packages = [package, *{
                    mac: ("thrum-cook", "hound", "lewton", "ogg", "rubato"),
                    ios: ("thrum-source", "rusqlite", "libsqlite3-sys"),
                }.get(target, ())]
                return repo_check.subprocess.CompletedProcess(
                    command, 0, stdout="".join(f"{name} v0.1.0\n" for name in packages)
                )

            run.side_effect = cargo_tree
            errors = repo_check.check_shipping_runtime_closures(Path("."), "1.99.1")
            self.assertEqual(run.call_count, len(repo_check.SHIPPING_RUNTIME_TARGETS))
        self.assertEqual(errors, [
            *(f"v1-game on {mac} includes authoring package: {name}"
              for name in ("hound", "lewton", "ogg", "rubato", "thrum-cook")),
            *(f"v1-game-ios on {ios} includes authoring package: {name}"
              for name in ("libsqlite3-sys", "rusqlite", "thrum-source")),
            *(f"{package} on {mac} includes authoring package: {name}"
              for package in ("thrum-starter", "skylark")
              for name in ("hound", "lewton", "ogg", "rubato", "thrum-cook")),
        ])

    def test_sdk_headless_closure_uses_only_skylarks_normal_dependencies_without_defaults(self):
        with patch.object(repo_check.subprocess, "run") as run:
            run.return_value = repo_check.subprocess.CompletedProcess(
                [], 0, stdout="skylark v0.1.0\nthrum v0.1.0\nthrum-sim2d v0.1.0\n"
            )
            check = repo_check.check_sdk_headless_closure
            self.assertEqual(check(Path("."), "stable"), [])
            command = run.call_args.args[0]
            self.assertEqual(command[command.index("--package") + 1], "skylark")
            self.assertEqual(command[command.index("--target") + 1], "all")
            self.assertEqual(command[command.index("--edges") + 1], "normal")
            self.assertIn("--no-default-features", command)

            run.return_value.stdout += "thrum-app v0.1.0\nthrum-network v0.1.0\nwgpu v30.0.1\n"
            self.assertEqual(check(Path("."), "stable"), [
                f"skylark with default features off includes headless-forbidden package: {name}"
                for name in ("thrum-app", "thrum-network", "wgpu")
            ])

    def test_unused_direct_dependency_requires_a_source_use_or_reasoned_macro_record(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory).resolve()
            package_dir = root / "tests" / "v1-game"
            (package_dir / "src").mkdir(parents=True)
            manifest = package_dir / "Cargo.toml"
            manifest.write_text("[package]\nname='v1-game'\n")
            source = package_dir / "src" / "lib.rs"
            source.write_text("pub fn game() {}\n")
            metadata = {"workspace_members": ["game"], "packages": [{
                "id": "game", "name": "v1-game", "manifest_path": str(manifest),
                "dependencies": [{"name": "generated-runtime", "rename": None}],
            }]}
            policy = {"packages": {"v1-game": {}}}
            self.assertEqual(repo_check.check_unused_direct_dependencies(metadata, policy),
                             ["unused direct dependency: v1-game -> generated_runtime"])
            source.write_text("use generated_runtime::Bridge;\n")
            self.assertEqual(repo_check.check_unused_direct_dependencies(metadata, policy), [])
            source.write_text("pub fn game() {}\n")
            policy["packages"]["v1-game"]["implicit_dependencies"] = {
                "generated-runtime": "generated by the export macro"
            }
            self.assertEqual(repo_check.check_unused_direct_dependencies(metadata, policy), [])
            policy["packages"]["v1-game"]["implicit_dependencies"]["generated-runtime"] = ""
            self.assertIn("invalid implicit dependency record: v1-game -> generated-runtime",
                          repo_check.check_unused_direct_dependencies(metadata, policy))

    def test_dependency_use_is_a_package_path_even_after_a_rename_or_file_move(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "target").mkdir()
            folder = root / "crates/app"
            source = folder / "src/lib.rs"
            source.parent.mkdir(parents=True)
            nested = folder / "aux/src/lib.rs"
            nested.parent.mkdir(parents=True)
            for item in (source, nested):
                (item.parents[1] / "Cargo.toml").write_text("[package]\n")
            nested.write_text("pub use kit::Start;\n")
            package = {
                "id": "app", "name": "app", "manifest_path": str(folder / "Cargo.toml"),
                "dependencies": [{"name": "tools", "rename": "kit"}],
                "targets": [{"src_path": str(source)}],
            }
            metadata = {"workspace_members": ["app"], "packages": [package]}
            policy = {"packages": {"app": {}}}

            def check(only=None):
                return repo_check.check_unused_direct_dependencies(metadata, policy, root=root, only=only)

            missing = ["unused direct dependency: app -> kit"]
            for text in ("use kit as engine;", "pub use kit;", "extern crate kit as engine;",
                         "pub use {kit as engine};", "pub use ::kit::Start;"):
                source.write_text(text)
                self.assertEqual(check(), [], text)
            for text in ("// kit::Start", 'const WHY: &str = r#"kit::Start"#;',
                         "/* nested /* old */ kit::Start */", "use crate::{kit::Start};",
                         "use parent::kit::Start;"):
                source.write_text(text)
                self.assertEqual(check(), missing, text)
            source.write_text("use kit::Start;")
            self.assertEqual(check(), [])
            source.unlink()
            self.assertEqual(check(["crates/app/src/lib.rs"]), missing)
            self.assertEqual(check(["crates/elsewhere/src/lib.rs"]), [])
            policy["packages"]["app"]["implicit_dependencies"] = {"kit": "emitted by a derive"}
            self.assertEqual(check(), [])
            del policy["packages"]["app"]
            self.assertIn("register the package", check()[0])

    def test_imports_survive_only_unchanged_sources_and_current_package_membership(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "target").mkdir()
            folder = root / "src/sub"
            folder.mkdir(parents=True)
            file = folder / "use.rs"
            file.write_text("use first::T; use second::S;")
            dependency = {"name": "first"}
            metadata = {"workspace_members": ["app"], "packages": [{
                "id": "app", "name": "app", "manifest_path": str(root / "Cargo.toml"),
                "dependencies": [dependency],
            }]}

            def check():
                return repo_check.check_unused_direct_dependencies(metadata, {"packages": {"app": {}}}, root=root)

            self.assertEqual(check(), [])
            with patch.object(cargo_sources, "roots", side_effect=AssertionError("unchanged source rescanned")):
                dependency["rename"] = "second"
                self.assertEqual(check(), [])
                (folder / "Cargo.toml").write_text("[package]")
                self.assertEqual(check(), ["unused direct dependency: app -> second"])
            (folder / "Cargo.toml").unlink()
            self.assertEqual(check(), [])
            path = root / "target/cargo-sources.json"
            original = path.read_bytes()
            self.assertIn(b"second", original)
            path.write_bytes(original.replace(b"second", b"hidden"))
            self.assertEqual(check(), [])
            self.assertEqual(path.read_bytes(), original)

    def test_dependency_hints_only_choose_which_current_file_to_read_first(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "target").mkdir()
            one = root / "src/one.rs"
            one.parent.mkdir()
            two = root / "src/two.rs"
            metadata = {"workspace_members": ["app"], "packages": [{
                "id": "app", "name": "app", "manifest_path": str(root / "Cargo.toml"),
                "dependencies": [{"name": "engine"}],
            }]}

            def check(snapshot=None):
                return repo_check.check_unused_direct_dependencies(
                    metadata, {"packages": {"app": {}}}, root=root, snapshot=snapshot)

            one.write_text("  engine::play();\n")
            self.assertEqual(check(), [])
            stamp = one.stat()
            snapshot = repo_check.rust_imports.Sources(root)
            snapshot.get("src/one.rs")
            one.write_text("//engine::play();\n")
            os.utime(one, ns=(stamp.st_atime_ns, stamp.st_mtime_ns))
            self.assertEqual(check(snapshot), [])
            self.assertEqual(check(), ["unused direct dependency: app -> engine"])
            two.write_text("use engine::play;\n")
            self.assertEqual(check(), [])
            (root / "target/cargo-sources.json").write_text("truncated")
            self.assertEqual(check(), [])

    def test_external_dependency_requires_exact_version_and_review_record(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory).resolve()
            manifest = root / "crates" / "core" / "Cargo.toml"
            manifest.parent.mkdir(parents=True)
            manifest.write_text('[package]\nversion.workspace=true\nedition.workspace=true\nrust-version.workspace=true\npublish.workspace=true\n[lints]\nworkspace=true\n')
            dependency = {"name": "hecs", "path": None,
                          "source": "registry+https://github.com/rust-lang/crates.io-index",
                          "req": "^0.11.2", "kind": None, "target": None}
            metadata = {"workspace_members": ["core"], "packages": [
                {"id": "core", "name": "core", "manifest_path": str(manifest),
                 "dependencies": [dependency]}]}
            policy = {"packages": {"core": {"manifest": "crates/core/Cargo.toml",
                                            "allowed_workspace_dependencies": []}},
                      "external_dependencies": {}}
            self.assertIn("unregistered external dependency: core -> hecs",
                          repo_check.check_packages(root, metadata, policy))
            policy["external_dependencies"]["hecs"] = {
                "requirement": "=0.11.2", "license": "MIT OR Apache-2.0",
                "purpose": "private component storage", "target_cost": "review Wasm and native builds"}
            self.assertIn("external dependency must use declared exact version: hecs",
                          repo_check.check_packages(root, metadata, policy))
            dependency["req"] = "=0.11.2"
            self.assertEqual(repo_check.check_packages(root, metadata, policy), [])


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


if __name__ == "__main__":
    unittest.main()
