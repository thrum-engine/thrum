"""Violating and corrected fixtures for every shape rule."""
import contextlib
from functools import cached_property, lru_cache
import io
import json
import os
from pathlib import Path
import tempfile
import subprocess
import unittest
from unittest.mock import patch

from shape_fixtures import FixtureHistory, fixtures
import shape_matchers
import shape_rules as shapes


def setUpModule():
    unittest.enterModuleContext(fixtures())


class Parser(unittest.TestCase):
    def test_parser_version_changes_when_a_child_changes(self):
        syntax = shapes.rust_imports
        with tempfile.TemporaryDirectory() as directory:
            parser = Path(directory) / "shape_syntax.rs"
            parser.write_text("mod declarations;")
            parser.with_suffix("").mkdir()
            child = parser.with_suffix("") / "declarations.rs"
            child.write_text("struct Original;")
            with unittest.mock.patch.object(syntax, "PARSER", parser):
                with syntax.parser_session():
                    version = syntax.parser_version()
                child.write_text("struct Changed;")
                with syntax.parser_session():
                    self.assertNotEqual(version, syntax.parser_version())

    def test_only_a_fixed_parser_session_reuses_its_child_list(self):
        syntax = shapes.rust_imports
        with tempfile.TemporaryDirectory() as directory:
            parser = Path(directory) / "shape_syntax.rs"
            parser.write_text("mod facts;")
            folder = parser.with_suffix("")
            folder.mkdir()
            policy = Path(directory) / "rules.py"
            policy.write_text("version = 1")
            walked = []
            rglob = Path.rglob

            def walk(root, *args, **kwargs):
                if root == folder:
                    walked.append(root)
                return rglob(root, *args, **kwargs)

            with patch.object(syntax, "PARSER", parser), patch.object(Path, "rglob", walk):
                with syntax.parser_session():
                    original = syntax.parser_version()
                    self.assertNotEqual(original, syntax.parser_version(policy))
                    self.assertEqual(original, syntax.parser_version())
                    self.assertEqual(len(walked), 1)
                child = folder / "facts" / "types.rs"
                child.parent.mkdir()
                child.write_text("struct Added;")
                with syntax.parser_session():
                    added = syntax.parser_version()
                    self.assertNotEqual(added, original)
                with patch.object(syntax, "_session", syntax.ContextVar("batch", default=None)):
                    self.assertEqual(syntax.parser_version(), added)
                    child.unlink()
                    self.assertEqual(syntax.parser_version(), original)

    def test_stream_keeps_source_boundaries_and_returns_fresh_records(self):
        syntax = shapes.rust_imports
        version = syntax.parser_version()
        sources = [b"mod first;\n\nmod second;\n", b"fn {"]
        first, error = syntax.parse(sources, version)
        self.assertEqual(len(first["files"]), 2)
        self.assertIn("error", error)
        first["files"].clear()
        again, = syntax.parse(sources[:1], version)
        self.assertEqual(len(again["files"]), 2)

    def test_stream_rebuilds_once_then_fails_on_a_stale_or_malformed_parser(self):
        syntax = shapes.rust_imports

        def stream(*args, **kwargs):
            process = unittest.mock.MagicMock()
            process.stdout = io.BytesIO(response)
            process.stdin = io.BytesIO()
            return process

        response = b"stale\n"
        with syntax.parser_session(), patch.object(Path, "is_file", return_value=True), \
                patch.object(subprocess, "Popen", stream), patch.object(subprocess, "run") as build:
            with self.assertRaisesRegex(RuntimeError, "matching Rust syntax parser"):
                syntax.parse([b"mod a;"], "current")
            build.assert_called_once()
            for data, why in [(b"", "unreadable"), (b"{", "unreadable"), (b"{}", "malformed")]:
                response = b"current\n" + data
                with syntax.parser_session(), self.assertRaisesRegex(ValueError, why):
                    syntax.parse([b"mod b;"], "current")

    def test_batch_refuses_a_truncated_response(self):
        syntax = shapes.rust_imports
        reply = subprocess.CompletedProcess([], 0, stdout=b'current\n{"files":[],"scopes":[]}\n')
        with patch.object(Path, "is_file", return_value=True), patch.object(subprocess, "run", return_value=reply), \
                patch.object(syntax, "_session", syntax.ContextVar("batch", default=None)):
            with self.assertRaisesRegex(ValueError, "number of Rust syntax replies"):
                syntax.parse([b"", b""], "current")


from shape_rules_test_base import ShapeFixtureCase, SnippetSources, snippet_cache, source_bytes
from test_shape_rules_more import FixtureMore  # noqa: F401 -- keep full suite under unittest


class Fixture(ShapeFixtureCase):
    def test_only_checks_the_captured_baseline_and_refreshes_on_the_next_run(self):
        path = "crates/engine/src/lib.rs"
        self.write(shapes.BASELINE, "{}")
        snapshot = shapes.rust_imports.Sources(self.root)
        snapshot.get(shapes.BASELINE)
        self.write(shapes.BASELINE, self.empty)
        mismatch = f"{shapes.BASELINE}: rule registry/schema mismatch"
        self.assertIn(mismatch, "\n".join(shapes.check_files(self.root, [path], sources=snapshot)))
        self.assertEqual(shapes.check_files(self.root, [path]), [])
        self.write(shapes.BASELINE, "{}")
        self.assertIn(mismatch, "\n".join(shapes.check_files(self.root, [path])))

    def test_lint_controls_each_own_their_reason(self):
        self.snippets()
        for root in ("thrum-game", "thrum-network"):
            path = f"crates/{root}/src/lib.rs"
            self.write(f"crates/{root}/Cargo.toml", f'[package]\nname = "{root}"\nversion = "1.0.0"\n')
            for expected, attribute in [
                (0, '#[expect(dead_code, reason = r#"only on [this] platform"#)]'),
                (0, '#[cfg_attr(all(), expect(a, reason="x, )"), expect(b, reason="other"))]'),
                (0, '#[doc = "allow(a)"] // #[allow(b)]'),
                (0, '#[cfg_attr(test, some_macro(ready, allow(hidden)))]'),
                (1, '#[r#allow(dead_code)]'),
                (1, '#![r#expect(dead_code)]'),
                (1, '#[expect(dead_code, reason="  ")]'),
                (1, '#[cfg_attr(all(), expect(a), expect(b, reason="other"))]'),
                (1, '#[cfg_attr(all(), expect(a, reason="only here"), allow(b))]'),
                (1, '#[cfg_attr(all(), cfg_attr(test, expect(a, reason="only here")), expect(b))]'),
                (2, '#[cfg_attr(all(), allow(a), allow(b))]'),
            ]:
                with self.subTest(root=root, attribute=attribute):
                    self.write(path, attribute + "\nfn observe() {}\n")
                    # The quick path reports a given line once. The inventory counts each attribute.
                    self.assertEqual(bool(self.found("lint-suppression", path)), bool(expected))
                    counts, _ = self.inventory(known=[path, f"crates/{root}/Cargo.toml"])
                    self.assertEqual(counts["rules"]["lint-suppression"]["files"].get(path, 0), expected)

    def test_device_rows_and_builds_describe_the_captured_test_sources(self):
        target = "crates/engine/tests/it.rs"
        inventory = shapes.device_tests.INVENTORY
        builds = shape_matchers.LONG_TESTS
        self.write(target, "#[test]\nfn publication() {}")
        self.write(inventory, "engine::it\tpublication\tfeature:engine:trace\n")
        self.write(builds, "engine features=trace it\n")
        sources = shapes.rust_imports.Sources(self.root)
        for file in (target, inventory, builds):
            sources.get(file)
        self.write(inventory, "engine::it\tretired\tfeature:engine:trace\n")
        self.write(builds, "")
        self.assertEqual(shapes.inventory(self.root, sources=sources)[1]["refused"], [])
        fresh = "\n".join(why for _, _, _, why in self.sites("refused"))
        self.assertIn("retired is no longer a test", fresh)
        self.assertIn("no build is named feature:engine:trace", fresh)

    def test_device_rows_name_tests_that_exist_in_builds_that_exist(self):
        self.snippets()
        self.write("crates/engine/tests/it.rs", """#[test]
fn publication() { open_device(); }
#[cfg_attr(feature = "trace", test)]
fn measure() { open_device(); }
#[test]
#[ignore = "long: drift"]
fn soak() { open_device(); }
pub fn open_device() {}
""")
        self.write(".config/long-tests.txt", "engine features=trace it\nengine it release\n")
        good = "engine::it\tpublication\tworkspace, feature:engine:trace\nengine::it\tmeasure\tfeature:engine:trace\n"
        good += "engine::it\tsoak\tignored:workspace, long:engine:it:release\n"
        self.write(shapes.device_tests.INVENTORY, good)
        self.assertEqual(self.sites("refused"), [])
        for row, why in (("engine::it\topen_device\tworkspace", "is no longer a test: run"),
                         ("engine::pool_gpu\tpublication\tworkspace", "engine::pool_gpu is no longer a test target: run"),
                         ("engine::it\tpublication\tworkspace", "is listed twice"),
                         ("engine\tpublication\tignored:workspace", "disagrees with the test, which is not ignored"),
                         ("engine\tsoak\tworkspace", "disagrees with the test, which is ignored"),
                         ("engine\tmeasure\tfeature:engine:gone", "no build is named feature:engine:gone"),
                         ("engine::it\tparse\tcpu\tworkspace\ttests/it.rs", "a CPU test needs no row")):
            with self.subTest(row=row):
                self.write(shapes.device_tests.INVENTORY, good + row + "\n")
                refused = self.sites("refused")
                self.assertEqual([(path, line) for path, line, *_ in refused], [(shapes.device_tests.INVENTORY, 4)])
                self.assertIn(why, refused[0][3])

    def test_a_script_neither_wakes_the_display_nor_holds_it_awake(self):
        self.snippets()
        self.pair("display-wake", 'run(["/usr/bin/caffeinate", "-u", "-t", "3"])\n', 'run(["node", "page.mjs"])\n',
                  "scripts/drive.py")
        self.pair("display-wake", '/usr/bin/caffeinate -d sh page.sh\n', '# No caffeinate -d here.\nsh page.sh\n',
                  "scripts/drive.sh")
        self.write(shapes.LEASES, 'run(["/usr/bin/caffeinate", "-d"])\n')
        self.assertEqual(self.found("display-wake", shapes.LEASES), [])

    def test_shared_shader_records_have_one_declaration(self):
        self.snippets()
        for name in ("ViewRecord", "ViewAuxRecord", "MaterialRecord", "WeatherFrame", "EnvironmentLight", "InstanceRecord", "Falling"):
            declaration = f"struct {name} {{ sample: vec4f }}"
            self.pair("shader-record", declaration, "// " + declaration, "crates/engine/src/shade.wgsl")
            self.pair("shader-record", f'const BAD: &str = r#"{declaration}"#;', "struct ViewRecord { data: u32 }")
        owner = "crates/thrum-render/src/records/view.wgsl"
        self.write(owner, "struct ViewRecord { view_proj: mat4x4f }")
        self.assertEqual(self.sites("shader-record"), [])
        self.write(owner, "struct ViewAuxRecord { a: vec4f }")
        self.assertEqual(self.sites("shader-record"), [(owner, 1)])

    def test_a_shader_brackets_a_shift_beside_another_operator(self):
        self.snippets()
        path = "crates/engine/src/probe.wgsl"
        self.pair("shader-brackets", "let a = kind | steps.x << 2u;\n", "let a = kind | (steps.x << 2u); // b | c << 2u\n", path)
        self.pair("shader-brackets", "let a = f(b + c << 2u);\n", "let a = f((b + c) << 2u, d[(e >> 1u) & 1u] | g);\n", path)
        self.pair("shader-brackets", "let a = b & c | d;\n", "let a = b < 1u && (c & 1u) == 0u && d * e + f > 2u;\n", path)
        self.pair("shader-brackets", "let a = b<<c + d;\n", "let a = -b<<2u == c>>d;\n", path)
        self.pair("shader-brackets", "if b & c == 0u { return; }\n", "a |= b + c; a <<= 1e-3 * f(&b, -c);\n", path)
        self.pair("shader-brackets", "if a || b > 0.0 && c {\n", "if a || (b > 0.0 && c) || d { x = e && f; }\n", path)
        self.pair("shader-brackets", "let a = b < c | d;\n", "fn f(a: ptr<function, vec3<u32>>) -> u32 { return (*a).x & 1u; }\n", path)

    def test_a_deleted_test_file_names_its_rows_in_a_quick_run(self):
        self.write("crates/engine/tests/pool_gpu.rs", "#[test]\nfn draws() {}\n")
        self.write("crates/engine/tests/it.rs", "#[test]\nfn draws() {}\n")
        self.write(shapes.device_tests.INVENTORY, "engine::pool_gpu\tdraws\tworkspace\n")
        moved = "crates/engine/tests/pool_gpu.rs"
        self.assertEqual(self.found("device-tests", moved), [])
        (self.root / moved).unlink()
        self.assertIn(f"{shapes.device_tests.INVENTORY}:1: device-tests: engine::pool_gpu draws: engine::pool_gpu is no longer",
                      "\n".join(self.found("device-tests", moved)))
        self.assertEqual(self.found("device-tests", "docs/words.md"), [])

    def test_device_cache_rechecks_current_files_names_and_target_ownership(self):
        (self.root / "target").mkdir()
        path = "crates/engine/tests/it.rs"
        row = shapes.device_tests.INVENTORY
        self.write(row, "engine::it\tdraws\tworkspace\n")
        self.write(path, "#[test] fn draws() {}")
        self.assertFalse(self.found("device-tests", path))
        with patch.object(shapes.device_tests, "test_functions", side_effect=AssertionError):
            self.assertFalse(self.found("device-tests", path))
            self.write(row, "engine::it\tother\tworkspace\n")
            self.assertTrue(self.found("device-tests", row))
        self.write(path, "#[test] fn other() {}")
        self.assertFalse(self.found("device-tests", path))
        (self.root / path).unlink()
        self.assertTrue(self.found("device-tests", path))
        nested = "crates/engine/nested/"
        self.write(nested + "Cargo.toml", '[package]\nname = "nested"\n')
        self.write(nested + "tests/it.rs", "#[test] fn other() {}")
        self.write(path, "")
        self.assertTrue(self.found("device-tests", row))
        self.assertTrue(self.found("device-tests", path))

    def test_the_command_a_failing_test_prints_adds_its_row(self):
        before = "engine::it\tparse\tworkspace\n"
        row = ["engine::it", "gpu::draws", "feature:engine:trace,other/trace"]
        after = shapes.device_tests.added(before, row)
        self.assertEqual([line for line in after.splitlines() if not line.startswith("#")],
                         ["\t".join(row), "engine::it\tparse\tworkspace"])
        self.assertEqual(shapes.device_tests.added(after, row), after)
        for wrong in (row[:2], [*row[:2], ""], ["engine::it", "gpu draws", "workspace"]):
            with self.assertRaises(ValueError):
                shapes.device_tests.added(before, wrong)

    def test_tidy_drops_the_rows_of_cpu_tests(self):
        older = ("engine::it\tparse\tcpu\tworkspace\tcrates/engine/tests/it.rs\n"
                 "engine::it\tpublication\tdevice\tworkspace\tcrates/engine/tests/it.rs\n"
                 "engine::it\tcapture\tdevice\ttarget:script/cost.py\tcrates/engine/tests/it.rs\n"
                 "engine\topen\tworkspace\n"
                 "engine::it\tpublication\tfeature:engine:trace\n")
        rows = [line for line in shapes.device_tests.tidied(older).splitlines() if not line.startswith("#")]
        self.assertEqual(rows, ["engine\topen\tworkspace", "engine::it\tpublication\tworkspace, feature:engine:trace"])

    def test_a_device_row_follows_its_tests_mark(self):
        builds = {"workspace", "feature:engine:trace", "long:engine:it:release"}
        both = ["workspace", "ignored:workspace", "ignored:feature:engine:trace", "long:engine:it:release", "gone"]
        now = lambda marks: shapes.device_tests.agreeing(both, marks, builds)
        self.assertEqual(now({False}), ["workspace", "feature:engine:trace"])
        self.assertEqual(now({True}), ["ignored:workspace", "ignored:feature:engine:trace", "long:engine:it:release"])

    def test_string_errors(self):
        self.snippets()
        self.pair("string-errors", "pub async fn load() -> Result<\n Vec<(u8, u8)>, String\n> { todo!() }",
                  "pub async fn load() -> Result<Vec<(u8, u8)>, LoadError> { todo!() }")
        self.pair("string-errors", "pub fn load() -> Result<(u8, fn() -> u8), String,> { todo!() }",
                  "pub fn load() -> Result<(u8, fn() -> u8), LoadError,> { todo!() }")
        self.pair("string-errors", "pub fn load(x: [u8; 4]) -> Result<[u8; 4], String> { todo!() }",
                  "pub fn load(x: [u8; 4]) -> Result<[u8; 4], LoadError> { todo!() }")
        self.pair("string-errors", "pub fn load() -> Result<Array<{1 > 0}>, String> { todo!() }",
                  "pub fn load() -> Result<Array<{1 > 0}>, LoadError> { todo!() }")
        self.pair("string-errors", "pub fn load() -> ::std::result::Result<(), ::std::string::String> { todo!() }",
                  "pub fn load() -> ::std::result::Result<(), LoadError> { todo!() }")
        self.pair("string-errors", "extern crate alloc; pub fn load() -> ::core::result::Result<(), alloc::string::String> { todo!() }",
                  "extern crate alloc; pub fn load() -> ::core::result::Result<(), LoadError> { todo!() }")
        self.write("crates/engine/src/lib.rs", 'pub(crate) fn local() -> Result<(), String> { todo!() }\n// pub fn fake() -> Result<(), String> {}\nconst DOC: &str = r#"pub fn fake() -> Result<(), String> {}"#;')
        self.assertEqual(self.sites("string-errors"), [])
        self.write("crates/engine/src/lib.rs", 'pub fn local<F>(f: F) where F: Fn() -> Result<(), String> { f(); }')
        self.assertEqual(self.sites("string-errors"), [])
        self.write("crates/engine/src/lib.rs", 'pub fn run(game: impl FnOnce() -> Result<(), String>) { game(); }')
        self.assertEqual(self.sites("string-errors"), [])

    def test_string_errors_on_public_traits(self):
        self.snippets()
        self.pair("string-errors", "pub trait Scene { fn frame(&self) -> Result<(), String>; }",
                  "pub trait Scene { fn frame(&self) -> Result<(), FrameError>; }")
        self.pair("string-errors",
                  "pub trait Scene<P> { fn frame(&self, page: P) -> Result<(), String> { todo!() } }",
                  "pub trait Scene<P> { fn frame(&self, page: P) -> Result<(), FrameError> { todo!() } }")
        self.write("crates/engine/src/lib.rs", """
            pub(crate) trait Private { fn frame() -> Result<(), String>; }
            pub trait Scene { fn frame() { fn helper() -> Result<(), String> { todo!() } } }
        """)
        self.assertEqual(self.sites("string-errors"), [])

    def test_include_reach_and_path_attribute(self):
        self.snippets()
        for macro in ("include", "include_str", "include_bytes"):
            with self.subTest(macro=macro):
                self.pair("package-reach", f'const X: &str = {macro}!("../../other/private.rs");',
                          f'const X: &str = {macro}!("local.rs");')
        self.pair("package-reach", '#[path = "../../other/private.rs"] mod other;', 'mod other;')
        self.pair("path-attribute", '#[path = "local.rs"] mod local;', 'mod local;')
        self.pair("path-attribute", '#[path = r#"local.rs"#] mod local;', 'mod local;')
        self.pair("package-reach", '#[path = r#"../../other/private.rs"#] mod other;', 'mod other;')
        self.pair("path-attribute", 'mod support { include!("local.rs"); }', 'mod support;',
                  "crates/engine/tests/render.rs")

    def test_a_game_outside_reaches_the_engine_and_nothing_else_of_this_checkout(self):
        engine = Path(__file__).resolve().parents[1]
        manifest = f'[package]\nname = "arena"\nversion = "0.1.0"\n[dependencies]\nthrum-engine = {{ path = "{engine}/crates/thrum-game" }}\n'
        self.write("arena/Cargo.toml", manifest)
        game = self.root / "arena"
        self.assertEqual(shapes.external_boundary(game, engine), [])
        for name, folder in (("crowd-2d", engine / "tests/crowd-2d"), ("outside", self.root / "outside")):
            self.write("arena/Cargo.toml", f'{manifest}{name} = {{ path = "{folder}" }}\n')
            error, = shapes.external_boundary(game, engine)
            self.assertIn("package-reach", error)
            self.assertIn(name, error)

    def test_game_names(self):
        self.snippets()
        self.write('.config/architecture.toml', '''
[boundaries]
game_manifest = "examples/example-game/Cargo.toml"
''')
        self.write('examples/example-game/Cargo.toml', '''
[package]
name = "example-game"
[lib]
name = "game_api"
''')
        self.write('examples/example-game/src/controls.rs', '''
model.slider("garden.water", "Water", 0.0..=1.0);
model.text("garden.label", "Label", "");
// model.toggle("garden.unused", "Unused", false);
''')
        for name in ("example-game", "game_api", '"garden.water"', "`garden.label`"):
            with self.subTest(name=name):
                self.pair("game-names", f'// {name}\n',
                          '// other_game_api, "garden.water_level", "garden.unused"\ngarden.water = 1.0;\n')

    def test_manifest_reach_all_kinds(self):
        self.snippets()
        for table in ("dependencies", "dev-dependencies", "build-dependencies", 'target.\'cfg(unix)\'.dev-dependencies'):
            self.write("crates/engine/Cargo.toml", '[package]\nname="engine"\n[' + table + ']\nrenamed = { package="game", path="../../examples/game" }\n')
            self.assertTrue(self.sites("package-reach"), table)
            self.write("crates/engine/Cargo.toml", '[package]\nname="engine"\n[' + table + ']\nrenamed = { package="fixture", path="../fixture" }\n')
            self.assertEqual(self.sites("package-reach"), [])
        self.write("Cargo.toml", '[workspace.dependencies]\ngame={path="examples/game"}\n')
        self.write("crates/engine/Cargo.toml", '[package]\nname="engine"\n[dev-dependencies]\ngame.workspace=true\n')
        self.assertTrue(self.sites("package-reach"))

    def test_library_env(self):
        self.snippets()
        for call in ("var", "var_os", "vars"):
            argument = '"SETTING"' if call != "vars" else ''
            self.pair("library-env", f'fn settings() {{ std :: env :: {call}({argument}); }}',
                      'fn settings(value: Settings) {}')
        bad = 'fn settings() { std::env::var("SETTING"); }'
        self.pair("library-env", 'fn settings() { std::env::var::<&str>("SETTING"); }',
                  'fn settings(value: Settings) {}')
        for role, exempt in (("support", True), ("fixtures", False), ("other", False)):
            self.write(".config/architecture.toml", f'[packages.engine]\nmanifest="crates/engine/Cargo.toml"\ntest_role="{role}"\n')
            self.write("crates/engine/src/lib.rs", bad)
            self.assertEqual(not self.sites("library-env"), exempt)
        self.write("crates/engine/src/lib.rs", '#[cfg(test)] mod tests { fn config() { std::env::var("TEST"); } }')
        self.assertEqual(self.sites("library-env"), [])
        self.write("crates/engine/src/bin/cli.rs", bad)
        self.assertEqual(self.sites("library-env"), [])
        self.write("crates/engine/tests/config.rs", bad)
        self.assertEqual(self.sites("library-env"), [])
        self.write("crates/engine/build.rs", bad)
        self.assertEqual(self.sites("library-env"), [])

    def test_test_crate_edges(self):
        self.snippets()
        self.write(".config/architecture.toml", '''
[boundaries]
proving_ground="ground"
[packages.support]
manifest="crates/support/Cargo.toml"
test_role="support"
[packages.fixtures]
manifest="crates/fixtures/Cargo.toml"
test_role="fixtures"
''')
        for consumer in ("engine", "ground", "game"):
            for kind in ("dependencies", "dev-dependencies", "build-dependencies"):
                for name in ("support", "fixtures"):
                    for inherited in (False, True):
                        for target in (False, True):
                            with self.subTest(consumer=consumer, kind=kind, name=name, inherited=inherited, target=target):
                                self.write("Cargo.toml", f'[workspace.dependencies]\nrenamed={{package="{name}",path="crates/{name}"}}\n')
                                table = f"target.'cfg(unix)'.{kind}" if target else kind
                                dep = '{workspace=true}' if inherited else f'{{package="{name}",path="../{name}"}}'
                                self.write("crates/engine/Cargo.toml", f'[package]\nname="{consumer}"\n[{table}]\nrenamed={dep}\n')
                                allowed = kind == "dev-dependencies" or (name == "fixtures" and kind == "dependencies" and consumer == "ground")
                                self.assertEqual(bool(self.sites("test-crate-edges")), not allowed)

    def test_device_request(self):
        self.snippets()
        for call in ("request_adapter", "request_device"):
            self.pair("device-request", f'fn device() {{ instance . {call}(&options); }}',
                      'fn device() { recipe::request(profile); }')
            self.pair("device-request", f'fn device() {{ wgpu::Instance::{call}(&instance, &options); }}',
                      'fn device() { recipe::request(profile); }')
        self.write("crates/thrum-render/src/capabilities/recipe.rs", 'fn device() { instance.request_device(&options); }')
        self.assertEqual(self.sites("device-request"), [])

    def test_library_and_test_modules_use_the_parser_snapshot(self):
        manifest = "crates/engine/Cargo.toml"
        parent = "crates/engine/src/lib.rs"
        child = "crates/engine/src/watch.rs"
        self.write(manifest, '[package]\nname = "engine"\nversion = "1.0.0"\n')
        self.write(parent, '#[cfg(target_os = "macos")]\nmod watch;\nfn setting() { std::env::var("A"); }\n')
        self.write(child, "#[test] fn cpu() {}\n")
        source = shapes.rust_imports.Sources(self.root)
        paths = shapes.files_in(self.root)
        for path in paths:
            source.get(path)
        self.write(child, "fn help() {}\n")
        for only in (None, [parent]):
            with self.subTest(only=only):
                saved = shapes.inventory(self.root, only, paths, source)[1]
                self.assertEqual(saved["whole-file-gpu-gate"], [(parent, 1)])
                fresh = self.inventory(only)[1]
                self.assertEqual(fresh["whole-file-gpu-gate"], [])
                self.assertEqual(fresh["library-env"], [(parent, 3)])
        (self.root / parent).unlink()
        for only in (None, [parent]):
            with self.subTest(only=only):
                saved = shapes.inventory(self.root, only, paths, source)[1]
                self.assertEqual(saved["library-env"], [(parent, 3)])
                self.assertEqual(self.inventory(only)[1]["library-env"], [])

    def test_whole_file_gate(self):
        self.snippets()
        self.pair("whole-file-gpu-gate", '#![cfg(target_os = "macos")]\n#[test] fn cpu() {}',
                  '#[cfg(target_os = "macos")]\n#[test] fn gpu() {}\n#[test] fn cpu() {}',
                  "crates/engine/tests/render.rs")
        self.pair("whole-file-gpu-gate", '#[cfg(all(test, target_os = "macos"))]\npub(super) mod tests;',
                  '#[cfg(test)]\npub(super) mod tests;')
        self.pair("whole-file-gpu-gate", '#[cfg(windows)]\n#[cfg(test)]\nmod tests;',
                  '#[cfg(test)]\nmod tests;')
        self.write("crates/engine/tests/render/metal.rs", '#[test] fn gpu() {}')
        self.pair("whole-file-gpu-gate", '#[cfg(target_os = "macos")]\nmod metal;',
                  'mod metal;', "crates/engine/tests/render.rs")
        self.pair("whole-file-gpu-gate", '#[cfg(target_os = "macos")] mod metal { #[test] fn gpu() {} }',
                  '#[cfg(target_os = "macos")] mod helpers { fn prepare() {} }\n#[test] fn gpu() {}',
                  "crates/engine/tests/render.rs")

    def test_os_condition_on_a_product_module_with_tests(self):
        self.snippets()
        # The condition sits on a product module whose declared subtree holds a CPU test.
        self.write("crates/engine/src/watch.rs", "#[cfg(test)]\nmod tests;")
        self.write("crates/engine/src/watch/tests.rs", "#[test] fn cpu() {}")
        self.pair("whole-file-gpu-gate", '#[cfg(target_os = "macos")]\nmod watch;',
                  '#[cfg(any(test, target_os = "macos"))]\nmod watch;')
        self.pair("whole-file-gpu-gate", '#[cfg(any(target_os = "macos", all(test, unix)))]\nmod watch;',
                  '#[cfg(any(target_os = "macos", all(test, not(target_arch = "wasm32"))))]\nmod watch;')
        self.write("crates/engine/src/shell.rs", "mod inner;")
        self.write("crates/engine/src/shell/inner.rs", "#[tokio::test] async fn cpu() {}")
        self.pair("whole-file-gpu-gate", '#[cfg(target_vendor = "apple")]\npub mod shell;',
                  '// platform-only tests: they drive the AppKit shell\n#[cfg(target_vendor = "apple")]\npub mod shell;')
        self.write("crates/engine/src/lib.rs", '//platform-only tests:\n#[cfg(windows)]\nmod shell;')
        self.assertTrue(self.sites("whole-file-gpu-gate"))
        self.pair("whole-file-gpu-gate", '#![cfg(unix)]\n#[cfg(test)]\nmod tests;', "#[cfg(test)]\nmod tests;",
                  "crates/engine/src/watch.rs")
        # A helper module is not its parent's neighbour of the same name.
        self.write("crates/engine/src/lib.rs", "mod solids;\n#[cfg(test)]\nmod draw_tests;")
        self.write("crates/engine/src/solids.rs", "#[test] fn cpu() {}")
        self.write("crates/engine/src/draw_tests.rs", '#[cfg(target_os = "macos")]\nmod solids;')
        self.write("crates/engine/src/draw_tests/solids.rs", "pub fn check() {}")
        self.assertEqual(self.sites("whole-file-gpu-gate"), [])
        # A Cargo target that only shares a directory is not part of the module.
        self.write("crates/engine/tests/support.rs", "pub fn device() {}")
        self.write("crates/engine/tests/support/field_gpu.rs", "#[test] fn gpu() {}")
        self.write("crates/engine/src/lib.rs", "")
        self.write("crates/engine/tests/clouds.rs", '#[cfg(target_os = "macos")]\npub mod support;')
        self.assertEqual(self.sites("whole-file-gpu-gate"), [])

    def test_history_names_all_surfaces(self):
        self.write("crates/engine/tests/g2s_runtime.rs", "")
        self.assertIn(("crates/engine/tests/g2s_runtime.rs", 1), self.sites("history-names"))
        (self.root / "crates/engine/tests/g2s_runtime.rs").unlink()
        self.assertEqual(self.sites("history-names"), [])
        self.snippets()
        self.pair("history-names", 'fn config() { std::env::var("THRUM_G' + '5_CAPTURE_DIR"); }',
                  'fn config() { std::env::var("THRUM_CAPTURE_DIR"); }')
        for field in ('[[bench]]\nname="g3c_culling"', '[package]\ndescription="A G5 viewer"'):
            self.write("crates/engine/Cargo.toml", '[package]\nname="engine"\n' + field if field.startswith("[[") else field + '\nname="engine"\n')
            self.assertTrue(self.sites("history-names"))
        for bad in ("[package]\nname='engine'\ndescription='A G5 viewer'\n",
                    '[package]\nname="engine"\ndescription="""\nA G5 viewer\n"""\n',
                    "[package]\nname='engine'\n[[test]]\nname='g2_state'\n"):
            self.write("crates/engine/Cargo.toml", bad)
            self.assertTrue(self.sites("history-names"))
        self.write("crates/engine/Cargo.toml", '[package]\nname="engine"\ndescription="An asset viewer"\n[[bench]]\nname="culling"\n')
        self.write("crates/engine/src/lib.rs", 'fn rgba8(vec3: u8) {}')
        self.write("crates/engine/tests/rgba8_vec3.rs", "")
        self.assertEqual(self.sites("history-names"), [])

    def test_a_stale_allowance_and_a_nested_archive(self):
        with contextlib.redirect_stdout(io.StringIO()):
            self.assertEqual(shapes.check(self.root, tighten=True), [])
        baseline = json.loads((self.root / shapes.BASELINE).read_text())
        baseline["rules"]["string-errors"]["files"]["crates/engine/src/lib.rs"] = 1
        shapes.save_baseline(self.root / shapes.BASELINE, baseline)
        self.assertTrue(shapes.check(self.root))
        # An archive nested inside a checkout has no history of its own. Git's
        # parent discovery must not inventory the outer checkout or ratchet it.
        subprocess.run(["git", "init", "--template=", "-q", str(self.root)], check=True)
        self.write("archive/crates/engine/Cargo.toml", '[package]\nname="engine"\n[lib]\ntest=false\ndoctest=false\n')
        self.write("archive/crates/engine/src/lib.rs", 'pub fn fail() -> Result<(), String> { todo!() }')
        archive = self.root / "archive"
        output = io.StringIO()
        with contextlib.redirect_stdout(output):
            self.assertEqual(shapes.check(archive, tighten=True), [])
        self.assertIn("no Git history; tree counts only", output.getvalue())
        self.assertEqual(shapes.inventory(archive)[0]["rules"]["string-errors"]["files"],
                         {"crates/engine/src/lib.rs": 1})


    def test_script_caller_refuses_a_script_nothing_names(self):
        self.snippets()
        self.write("scripts/orphan_tool.py", "print('orphan')\n")
        self.assertEqual(self.sites("script-caller"), [("scripts/orphan_tool.py", 1)])
        # Each caller the design names keeps it out of the count.
        callers = {
            "dev": "python3 scripts/orphan_tool.py\n",
            "tools/xtask/src/main.rs": 'python(&["scripts/orphan_tool.py"])?;',
            ".github/workflows/ci.yml": "run: python3 scripts/orphan_tool.py\n",
            "crates/engine/tests/route.rs": 'const TOOL: &str = "../../scripts/orphan_tool.py";',
            "docs/CHECKS.md": "- **Main-branch check tool:** `python3 scripts/orphan_tool.py`; every 1h\n",
            "docs/TOOLS.md": "Run `python3 scripts/orphan_tool.py` to rebuild the table.\n",
        }
        for caller, text in callers.items():
            with self.subTest(caller=caller):
                self.write(caller, text)
                self.assertEqual(self.counted("script-caller"), [])
                del self.inputs[caller]
        # A design's prose is not a caller.
        self.write("docs/plans/OTHER/DESIGN.md", "Ran `python3 scripts/orphan_tool.py`.\n")
        self.assertEqual(self.counted("script-caller"), ["scripts/orphan_tool.py"])

    def test_script_caller_follows_scripts_and_suites(self):
        self.write("dev", "python3 scripts/kept_entry.py\n")
        self.write("scripts/kept_entry.py", "import kept_helper\nfrom kept_pkg.inner import thing\n")
        self.write("scripts/kept_helper.py", "subprocess.run(['node', 'scripts/kept_page.mjs'])\n")
        self.write("scripts/kept_page.mjs", "")
        self.write("scripts/kept_pkg/inner.py", "")
        self.write("scripts/test_kept_entry.py", "import kept_entry\n")
        # A suite counts with its script; one named for no script is not counted.
        self.write("scripts/stray_tool.py", "import stray_helper\n")
        self.write("scripts/stray_helper.py", "")
        self.write("scripts/test_stray_tool.py", "import stray_tool\n")
        self.write("scripts/test_shared_fixtures.py", "")
        self.assertEqual(self.counted("script-caller"),
                         ["scripts/stray_helper.py", "scripts/stray_tool.py", "scripts/test_stray_tool.py"])
        # ./dev check runs every suite directly under scripts/, so a suite named for no script
        # keeps what it imports; one in a subfolder does not.
        self.write("scripts/suite_helper.py", "")
        self.write("scripts/test_suite_only.py", "import suite_helper\n")
        self.write("scripts/nested/nested_helper.py", "")
        self.write("scripts/nested/test_nested_only.py", "import nested_helper\n")
        self.assertEqual(self.counted("script-caller"),
                         ["scripts/nested/nested_helper.py", "scripts/stray_helper.py",
                          "scripts/stray_tool.py", "scripts/test_stray_tool.py"])
        for path in ("scripts/suite_helper.py", "scripts/test_suite_only.py",
                     "scripts/nested/nested_helper.py", "scripts/nested/test_nested_only.py"):
            (self.root / path).unlink()
        # Removing the last caller orphans the chain behind it.
        self.write("dev", "")
        self.assertEqual(len(self.counted("script-caller")), 8)


    def test_cached_references_follow_script_membership_the_live_caller_and_control_names(self):
        (self.root / "target").mkdir()
        caller = "crates/engine/src/lib.rs"
        helper = "scripts/helper.py"
        run = "scripts/run.py"
        future = "scripts/future.py"
        controls = "examples/example-game/src/controls.rs"
        self.write(".config/architecture.toml", '[boundaries]\ngame_manifest="examples/example-game/Cargo.toml"\n')
        self.write("examples/example-game/Cargo.toml", '[package]\nname="example-game"')
        self.write(controls, 'model.text("garden.label", "Label", "");')
        self.write(caller, '// scripts/run.py scripts/future.py\r\nconst CONTROL: &str = "garden.label";\r\n')
        self.write(helper, "")
        self.write(run, "import helper\n")

        def check(lines, orphans):
            _, sites = self.inventory()
            self.assertEqual(sites["game-names"], [(caller, n) for n in lines])
            self.assertEqual(sites["script-caller"], [(name, 1) for name in orphans])

        check([2], [])
        with patch.object(shape_matchers, "named_scripts", side_effect=AssertionError("unchanged caller")):
            check([2], [])
        self.write(controls, 'model.text("forest.label", "Label", "");')
        self.write(future, "")
        check([], [])
        self.write(run, "# empty\n")
        check([], [helper])
        self.write(caller, '// scripts/future.py\nconst CONTROL: &str = "forest.label";\n')
        check([2], [helper, run])
        (self.root / future).unlink()
        check([2], [helper, run])

    def test_literal_references_see_the_source_snapshot_for_one_inventory(self):
        self.bench_manifest()
        self.write(".config/architecture.toml", '[boundaries]\nexternal_game="private_game"\n')
        caller = "crates/engine/src/lib.rs"
        helper = "scripts/helper.py"
        self.write(helper, "")
        self.write(caller, '// private_game\r\nconst TOOL: &str = "scripts/helper.py";\r\n')
        self.write("dev", "cargo bench --bench frame --bench valley_culling\n")
        source = shapes.rust_imports.Sources(self.root)
        for path in (caller, "dev"):
            source.get(path)
            self.write(path, "")

        snapshot = shapes.inventory(self.root, sources=source)[1]
        self.assertEqual(snapshot["game-names"], [(caller, 1)])
        self.assertEqual(snapshot["script-caller"], [])
        self.assertEqual(snapshot["bench-runner"], [])
        fresh = shapes.inventory(self.root)[1]
        self.assertEqual(fresh["game-names"], [])
        self.assertEqual(fresh["script-caller"], [(helper, 1)])
        self.assertEqual(fresh["bench-runner"], [("crates/engine/Cargo.toml", 4), ("crates/engine/Cargo.toml", 7)])

    def test_bench_runner(self):
        self.snippets()
        self.bench_manifest()
        self.assertEqual(self.sites("bench-runner"),
                         [("crates/engine/Cargo.toml", 4), ("crates/engine/Cargo.toml", 7)])
        # A plain word counts as a name only beside the word bench; a compound name anywhere.
        self.write("scripts/frame_report.py", "frame = 1\nprint('valley_culling done')\n")
        self.assertEqual(self.sites("bench-runner"), [("crates/engine/Cargo.toml", 4)])
        self.write("scripts/frame_report.py", "run(['cargo', 'bench',\n     '--bench', 'frame'])\n")
        self.assertEqual(self.sites("bench-runner"), [("crates/engine/Cargo.toml", 7)])
        for runner in ("dev", "tools/xtask/src/main.rs", ".github/workflows/ci.yml", "docs/TIMING.md"):
            with self.subTest(runner=runner):
                body = (
                    'const _: &str = "cargo bench -p engine --bench valley_culling";\n'
                    if runner.endswith(".rs")
                    else "cargo bench -p engine --bench valley_culling\n"
                )
                self.write(runner, body)
                self.assertEqual(self.sites("bench-runner"), [])
                del self.inputs[runner]
        self.write("docs/plans/OTHER/DESIGN.md", "cargo bench -p engine --bench valley_culling\n")
        self.assertEqual(self.sites("bench-runner"), [("crates/engine/Cargo.toml", 7)])

    def test_shader_text_edit(self):
        self.snippets()
        bad = 'const SHADER: &str = include_str!("lit.wgsl");\nfn variant() -> String { SHADER.replace("LIGHTS", "4") }'
        good = 'const SHADER: &str = include_str!("lit.wgsl");\nfn variant() -> String { format!("const LIGHTS = 4u;\\n{SHADER}") }'
        self.write("crates/engine/src/lit.rs", bad)
        errors = self.found("shader-text-edit", "crates/engine/src/lit.rs")
        self.assertIn("crates/engine/src/lit.rs:2: shader-text-edit: make the variant a separate entry point", "\n".join(errors))
        self.write("crates/engine/src/lit.rs", good)
        self.assertEqual(self.sites("shader-text-edit"), [])
        self.write("crates/engine/src/lit.rs", "// WGSL\nfn edit(s: &str) -> String { s.replacen(\n 'a', \"b\", 1) }")
        self.assertEqual(len(self.sites("shader-text-edit")), 1)
        # Coarse but bounded: test files, test modules, strings and files without WGSL are left out.
        self.write("crates/engine/src/lit.rs", "fn edit(s: &str) -> String { s.replace('a', \"b\") }")
        self.write("crates/engine/tests/lit.rs", bad)
        self.write("crates/engine/src/doc.rs", 'const WGSL: &str = "x.replace(a)";\n#[cfg(test)]\nmod tests { fn t(s: &str) { s.replace("a", "b"); } }')
        self.assertEqual(self.sites("shader-text-edit"), [])

    def test_sprite_preparation_only_has_flat_programs(self):
        self.snippets()
        for file in ("sprite.rs", "sprite/material.rs", "present.rs", "synthetic/readback/copy_timing.rs"):
            path = "crates/thrum-render/src/" + file
            self.write(path, 'use crate::shaders::{Shader as Hidden};')
            self.assertTrue(self.found("flat-shader", path))
            self.write(path, 'let _ = crate::shaders::Shader::History;')
            self.assertTrue(self.found("flat-shader", path))
            self.write(path, 'let _ = crate::shaders::FlatShader::Present; // Shader')
            self.assertFalse(self.found("flat-shader", path))

    def test_shader_programs_are_modules_not_editable_templates(self):
        self.snippets()
        path = "crates/thrum-render/src/synthetic.rs"
        for edit in ('source.replace_range(begin..end, body)', 'source.insert_str(at, code)',
                     'shader_source.split_once("// Decode")', 'source.split_once(HEADER)',
                     'source.split("let irradiance =")', 'shader.strip_prefix(BINDINGS)',
                     'source.find("fn receiver_gap(")', 'source.matches("fn shade(")'):
            with self.subTest(edit=edit):
                self.pair("shader-text-edit", "/* WGSL */ " + edit,
                          '/* WGSL */ source.push_str(code); // source.split_once(HEADER)', path)
        for probe in ('shader.contains("fn wake_at(")', 'shader_source.contains("sun_visibility(")',
                      'source.contains("screen_position: vec4")', 'hook.contains("transmission")'):
            with self.subTest(probe=probe):
                self.pair("shader-sniff", probe, 'let enabled = config.clouds();',
                          "crates/thrum-land-gpu/src/gpu.rs")

    def test_program_inspection_is_scoped_to_production_shaders(self):
        self.snippets()
        self.write("crates/thrum-game/src/controls.rs", 'let turns = source.contains("look");')
        parent = "crates/thrum-render/src/layout.rs"
        child = "crates/thrum-render/src/layout/reflection.rs"
        self.write(parent, "#[cfg(test)] mod reflection;")
        self.write(child, 'assert!(shader.contains("fn a("));')
        self.assertEqual(self.found("shader-sniff", child), [])
        self.assertEqual(self.sites("shader-sniff"), [])
        self.write(parent, "mod reflection;")
        self.assertTrue(self.found("shader-sniff", child))

    def test_layering_ratchets_runtime_imports_and_paths(self):
        path = "crates/thrum-render/src/runtime.rs"
        baseline = "use crate::synthetic::Existing;\n"
        self.write(path, baseline)
        self.committed()
        self.passes("layering")

        for added in ("use crate::synthetic::New;", "fn frame() { crate::synthetic::draw(); }"):
            with self.subTest(added=added):
                self.write(path, baseline + added)
                self.assertIn(f"{path}:2: layering:", self.refused("layering"))
                self.assertTrue(shapes.check(self.root, tighten=True))

        self.write(path, baseline + "#[cfg(test)] mod test_only { use crate::synthetic::Fixture; }")
        self.passes("layering")
        self.write(path, "")
        self.committed()
        self.passes("layering")
        self.write(path, baseline)
        self.assertIn(f"{path}:1: layering:", self.refused("layering"))

    def test_quick_layering_reads_unchanged_parents_and_children(self):
        self.snippets()
        parent = "crates/thrum-render/src/graph.rs"
        child = "crates/thrum-render/src/graph/checks.rs"
        self.write(child, "use crate::{synthetic::Draw, atmosphere::Sky};")
        self.write(parent, "#[cfg(test)] mod checks;")
        self.assertEqual(self.found("layering", child), [])
        self.write(parent, "mod checks;")
        for changed in (parent, child):
            with self.subTest(changed=changed):
                self.assertIn(f"{child}:1: layering:", "\n".join(self.found("layering", changed)))
        self.write(child, "// use crate::synthetic::Draw;")
        self.assertEqual(self.found("layering", child), [])

    def test_runtime_layering_follows_use_trees_and_unedited_parents(self):
        self.snippets()
        for package, lower, higher in [
            ("game", "definition", "host"), ("game", "run", "presentation"),
            ("game", "session", "host"), ("game", "support", "run"),
            ("render", "resources", "runtime_host"), ("render", "abi", "lighting"),
            ("render", "lighting", "features"), ("render", "graph", "resources"),
        ]:
            with self.subTest(package=package, layer=lower):
                root = f"crates/thrum-{package}/src"
                parent, leaf = f"{root}/{lower}.rs", f"{root}/{lower}/adapter.rs"
                self.write(parent, "#[cfg(all(test, unix))] mod adapter;")
                named = f"use crate::{{{higher}::{{One as Before, Two}}, {lower}::Data}};"
                self.write(leaf, named)
                self.assertEqual(self.found("module-direction", leaf), [])
                self.write(parent, "mod adapter;")
                for path in (parent, leaf):
                    self.assertIn(f"{leaf}:1: module-direction:", "\n".join(self.found("module-direction", path)))
                self.write(leaf, f'/* {named} */ const L: &str = "{named}";')
                self.assertEqual(self.found("module-direction", parent), [])
                self.write(leaf, f'fn draw() {{ super::super::{higher}::render(); }}')
                self.assertTrue(self.found("module-direction", leaf))
                self.write(leaf, "use crate::support::Token;")

    def test_restricted_visibility_is_not_a_back_edge_to_every_ancestor(self):
        self.snippets()
        outer = "crates/thrum-game/src/run.rs"
        inner = "crates/thrum-game/src/run/codec/read.rs"
        self.write(outer, "use self::codec::read::take;")
        for ancestor in ("super::super", "crate::run"):
            restricted = f"pub(in {ancestor}) fn take()"
            self.write(inner, restricted + " {}")
            self.assertEqual(self.found("module-cycle", inner), [])
            self.write(inner, restricted + " { super::super::callback(); }")
            self.assertTrue(self.found("module-cycle", outer))

    def test_a_reexport_charges_the_named_layer_and_keeps_the_declaring_owner(self):
        for crate, low, high in (("game", "definition", "save"), ("render", "graph", "runtime_host")):
            files = {
                "lib.rs": f"extern crate self as sdk; mod {low}; mod {high}; pub use {low}::Token as Public;",
                low + ".rs": "pub struct Token; mod reader;",
                high + ".rs": f"pub use crate::{low}::Token as Lent;",
            }
            reader = low + "/reader.rs"
            for bad in (f"use crate::{{{high}::Lent as Ticket}};",
                        f"fn read(_: super::super::{high}::Lent) {{}}",
                        f"fn read(_: ::sdk::{high}::Lent) {{}}"):
                self.runtime_case(crate, {**files, reader: bad}, {"module-direction"}, reader)
            for good in ("use super::Token;", "fn read(_: crate::Public) {}", "use ::sdk::Public;"):
                self.runtime_case(crate, {**files, reader: good}, set(), reader)
            # Only the declaration at the root names the intermediate module here.
            files["lib.rs"] += f" pub use {high}::Lent;"
            self.runtime_case(crate, {**files, reader: "use crate::Lent;"}, set(), "lib.rs")
            # A public root spelling cannot hide a high provider.
            files["lib.rs"] += f" pub use {high}::Other;"
            files[high + ".rs"] += " pub struct Other;"
            self.runtime_case(crate, {**files, reader: "use crate::Other;"}, {"module-direction"}, "lib.rs")

    def test_explicit_bindings_can_close_either_graph_in_any_target(self):
        for via, rules in (("route::Alias", {"module-cycle"}), ("Public", set()), ("leaf::Item", set())):
            # One file, two mutually dependent inline modules. The owner of Item is independent.
            source = ("mod leaf { pub struct Item; } pub use leaf::Item as Public;\n"
                      "mod route { pub use crate::leaf::Item as Alias; use crate::read::Body; }\n"
                      f"mod read {{ pub struct Body; fn take(_: crate::{via}) {{}} }}")
            self.runtime_case("audio", {"lib.rs": source}, rules)
            self.runtime_case("start", {"main.rs": source + " fn main() {}"}, rules)
            self.runtime_case("cli", {"lib.rs": "", "bin/show.rs": source + " fn main() {}"}, rules, "bin/show.rs")
            # Here the two readers are separate inline children, so only the files depend on each other.
            files = {
                "lib.rs": "mod route; mod read; mod leaf; pub use leaf::Item as Public;",
                "leaf.rs": "pub struct Item;",
                "route.rs": "pub use crate::leaf::Item as Alias; mod helper { use crate::read::Body; }",
                "read.rs": f"pub struct Body; mod helper {{ use crate::{via}; }}",
            }
            self.runtime_case("core", files, rules, "route.rs")

        # A child can also rely on a private use in its parent.
        for value in ("super::Item", "crate::leaf::Item"):
            src = ("mod leaf { pub struct Item; } mod route { use crate::leaf::Item; use child::Body;"
                   f" mod child {{ pub struct Body; fn take(_: {value}) {{}} }} }}")
            self.runtime_case("audio", {"lib.rs": src}, {"module-cycle"} if value == "super::Item" else set())

    def test_a_body_edit_can_change_only_the_binding_and_keep_the_same_provider(self):
        self.snippets(warm=True)
        base = "crates/thrum-game/src/"
        reader, route = base + "run.rs", base + "host.rs"
        self.write(base + "lib.rs", "mod run; mod host; mod data; pub use data::Token;")
        self.write(base + "data.rs", "pub struct Token;")
        self.write(route, "pub use crate::data::Token;\nuse crate::run::Body;")
        for value, line in (("Token", 0), ("data::Token", 0), ("host::Token", 2),
                            ("host::Token", 3), ("data::Token", 0)):
            body = "pub struct Body; fn take() {" + "\n" * ((line or 2) - 1) + f"let _ = crate::{value}; }}"
            self.write(reader, body)
            expected = sorted([(reader, line), (route, 2)]) if line else []
            # Compare a warm one-file rebind and an unchanged neighbour with an independent cold scan.
            cold = self.snapshot()
            cold["sources"].caching = False
            for _, sites in (self.inventory([reader]), self.inventory([route]), self.inventory(),
                             shapes.inventory(self.root, **cold)):
                self.assertEqual(sorted(sites["module-cycle"]), expected)
                self.assertEqual(sites["module-direction"], [(reader, line)] if line else [])

    def test_an_explicit_binding_stays_visible_when_its_export_changes(self):
        self.snippets(warm=True)
        base = "crates/thrum-game/src/"
        reader, route = base + "run.rs", base + "runtime.rs"
        self.write(base + "lib.rs", "mod run; mod runtime; mod data; mod host;")
        self.write(base + "data.rs", "pub struct Token;")
        self.write(base + "host.rs", "pub struct Token;")
        self.write(reader, "pub struct Body;\nuse crate::runtime::Shared;")
        for name in ("", "data", "host", "data", ""):
            declaration = f"pub use crate::{name}::Token as Shared;" if name else ""
            self.write(route, "use crate::run::Body;\n" + declaration)
            for only in ([route], [reader], None):
                sites = self.inventory(only)[1]
                self.assertEqual(sorted(sites["module-cycle"]), sorted([(reader, 2), (route, 1)]))
                up = [(reader, 2), (route, 2)] if name == "host" else []
                self.assertEqual(sorted(sites["module-direction"]), sorted(up))

    def test_module_cycles_are_recomputed_for_one_side_and_resolve_reexports(self):
        self.snippets()
        root = "crates/thrum-game/src"
        a, b = f"{root}/run/a.rs", f"{root}/run/b.rs"
        self.write(f"{root}/lib.rs", "pub use crate::run::b::Thing; pub use host::View;")
        self.write(f"{root}/host.rs", "pub struct View;")
        self.write(a, "use crate::Thing;")
        self.write(b, "pub struct Thing;")
        self.assertEqual(self.found("module-cycle", b), [])
        self.write(b, "use super::a; pub struct Thing;")
        for path in (a, b):
            self.assertTrue(self.found("module-cycle", path))
        self.write(a, "use crate::View;")
        self.assertEqual(self.found("module-cycle", a), [])
        self.assertTrue(self.found("module-direction", a))
        self.write(a, "use crate::run::b::Thing;")
        self.assertTrue(self.found("module-cycle", a))

    def test_module_cycles_outside_the_ranked_layers_check_both_graphs(self):
        # The two modules share one file. Only the logical graph has a cycle.
        left = "mod a { pub struct A; fn read(_: crate::b::B) {} }"
        for arg in ("a::A", "b::B"):
            right = "mod b { pub struct B; fn read(_: crate::" + arg + ") {} }"
            self.runtime_case("schema", {"lib.rs": left + right}, {"module-cycle"} if arg == "a::A" else set())

        # a::read -> b::B and b::read -> a::A have no common logical node.
        # The physical files still depend on each other.
        for arg in ("a::A", "b::B"):
            files = {
                "lib.rs": "mod a; mod b;",
                "a.rs": "pub struct A; mod read { use crate::b::B; }",
                "b.rs": "pub struct B; mod read { use crate::" + arg + "; }",
            }
            self.runtime_case("core", files, {"module-cycle"} if arg == "a::A" else set(), "lib.rs")

        # Unranked tools can still use their own platform services and re-export APIs.
        self.runtime_case("cli", {
            "lib.rs": "mod jobs; pub use jobs::*; #[cfg(test)] mod probe; thread_local! { static T: u8 = 0; }",
            "jobs.rs": "#[cfg(test)] use crate::probe::Inspect; pub struct Job;",
            "probe.rs": "pub struct Inspect; use crate::jobs::Job;",
            "main.rs": "mod jobs; use jobs::Job; fn main() {}",
        }, set())

    def test_the_crate_root_is_a_provider_for_libraries_and_standalone_binaries(self):
        for name, root in (("derive", "lib.rs"), ("start", "main.rs")):
            files = {root: "pub struct Input; mod work; fn main() { work::run(); }",
                     "work.rs": "pub fn run() { let _ = crate::Input; }"}
            self.runtime_case(name, files, {"module-cycle"}, root)
            files["work.rs"] = "pub fn run() {}"
            self.runtime_case(name, files, set(), "work.rs")

    def test_quick_resolves_unchanged_cycle_members_in_the_affected_crate_only(self):
        self.snippets(warm=True)
        for package in ("audio", "cli", "new"):
            base = f"crates/thrum-{package}/src/"
            root, parent, provider = base + "lib.rs", base + "jobs.rs", base + "jobs/export.rs"
            left, right = base + "jobs/left.rs", base + "jobs/right.rs"
            self.write(root, "mod jobs;")
            self.write(parent, "mod left; mod right; mod export; mod safe { pub struct Row; }")
            self.write(left, "pub struct Row; fn f(_: super::right::Answer) {}")
            self.write(right, "pub struct Answer; fn f(_: super::export::Row) {}")
            self.write(provider, "pub use super::safe::Row;")
            self.assertFalse(self.found("module-cycle", provider))
            self.write(provider, "pub use super::left::Row;")
            # The right-hand reader relies on both the edited export and the unchanged definition.
            expected = sorted([(provider, 1), (left, 1), (right, 1), (right, 1)])
            for changed in (provider, root, parent, left, right):
                self.assertEqual(sorted(self.inventory([changed])[1]["module-cycle"]), expected)
            self.assertEqual(sorted(self.sites("module-cycle")), expected)
            self.write(root, "#[cfg(test)] mod jobs;")
            self.assertFalse(self.found("module-cycle", root))
            self.write(root, "#[cfg(windows)] mod jobs;")
            self.assertEqual(sorted(self.inventory([root])[1]["module-cycle"]), expected)
            self.assertFalse(self.found("module-cycle", "crates/thrum-render/src/graph.rs"))
            self.write(provider, "pub use super::safe::Row;")
            self.assertFalse(self.found("module-cycle", provider))
            self.write(provider, "pub use super::left::Row;")
            self.assertTrue(self.found("module-cycle", provider))
            # Editing just a public root alias can still bring two unchanged readers into a cycle.
            self.write(parent, "pub mod left; mod right; mod export; pub mod safe { pub struct Row; }")
            self.write(root, "mod jobs; pub use jobs::safe::Row;")
            self.write(right, "pub struct Answer; fn f(_: crate::Row) {}")
            self.assertFalse(self.found("module-cycle", right))
            self.write(root, "mod jobs; pub use jobs::left::Row;")
            self.assertEqual(sorted(self.inventory([root])[1]["module-cycle"]), [(left, 1), (right, 1)])
            del self.inputs[right]
            self.assertFalse(self.found("module-cycle", right))

    def test_tighten_cannot_grant_a_cycle_budget_to_an_unranked_crate(self):
        root = "crates/thrum-cook/src/lib.rs"
        self.write(root, "mod a { use crate::b; } mod b { use crate::a; }")
        self.assertTrue(self.found("module-cycle", root))
        path = self.root / shapes.BASELINE
        before = path.read_bytes()
        errors = shapes.check(self.root, tighten=True)
        self.assertIn(f"{root}:1: module-cycle:", "\n".join(errors))
        self.assertEqual(path.read_bytes(), before)
        self.write(root, "mod a { use crate::b; } mod b {}")
        self.assertEqual(shapes.check(self.root, tighten=True), [])

    def test_macro_visibility_is_not_a_reference_to_the_granting_module(self):
        for visibility in ("pub(super)", "pub(in crate::jobs)"):
            for value, expected in (("9", set()), ("super::LIMIT", {"module-cycle"})):
                self.runtime_case("derive", {
                    "lib.rs": "mod jobs;",
                    "jobs.rs": "mod commands; const LIMIT: u8 = 8; fn read() -> u8 { commands::COUNT }",
                    "jobs/commands.rs": "use sdk::*; declare! { " + visibility + " const COUNT: u8 = " + value + "; }",
                }, expected)

        # A macro may accept a parenthesized expression following a pub token.
        # The provider-only edit must still catch the child's read in that expression.
        for value in ("pub (super::LIMIT)", "nested! { pub(super) const N: u8 = super::LIMIT; }"):
            self.runtime_case("derive", {
                "lib.rs": "mod jobs;",
                "jobs.rs": "mod commands; const LIMIT: u8 = 8; fn read() -> u8 { commands::COUNT }",
                "jobs/commands.rs": "declare! { " + value + " }",
            }, {"module-cycle"}, "jobs.rs")

    def test_explicit_cargo_root_need_not_be_named_main_or_be_under_bin(self):
        self.snippets(warm=True)
        base = "crates/thrum-cli/"
        manifest, entry, child = (base + p for p in ("Cargo.toml", "src/show.rs", "src/viewer.rs"))
        self.write(base + "src/lib.rs", "pub struct Asset;")
        self.write(entry, "mod viewer; struct Frame; fn main() { viewer::draw(Frame); }")
        config = '[package]\nname="thrum-cli"\nversion="0.1.0"\nautobins=false\n'
        for path in ("src/show.rs", "./src/show.rs"):
            self.write(child, "pub fn draw(_: crate::Frame) {}")
            self.write(manifest, config)
            self.assertFalse(self.found("module-cycle", manifest))
            # The only edit is enabling the target. No Rust file has changed.
            self.write(manifest, config + f'[[bin]]\nname="preview"\npath="{path}"\n')
            for only in ([manifest], [entry], [child], None):
                hits = self.inventory(only)[1]["module-cycle"]
                self.assertEqual(sorted(hits), sorted([(entry, 1), (child, 1)]))
            self.write(child, "pub fn draw<T>(_: T) {}")
            self.assertFalse(self.found("module-cycle", child))

    def test_companion_binaries_resolve_their_own_roots_and_shared_modules(self):
        self.snippets(warm=True)
        base = "crates/thrum-game/src/"
        manifest = "crates/thrum-game/Cargo.toml"
        self.write(manifest, '[package]\nname="thrum-game"\nautobins=false\n'
                   '[[bin]]\nname="first"\npath="src/bin/link/first.rs"\n'
                   '[[bin]]\nname="second"\npath="src/bin/link/second.rs"\n')
        self.write(base + "lib.rs", "pub struct Row;")
        first, second, child = (base + "bin/link/" + name + ".rs" for name in ("first", "second", "fixture"))
        self.write(first, "use std::marker::PhantomPinned as Row; mod fixture; fn main() { fixture::read(); }")
        # Only the second launcher owns Row. Combining the two launchers
        # would give the first one an edge back to its root.
        self.write(second, "mod fixture; struct Row; fn main() {}")
        self.write(child, "pub fn read() { let _ = crate::Row; }")
        self.assertFalse(self.found("module-cycle", child))
        self.write(second, "mod fixture; struct Row; fn main() { fixture::read(); }")
        for changed in (second, child, manifest):
            self.assertEqual(sorted(self.inventory([changed])[1]["module-cycle"]), sorted([(child, 1), (second, 1)]))
        self.write(child, "pub fn read() {}")
        self.assertFalse(self.sites("module-cycle"))

    def test_companion_main_and_nested_libraries_do_not_share_a_cache(self):
        self.snippets(warm=True)
        library = "crates/thrum-cli/src/lib.rs"
        companion = "crates/thrum-cli/src/main.rs"
        self.write(library, "pub struct Row;")
        cycle = "struct Row; mod view { pub fn read() { let _ = crate::Row; } } fn main() { view::read(); }"
        self.write(companion, cycle)
        for folder, suffix in (("named", "src/lib.rs"), ("web", "lib.rs")):
            prefix = "crates/thrum-cli/" + folder + "/"
            manifest = prefix + "Cargo.toml"
            self.write(manifest, f'[package]\nname="{folder}"\n[lib]\npath="{suffix}"\n')
            self.write(prefix + suffix, cycle)
            self.assertEqual(self.inventory([prefix + suffix])[1]["module-cycle"], [(prefix + suffix, 1)] * 2)
            self.assertEqual(self.inventory([library])[1]["module-cycle"], [(companion, 1)] * 2)
            self.write(prefix + suffix, "pub struct Row;")
            self.assertFalse(self.found("module-cycle", prefix + suffix))
            self.assertEqual(self.sites("module-cycle"), [(companion, 1)] * 2)


    def test_simulation_resolves_aliased_clocks_and_collections(self):
        for body in (
            "fn read(){ use std::time as clock; clock::Instant::now(); }",
            "use std::{time as system}; fn read(){ system::Instant::now(); }",
            "use std::time::*; fn read(){ SystemTime::now(); }",
            "use std::collections::{self as map}; type Index = map::HashSet<u8>;",
            "use std::collections::hash_map::*; type Index = HashMap<u8, u8>;",
            "use std::collections as map; use map::HashSet;",
            "use std::*; fn read(){ time::Instant::now(); }",
        ):
            self.runtime_case("nav", {"world.rs": "#[cfg(windows)] mod native {" + body + "}"}, {"simulation-import"})
            self.runtime_case("audio", {"world.rs": body}, set())
        for body in (
            "fn read(){ use std::time::*; struct Instant; let _ = Instant; let _ = Duration::ZERO; }",
            "mod safe { pub struct Instant; } fn read(){ use std::time as clock; let _=clock::Duration::ZERO; }"
            " fn local(){ use self::safe as clock; let _=clock::Instant; }",
            "use std::time::*; struct Instant; fn read(){ let _ = Instant; let _ = Duration::ZERO; }",
            "use std::{collections as map}; type Index = map::BTreeMap<u8, u8>;",
            "#[cfg(test)] mod tests { use std::time as clock; fn read(){ clock::Instant::now(); } }",
        ):
            self.runtime_case("core", {"world.rs": body}, set())

    def test_external_paths_do_not_depend_on_a_local_module_spelling(self):
        for body in (
            "extern crate std as runtime; fn read(){ let _=runtime::time::Instant::now(); }",
            "fn read(){ extern crate std as rt; let _=rt::time::SystemTime::now(); }",
            "extern crate std as rt; use rt::collections::*; type Index=HashSet<u32>;",
            "mod std {} fn read(){ let _=::std::time::Instant::now(); }",
            "mod std {} use ::std::time as clock; fn read(){ let _=clock::Instant::now(); }",
            "mod std {} fn read(){ let _=vec![::std::time::Instant::now()]; }",
        ):
            self.runtime_case("nav", {"world.rs": "#[cfg(windows)] mod native {" + body + "}"}, {"simulation-import"})
        for body in (
            "extern crate std as rt; fn read(){ let _=rt::time::Duration::ZERO; }",
            "mod std {} use ::std::time as clock; fn read(){ let _=clock::Duration::ZERO; }",
            "mod std {pub mod time {pub struct Instant;}} fn read(){ let _=std::time::Instant; }",
        ):
            self.runtime_case("nav", {"world.rs": "mod native {" + body + "}"}, set())

    def test_simulation_rechecks_unchanged_consumers_of_reexports(self):
        base = "crates/thrum-npc/src/"
        self.snippets(warm=True)
        provider, caller = base + "clock.rs", base + "run.rs"
        self.write(base + "lib.rs", "mod clock; mod run;")
        self.write(caller, "use crate::clock::source as clock; fn read(){ clock::SystemTime::now(); }")
        local = "pub mod source { pub struct SystemTime; impl SystemTime { pub fn now(){} } }"
        for source in (local, "pub use std::time as source;", local):
            self.write(provider, source)
            for only in ([provider], [caller], None):
                sites = self.inventory(only)[1]
                self.assertEqual(sites["simulation-import"], [] if source == local else [(caller, 1)])

    def test_one_file_can_be_the_portable_fallback_and_a_test_module(self):
        base = "crates/thrum-core/src/"
        self.snippets(warm=True)
        parent, body = base + "profile/lanes.rs", base + "profile/lanes/plain.rs"
        self.write(base + "lib.rs", "mod profile;")
        self.write(base + "profile.rs", "mod lanes;")
        self.write(body, "thread_local! { static LOCAL: Cell<u8> = const { Cell::new(0) }; }")
        for cfg, live in (("test", False), ("not(target_feature=\"simd128\")", True),
                          ("all(test, windows)", False), ("any(test, windows)", True)):
            self.write(parent, f'#[cfg_attr({cfg}, path="lanes/plain.rs")] mod register; #[cfg(test)] mod plain;')
            for only in ([parent], [body], None):
                sites = self.inventory(only)[1]
                self.assertEqual(sites["runtime-registry"], [(body, 1)] if live else [], (cfg, only))

    def test_a_literal_module_path_keeps_its_production_role_and_name(self):
        body = "thread_local! { static LOCAL: Cell<u8> = const { Cell::new(0) }; }"
        for cfg, expected in (("#[cfg(test)]", set()), ("#[cfg(windows)]", {"runtime-registry"})):
            self.runtime_case("audio", {
                "lib.rs": f'{cfg} #[path="alternate.rs"] mod implementation;',
                "alternate.rs": body,
            }, expected | {"path-attribute"}, "lib.rs")

    def test_cached_bindings_recheck_changed_bodies_providers_and_corrupt_entries(self):
        base = "crates/thrum-game/src/"
        (self.root / "target").mkdir()
        provider, caller = base + "lib.rs", base + "definition.rs"
        module = "mod definition; mod host; mod data; pub use data::H;"
        self.write(provider, module)
        self.write(caller, "fn read() -> crate::H { crate::H }")
        for owner in ("data", "host"):
            self.write(base + owner + ".rs", "pub struct H;")
        self.assertFalse(self.found("module-direction", caller))
        with patch.object(shapes.rust_imports, "parse", side_effect=AssertionError):
            self.assertFalse(self.found("module-direction", caller))
        old = (self.root / provider).stat()
        self.write(provider, module.replace("use data", "use host"))
        os.utime(self.root / provider, ns=(old.st_atime_ns, old.st_mtime_ns))
        self.assertTrue(self.found("module-direction", provider))
        for kind in ("resolved", "bindings", "syntax"):
            self.write(f"target/thrum-game-{kind}.json", "corrupted")
        self.assertTrue(self.found("module-direction", provider))
        self.write(caller, "fn read() -> crate::data::H { crate::data::H }")
        self.assertFalse(self.found("module-direction", caller))
        self.write(caller, "fn read() -> crate::host::H { crate::host::H }")
        self.assertTrue(self.found("module-direction", caller))
        self.assertTrue(self.sites("module-direction"))

    def test_only_reuses_the_graph_after_parsing_changed_source_bytes(self):
        base = "crates/thrum-game/src/"
        (self.root / "target").mkdir()
        provider, caller = base + "lib.rs", base + "definition.rs"
        module = "mod definition; mod host; mod data; pub use data::H;"
        self.write(provider, module)
        self.write(caller, "fn read() -> crate::H { crate::H }")
        for owner in ("data", "host"):
            self.write(base + owner + ".rs", "pub struct H;")
        self.assertFalse(self.found("module-direction", caller))
        imports = shapes.rust_imports
        with patch.object(imports, "parse", wraps=imports.parse) as parse:
            with patch.object(imports.Crate, "bindings", side_effect=AssertionError):
                self.write(provider, module + " // same dependency")
                self.assertFalse(self.found("module-direction", provider))
                self.assertEqual(parse.call_count, 1)
        old = (self.root / provider).stat()
        self.write(provider, module.replace("use data", "use host") + " // same dependency")
        os.utime(self.root / provider, ns=(old.st_atime_ns, old.st_mtime_ns))
        self.assertTrue(self.found("module-direction", provider))
        self.write("target/thrum-game-resolved.json", "corrupt")
        self.assertTrue(self.sites("module-direction"))
        self.write(provider, module)
        self.assertFalse(self.sites("module-direction"))

    def test_rebinding_a_body_matches_a_cold_scan_including_unchanged_cycle_members(self):
        imports = shapes.rust_imports
        base = "crates/thrum-game/src/"
        files = {
            "lib.rs": "mod definition; mod host; mod run; mod presentation; pub use run::TestGame;",
            "definition.rs": "pub const A:u32=3; pub fn f()->u32 { A }",
            "host.rs": "pub const B:u32=crate::definition::A;",
            "run.rs": "pub struct TestGame; pub struct Published;",
            "presentation.rs": "pub fn draw(_: &crate::run::Published) {}",
        }
        paths = sorted(base + name for name in files)
        target = self.root / "target"
        target.mkdir()
        for name, body in files.items():
            self.write(base + name, body)

        def scan(root, only=None):
            return sorted(imports.scan(root, paths, only))

        self.assertEqual(scan(self.root), [])
        saved = (target / "thrum-game-bindings.json").read_bytes()
        # A new type from the same provider needs fresh ownership checks even
        # when both dependency graphs retain the same clean edges.
        reader = base + "presentation.rs"
        self.write(reader, "pub fn draw(\n    _: &crate::run::TestGame) {}")
        with patch.object(imports, "check_graph", side_effect=AssertionError("unchanged graph")):
            self.assertEqual(scan(self.root, [reader]), [("live-authority", reader, 2)])
            self.write(reader, files["presentation.rs"])
            self.assertEqual(scan(self.root, [reader]), [])
        files["definition.rs"] = files["definition.rs"].replace("{ A }", "{ crate::host::B }")
        files["presentation.rs"] = files["presentation.rs"].replace("crate::run::Published", "crate::TestGame")
        for name, body in files.items():
            self.write(base + name, body)
        with patch.object(imports, "syntax", side_effect=AssertionError):
            sites = scan(self.root, paths)
        self.assertEqual({rule for rule, _, _ in sites}, {"module-direction", "module-cycle", "live-authority"})
        self.assertIn(("module-cycle", base + "host.rs", 1), sites)
        with tempfile.TemporaryDirectory() as cold:
            for name, body in files.items():
                dest = Path(cold) / (base + name)
                dest.parent.mkdir(parents=True, exist_ok=True)
                dest.write_text(body)
            self.assertEqual(scan(Path(cold)), sites)
            self.assertEqual(scan(self.root), sites)
            # Adding and removing an inline module shifts host.rs and every later
            # provider. Keep the cycle through the unchanged host on both edits.
            definition = base + "definition.rs"
            for child in ("\nmod private_helper { fn f() { let _ = crate::host::B; } }", ""):
                body = files["definition.rs"] + child
                (Path(cold) / definition).write_text(body)
                self.write(definition, body)
                expected_sites = scan(Path(cold))
                with patch.object(imports, "syntax", side_effect=AssertionError):
                    self.assertEqual(scan(self.root, [definition]), expected_sites)
                self.assertIn(("module-cycle", base + "host.rs", 1), expected_sites)
        # A concurrent reader may have replaced just one cache. The older binding table
        # has no upward edge. It cannot certify the unchanged definition on the next edit.
        (target / "thrum-game-bindings.json").write_bytes(saved)
        self.write(base + "presentation.rs", "pub fn draw(_: &crate::run::Published) {}")
        expected = [site for site in sites if site[0] != "live-authority"]
        self.assertEqual(scan(self.root, [base + "presentation.rs"]), expected)
        (target / "thrum-game-providers.json").write_text("truncated")
        self.write(base + "definition.rs", "pub const A:u32=3; pub fn f()->u32 { A }")
        self.assertEqual(scan(self.root), [])

    def test_a_parse_error_preserves_the_callers_collection_policy(self):
        imports = shapes.rust_imports
        path = "crates/thrum-game/src/lib.rs"
        self.write(path, "fn {")
        enabled = imports.gc.isenabled()
        with self.assertRaisesRegex(ValueError, "unable to parse Rust syntax"):
            list(imports.scan(self.root, [path], None))
        self.assertEqual(imports.gc.isenabled(), enabled)

    def test_a_local_import_rechecks_every_edge_and_becomes_observable_on_the_next_edit(self):
        imports = shapes.rust_imports
        base = "crates/thrum-game/src/"
        self.snippets(warm=True)
        provider, caller = base + "data.rs", base + "definition.rs"
        self.write(base + "lib.rs", "mod data; mod definition; mod host; mod ids;")
        self.write(base + "host.rs", "pub struct H;")
        self.write(base + "ids.rs", "pub struct H;")
        self.write(caller, "fn read() {}")
        self.write(provider, "")
        self.assertFalse(self.found("module-direction", caller))
        with patch.object(imports, "syntax", side_effect=AssertionError):
            for source in ("host", "ids"):
                self.write(provider, f"use crate::{source}::H as X; const _: usize = size_of::<X>();")
                self.assertEqual(bool(self.found("module-direction", provider)), source == "host")
            self.write(caller, "fn read() { let _ = crate::data::X; }")
            self.assertFalse(self.found("module-direction", caller))
        # The formerly local name has an external reader. A changed provider now
        # redirects the unedited reader as well as the import itself.
        self.write(provider, "use crate::host::H as X;")
        expected = [(provider, 1), (caller, 1)]
        for only in ([provider], None):
            sites = self.inventory(only)[1]
            self.assertEqual(sorted(sites["module-direction"]), sorted(expected))

if __name__ == "__main__":
    unittest.main()
