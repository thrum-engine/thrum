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


@lru_cache(maxsize=128)
def source_bytes(text):
    return shapes.rust_imports.Sources.entry(text.encode())


@contextlib.contextmanager
def snippet_cache():
    """Give each sequence its own cold cache and fresh decoded records across edits.

    The cache integrity, mtime, untracked and deleted-file tests use real disk caches.
    """
    cache = {}
    syntax = shapes.rust_imports

    def read(path, version):
        return syntax.cache_records(version, cache[path]) if path in cache else {}

    def write(path, version, records):
        cache[path] = syntax.cache_bytes(version, records)

    with patch.object(syntax, "read_cache", read), patch.object(syntax, "write_cache", write):
        yield


class SnippetSources(shapes.rust_imports.Sources):
    """The supplied bytes are the complete tree. Never fill gaps from a previous example."""

    def get(self, path):
        if path not in self.entries:
            raise FileNotFoundError(path)
        return self.entries[path]

    def toml(self, path, *, optional=False):
        if optional and path not in self.entries:
            return {}
        return super().toml(path, optional=optional)

    def symlink(self, path):
        # The in-memory snippets only contain regular files. Link tests use the filesystem.
        return False


class Fixture(unittest.TestCase):
    inputs = None

    @classmethod
    def setUpClass(cls):
        directory = tempfile.TemporaryDirectory()
        cls.addClassCleanup(directory.cleanup)
        cls.folder = Path(directory.name).resolve()
        cls.runtime = cls.folder / "runtime"
        (cls.runtime / "target").mkdir(parents=True)
        cls.examples = cls.folder / "examples"
        cls.empty = json.dumps({"schema": 1, "rules": {
            rule: {"version": version, "files": {}} for rule, (version, *_) in shapes.RULES.items()
        }})
        cls.baseline = source_bytes(cls.empty)
        for root in (cls.examples, cls.runtime):
            (root / shapes.BASELINE).parent.mkdir(parents=True)
            (root / shapes.BASELINE).write_text(cls.empty)
        manifest = '[package]\nname = "engine"\nversion = "0.1.0"\n[lib]\ntest = false\ndoctest = false\n'
        cls.initial = {
            "crates/engine/Cargo.toml": source_bytes(manifest),
            "crates/engine/src/lib.rs": source_bytes(""),
        }

    def snippets(self, *, warm=False):
        """Use source snapshots and the empty allowance for matcher-only examples."""
        self.inputs = {}
        self.root = self.runtime if warm else self.examples
        if warm:
            self.enterContext(snippet_cache())

    @cached_property
    def root(self):
        # Disk, cache and Git fixtures always see a fresh tree with the real file inventory.
        directory = tempfile.TemporaryDirectory(dir=self.folder)
        self.addCleanup(directory.cleanup)
        root = Path(directory.name)
        for path, (_, raw) in self.initial.items():
            (root / path).parent.mkdir(parents=True, exist_ok=True)
            (root / path).write_bytes(raw)
        return root

    def write(self, path, text):
        if self.inputs is not None:
            name = Path(path).as_posix()
            # A matcher exercising a different package doesn't need the empty library.
            if name.startswith("crates/engine/") and "crates/engine/Cargo.toml" not in self.inputs:
                self.inputs.update(self.initial)
            self.inputs[name] = source_bytes(text)
        else:
            destination = self.root / path
            destination.parent.mkdir(parents=True, exist_ok=True)
            destination.write_text(text)

    def snapshot(self):
        if self.inputs is None:
            return {}
        sources = SnippetSources(self.root)
        sources.caching = self.root == self.runtime
        sources.entries[shapes.BASELINE] = self.baseline
        sources.entries.update(self.inputs)
        return {"known": sorted(self.inputs), "sources": sources}

    def inventory(self, only=None, known=None):
        snapshot = self.snapshot()
        if known is not None:
            snapshot["known"] = known
        return shapes.inventory(self.root, only, **snapshot)

    def sites(self, rule):
        return self.inventory()[1][rule]

    def pair(self, rule, bad, good, path="crates/engine/src/lib.rs"):
        self.write(path, bad)
        errors = self.found(rule, path)
        self.assertTrue(errors, (rule, bad))
        self.assertIn(f"{path}:1: {rule}:", "\n".join(errors))
        self.assertIn("patterns.md#", "\n".join(errors))
        self.write(path, good)
        self.assertEqual(self.found(rule, path), [])

    def found(self, rule, path):
        """What `./dev quick` says of one rule in one file whose baseline allows no site."""
        if self.inputs is None and not (self.root / shapes.BASELINE).is_file():
            self.write(shapes.BASELINE, self.empty)
        return [error for error in shapes.check_files(self.root, [path], **self.snapshot()) if f": {rule}: " in error]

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

    def counted(self, rule):
        return sorted({path for path, _ in self.sites(rule)})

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

    def bench_manifest(self):
        self.write("crates/engine/Cargo.toml", '[package]\nname="engine"\n[[bench]]\nname="frame"\nharness=false\n'
                   '[[bench]]\nname="valley_culling"\nharness=false\n')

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
                self.write(runner, "cargo bench -p engine --bench valley_culling\n")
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

    def runtime_case(self, crate, files, expected, changed=None):
        """One crate's guard decisions on both paths, including a warm unchanged reader."""
        prefix = f"crates/thrum-{crate}/src/"
        entries = {prefix + name: source_bytes(source) for name, source in files.items()}
        known = sorted(entries)
        changed = changed or next(reversed(files))
        with snippet_cache():
            for only in (None, [prefix + changed]):
                with self.subTest(crate=crate, files=files, only=only):
                    sources = SnippetSources(self.runtime)
                    sources.caching = True
                    sources.entries.update(entries)
                    _, sites = shapes.inventory(self.runtime, only, known, sources)
                    found = {rule for rule, hits in sites.items() if hits}
                    self.assertEqual(found, set(expected), sites)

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

    def test_a_failed_glob_lookup_and_an_indirect_live_reader_invalidate_local_reuse(self):
        base = "crates/thrum-game/src/"
        self.snippets(warm=True)
        provider, caller = base + "data.rs", base + "presentation.rs"
        self.write(base + "lib.rs", "mod data; mod presentation; mod run;")
        self.write(base + "run.rs", "pub struct TestGame; pub struct View;")
        self.write(caller, "use crate::data::*; fn draw(_: &X) {}")
        for draw, declaration in [
                ("X", ""), ("Wrapper", "pub struct Wrapper(X);"),
                ("Alias", "pub type Alias = X;")]:
            self.write(caller, "use crate::data::*; fn draw(_: &" + draw + ") {}")
            for name in (None, "TestGame", "View", "TestGame", None):
                use = f"use crate::run::{name} as X;" if name else ""
                self.write(provider, declaration + use)
                for only in ([provider], None):
                    sites = self.inventory(only)[1]
                    self.assertEqual(sites["live-authority"], [(caller, 1)] if name == "TestGame" else [])

    def test_body_bindings_do_not_rebuild_the_providers_or_hide_a_new_reference(self):
        base = "crates/thrum-game/src/"
        self.snippets(warm=True)
        changed = base + "definition.rs"
        self.write(base + "lib.rs", "mod data; mod definition; mod host;")
        self.write(base + "data.rs", "pub struct View;")
        self.write(base + "host.rs", "pub struct View;")
        self.write(changed, "fn read() {}")
        self.assertFalse(self.sites("module-direction"))  # Prime the unrelated fixture crate too.
        self.assertFalse(self.found("module-direction", changed))
        with patch.object(shapes.rust_imports.Crate, "facts", side_effect=AssertionError("full rebuild")):
            for body, refused in (("let value = 2;", False), ("let value = crate::host::View;", True), ("", False)):
                self.write(changed, "fn read() {" + body + "}")
                self.assertEqual(bool(self.found("module-direction", changed)), refused)
                self.assertEqual(bool(self.sites("module-direction")), refused)

        # Equal edge counts do not prove equal destinations. Even with the same
        # destination a prior refusal needs a new line number.
        for target, line in (("data", 2), ("host", 2), ("host", 3)):
            self.write(changed, "fn read() {" + "\n" * (line - 1) + f"let _ = crate::{target}::View; }}")
            for only in ([changed], None):
                self.assertEqual(self.inventory(only)[1]["module-direction"], [] if target == "data" else [(changed, line)])

        # A local crate alias can look like an external dependency. Only
        # successive unbound paths can reuse the same leaf's bindings.
        def read(name):
            self.write(changed, f"extern crate self as local;\nfn read() {{ let _ = {name}::host::View; }}")
            return self.inventory([changed])[1]["module-direction"]

        self.assertEqual(read("outside"), [])
        self.assertEqual(read("another"), [])
        with patch.object(shapes.rust_imports.Crate, "bindings", side_effect=AssertionError("unchanged bindings")):
            self.assertEqual(read("elsewhere"), [])
        self.assertEqual(read("local"), [(changed, 2)])
        self.assertEqual(self.sites("module-direction"), [(changed, 2)])

        # A reader with a refusal must report its current line on every edit.
        reader = base + "presentation.rs"
        for line in (1, 2, 3):
            self.write(reader, "fn show(_: &" + "\n" * (line - 1) + "TestGame) {}")
            self.assertEqual(self.inventory([reader])[1]["live-authority"], [(reader, line)])

    def test_a_local_declaration_stays_local_until_its_name_is_observed(self):
        base = "crates/thrum-game/src/"
        self.snippets(warm=True)
        provider, caller = base + "data.rs", base + "presentation.rs"
        self.write(base + "lib.rs", "mod data; mod presentation;")
        self.write(provider, "")
        self.write(caller, "fn draw() {}")
        self.assertFalse(self.found("live-authority", provider))
        with patch.object(shapes.rust_imports.Crate, "facts", side_effect=AssertionError("full rebuild")):
            self.write(provider, "pub struct Candidate;")
            self.assertFalse(self.found("live-authority", provider))
            self.write(caller, "fn draw(_: &crate::data::Candidate) {}")
            self.assertFalse(self.found("live-authority", caller))
        for code, live in (("", True), ("pub struct Candidate;", False)):
            self.write(provider, code)
            for only in ([provider], None):
                sites = self.inventory(only)[1]
                self.assertEqual(sites["live-authority"], [(caller, 1)] if live else [])

        # The child can be read explicitly or through a type alias declared in
        # the edited file. On removal the unchanged reader must release its loan.
        for declaration, ty in [("", "detail::Loan"), ("pub type Lens = detail::Loan;", "Lens")]:
            self.write(caller, f"fn draw(_: &crate::data::{ty}) {{}}")
            for child in ("", "pub mod detail { pub type Loan = crate::run::TestGame; }", ""):
                self.write(provider, declaration + child)
                for only in ([provider], None):
                    sites = self.inventory(only)[1]
                    self.assertEqual(sites["live-authority"], [(caller, 1)] if child else [])

    def test_a_renamed_store_updates_the_unchanged_process_cell(self):
        base = "crates/thrum-game/src/"
        self.snippets(warm=True)
        provider, setter = base + "run.rs", base + "host.rs"
        self.write(base + "lib.rs", "mod run; mod host;")
        self.write(provider, "pub static DATA: OnceLock<String> = OnceLock::new();")
        for slot in ("OTHER", "DATA", "OTHER"):
            self.write(setter, f"use crate::run::{slot} as KEY; fn save(key:String) {{ KEY.set(key); }}")
            for only in ([setter], None):
                sites = self.inventory(only)[1]
                self.assertEqual(sites["runtime-registry"], [(provider, 1)] if slot == "DATA" else [])

    def test_new_stores_invalidate_unchanged_process_cells_in_the_warm_graph(self):
        base = "crates/thrum-game/src/"
        self.snippets(warm=True)
        self.write(base + "lib.rs", "mod run; mod host;")
        self.write(base + "run.rs", "pub static DATA: OnceLock<String> = OnceLock::new();")
        setter = base + "host.rs"
        for code, expected in (("", False), ("let _=crate::run::DATA.set(key);", True), ("", False)):
            self.write(setter, "fn keep(key:String) {" + code + "}")
            self.assertEqual(bool(self.found("runtime-registry", setter)), expected)
            self.assertEqual(bool(self.sites("runtime-registry")), expected)

    def test_an_untracked_child_and_a_deleted_edge_change_the_warm_graph(self):
        base = "crates/thrum-game/src/run"
        parent, child = base + ".rs", base + "/item.rs"
        self.write(parent, "mod item; pub const ID: i32 = 0; fn read() -> i32 { item::part() }")
        self.write(".gitignore", "/target/\n")
        (self.root / "target").mkdir()
        subprocess.run(["git", "init", "--template=", "-q", str(self.root)], check=True)
        self.assertFalse(self.found("module-cycle", parent))

        def compare(changed, count):
            # One fresh Git listing for both decisions on the same tree.
            names = shapes.files_in(self.root)
            errors = shapes.check_files(self.root, [changed], known=names)
            self.assertEqual(sum(": module-cycle:" in line for line in errors), count)
            self.assertEqual(len(self.inventory(known=names)[1]["module-cycle"]), count)

        self.write(child, "pub fn part() -> i32 { super::ID }")
        compare(parent, 2)
        subprocess.run(["git", "-C", str(self.root), "add", child], check=True)
        (self.root / child).unlink()
        compare(child, 0)

    def test_a_file_level_test_gate_applies_even_when_the_parent_sorts_after_the_child(self):
        self.runtime_case("game", {"lib.rs": "mod definition; mod host;",
                                   "definition.rs": "#![cfg(test)] mod child;",
                                   "definition/child.rs": "use crate::host::H;",
                                   "host.rs": "pub struct H;"}, set())

    def test_game_children_choose_a_layer_and_only_their_descendants_inherit_it(self):
        modules = "mod adapters; mod session; mod screen; #[cfg(test)] mod checks {}"
        read = "mod nested { const _: Option<crate::game::adapters::MakeModels> = None; }"
        base = {
            "lib.rs": "mod game;",
            "game.rs": modules,
            "game/adapters.rs": "pub(super) struct MakeModels;",
            "game/screen.rs": read,
            "game/session.rs": "",
        }
        reject = {"module-direction"}
        self.runtime_case("game", base, set())
        self.runtime_case("game", {**base, "game/session.rs": read}, reject, "game/adapters.rs")
        for name in ("scoreboard", "frame"):
            self.runtime_case("game", {**base, "game.rs": modules + f" mod {name} {{}}"}, reject, "game.rs")
        self.runtime_case("game", {
            **base, "game.rs": modules + " mod scoreboard;", "game/scoreboard.rs": "pub(super) struct Panel;",
        }, reject, "game.rs")

    def test_ast_follows_inline_modules_declared_children_and_facade_exports(self):
        for crate, low, high in (("game", "definition", "host"), ("render", "graph", "runtime")):
            root = f"pub mod {low}; pub mod {high};"
            high_file, low_file = f"{high}.rs", f"{low}.rs"
            base = {"lib.rs": root, high_file: "pub struct H;"}
            use = f"pub fn read() -> crate::{high}::H {{ crate::{high}::H }}"
            for export, rules in [
                    (f"pub use {high}::H;", {"module-direction"}),
                    (f"pub use {high}::{{H as Alias}}; pub use Alias as H;", {"module-direction"}),
                    (f"pub use {high}::*;", {"module-direction", "module-reexport"}),
                    (f"pub(crate) use {high}::{{*}};", {"module-direction", "module-reexport"})]:
                self.runtime_case(crate, {**base, "lib.rs": root + export,
                                         low_file: "fn value() -> crate::H { crate::H }"}, rules, "lib.rs")
            self.runtime_case(crate, {**base, low_file: f"use crate::{{{high}::{{self as api}}}}; "
                        "fn draw() -> api::H { api::H }"}, {"module-direction"})
            self.runtime_case(crate, {**base, "lib.rs": f"pub mod {high}; pub mod {low} {{ {use} }}"}, {"module-direction"})
            self.runtime_case(crate, {**base, "lib.rs": root.replace(low, "helper"), "helper.rs": use}, {"module-direction"})
            self.runtime_case(crate, {**base, "lib.rs": root.replace(low, "helper"), "helper.rs": ""}, {"module-direction"})
            self.runtime_case(crate, {**base, "lib.rs": root + f"pub use {high}::*;", low_file: ""}, {"module-reexport"})
            self.runtime_case(crate, {**base, "lib.rs": root + f"pub use {high}::H;", low_file: ""}, set())
            for body, rules in [("super::N", {"module-cycle"}), ("1", set())]:
                parent = "mod child; pub const N:u32 = 1; pub fn token() -> u32 { child::code() }"
                child = f"pub fn code() -> u32 {{ {body} }}"
                self.runtime_case(crate, {**base, low_file: parent, f"{low}/child.rs": child}, rules, low_file)
                inline = parent.replace("mod child;", "mod child { " + child + " }")
                self.runtime_case(crate, {**base, low_file: inline}, rules)

    def test_timing_reads_attribution_values_in_one_direction(self):
        files = {"lib.rs": "mod attribution; mod timing;", "attribution.rs": "pub struct Kind;",
                 "timing.rs": "use crate::attribution::Kind;"}
        self.runtime_case("render", files, set())
        files.update({"attribution.rs": "use crate::timing::Pass;", "timing.rs": "pub struct Pass;"})
        self.runtime_case("render", files, {"module-direction"})

    def test_macro_array_lengths_consume_the_named_provider(self):
        files = {"lib.rs": "mod records; mod synthetic; mod shader_constants;",
                 "records.rs": "records! { list: [Entry; crate::synthetic::COUNT] }",
                 "synthetic.rs": "pub const COUNT: usize = 1;",
                 "shader_constants.rs": "pub const COUNT: usize = 1;"}
        self.runtime_case("render", files, {"module-direction"}, "records.rs")
        # A low provider does not make the reader's explicit upward reference disappear.
        files["synthetic.rs"] = "pub use crate::shader_constants::COUNT;"
        self.runtime_case("render", files, {"module-direction"}, "synthetic.rs")
        files["records.rs"] = "records! { list: [Entry; crate::shader_constants::COUNT] }"
        self.runtime_case("render", files, set(), "records.rs")
        files["lib.rs"] += " mod abi;"
        files["abi.rs"] = "pub const COUNT: usize = 1;"
        files["shader_constants.rs"] = "pub use crate::abi::COUNT;"
        self.runtime_case("render", files, set(), "shader_constants.rs")
        files["synthetic.rs"] = "pub const COUNT: usize = 1;"
        files["shader_constants.rs"] = "pub use crate::synthetic::COUNT;"
        self.runtime_case("render", files, {"module-direction"}, "shader_constants.rs")

    def test_every_production_configuration_reaches_the_import_guard(self):
        for crate, low, high in (("game", "definition", "host"), ("render", "graph", "runtime")):
            parent = f"{low}.rs"
            files = {"lib.rs": f"mod {low}; mod {high};", f"{high}.rs": "pub struct H;",
                     f"{low}/draw_tests.rs": f"use crate::{high}::H;"}
            for attr, production in (
                    ("", True),
                    ("#[cfg(test)]", False),
                    ('#[cfg(all(feature="play", test))]', False),
                    ("#[cfg(not(not(test)))]", False),
                    ('#[cfg(any(test, feature="play"))]', True),
                    ("#[cfg(not(test))]", True),
                    ("#[cfg_attr(not(test), cfg(test))]", False),
                    ("#[cfg(test)] mod draw_tests; #[cfg(not(test))]", True)):
                self.runtime_case(crate, {**files, parent: attr + " mod draw_tests;"},
                                  {"module-direction"} if production else set())
            for attr, expected in (("#[cfg(test)]", set()), ("#[cfg(not(test))]", {"module-direction"})):
                self.runtime_case(crate, {"lib.rs": f"mod {low}; mod {high};", f"{high}.rs": "pub struct H;",
                    parent: f"{attr} fn use_it() {{ let _ = crate::{high}::H; }}"}, expected)

    def test_live_authority_follows_aliases_and_impls_in_presenters_and_bot_turns(self):
        for owner in ("presentation", "presentation/paint", "game/screen/presentation", "host/extract",
                      "playtest/bot", "game/session/playtest/turn"):
            for snippet in ("impl crate::TestGame { fn paint(&mut self) {} }",
                            "use crate::{TestGame as Client}; fn paint(_: &mut Client) {}",
                            "use crate::TestGame as Client; type Runner = Client; impl Runner {}",
                            "type Reader<'a> = &'a crate::TestGame; fn paint(_: Reader<'_>) {}",
                            "fn paint(_: &crate::RunSession) {}",
                            "fn paint(_: &crate::WorldRun) {}"):
                self.runtime_case("game", {f"{owner}.rs": snippet}, {"live-authority"})
            self.runtime_case("game", {f"{owner}.rs": "fn paint(_: &PublishedView, _: &mut FrameDriver) {}"}, set())
        base = {"lib.rs": "mod game; mod presentation; pub use game::{TestGame as Alias};",
                "game.rs": "pub struct TestGame;", "presentation.rs": "impl crate::Alias {}"}
        self.runtime_case("game", base, {"live-authority"}, "lib.rs")
        self.runtime_case("game", {"lib.rs": "mod presentation { impl crate::TestGame {} }"}, {"live-authority"})
        self.runtime_case("game", {"playtest.rs": "fn bot(_: impl FnMut(&mut TestGame)) {} "
                           "fn turn(_: impl FnMut(BotTurn<'_>)) {}"}, set())

    def test_figure_callbacks_cannot_obtain_all_viewers(self):
        for handle in ("presentation::driver::FrameDriver", "presentation::Presentation", "frame::ViewerScreen"):
            for snippet in ("impl crate::" + handle + " {}",
                            "use crate::" + handle + " as All; fn draw(_: &mut All) {}"):
                self.runtime_case("game", {"game/figures/driver.rs": snippet}, {"live-authority"})
        self.runtime_case("game", {"game/figures.rs": "pub struct FigureFrame;",
                                   "game/figures/driver.rs": "impl super::FigureFrame {}"}, set())
        self.runtime_case("game", {"game/figures.rs": "struct Data; fn draw(_: &Data) {}",
                                   "game/host/screen.rs": "fn start(_: &crate::presentation::Presentation) {}"}, set())
        # A local declaration is distinct from the identically named screen owner.
        self.runtime_case("game", {"game/figures.rs": "struct Presentation; fn show(_: &Presentation) {}"}, set())

    def test_only_the_session_can_give_the_run_its_commit_policy(self):
        records = "pub struct CommitPolicy { pub checkpoints: bool } pub struct TripOutputs;"
        for owner in ("game/host/screen", "game/play", "game/host/matches"):
            for snippet in ("fn bad() { let _ = crate::runtime::CommitPolicy { checkpoints: true }; }",
                            "use crate::runtime::{CommitPolicy as Policy}; fn pick(_: Policy) {}",
                            "fn forged() { let _ = crate::runtime::TripOutputs::default(); }"):
                self.runtime_case("game", {"runtime.rs": records, owner + ".rs": snippet}, {"tick-authority"})
        for owner in ("game/session", "game/session/advance", "run"):
            self.runtime_case("game", {"runtime.rs": records, owner + ".rs": "fn ok(_: crate::runtime::CommitPolicy) {}"}, set())
        self.runtime_case("game", {"game/host.rs": "struct CommitPolicy; fn ok(_: CommitPolicy) {}"}, set())
        # Moving the alias in the producer must recheck the existing reader.
        for value, expected in (("Event", set()), ("CommitPolicy", {"tick-authority"})):
            self.runtime_case("game", {"runtime.rs": records + f"pub struct Event; pub type Data = {value};",
                                       "game/host.rs": "fn show(_: &crate::runtime::Data) {}"}, expected, "runtime.rs")

    def test_authority_follows_provider_edits_without_forbidding_unrelated_names(self):
        for kind, expected in (("PublicationStamp", set()), ("TripOutputs", {"tick-authority"})):
            record = f"#[derive(Default)] pub struct {kind};"
            for provider in (f"pub use self::{kind} as Selected;", f"pub type Selected = {kind};"):
                for body in ("fn use_it(_: crate::runtime::Selected) {}",
                             "fn use_it() { let _ = crate::runtime::Selected::default(); }"):
                    self.runtime_case("game", {"runtime.rs": record + provider, "game/host.rs": body},
                                      expected, "runtime.rs")
        for field, expected in (("Pose", set()), ("ViewerScreen", {"live-authority"})):
            self.runtime_case("game", {"frame.rs": f"pub struct {field}; pub struct Data(Box<{field}>);",
                                       "game/figures/pose.rs": "fn use_it(_: crate::frame::Data) {}"},
                              expected, "frame.rs")
        self.runtime_case("game", {"game/figures.rs": "fn see(_: &crate::game::multiplayer::prediction::Presentation) {}"},
                          set())
        self.runtime_case("game", {"runtime.rs": "pub struct TripOutputs;",
                                   "game/host.rs": "fn go(){use crate::runtime::TripOutputs as T;let _ = T::default();}"},
                          {"tick-authority"})

    def test_changed_policy_alias_rechecks_the_existing_constructor(self):
        self.snippets(warm=True)
        reader = "crates/thrum-game/src/game/host.rs"
        provider = "crates/thrum-game/src/runtime.rs"
        self.write(reader, "fn read() { let _ = crate::runtime::Selected::default(); }")
        for kind in ("Page", "TripOutputs", "Page"):
            self.write(provider, "#[derive(Default)] pub struct Page; #[derive(Default)] pub struct TripOutputs; "
                       f"pub type Selected = {kind};")
            sites = self.inventory([provider])[1]["tick-authority"]
            self.assertEqual(sites, [(reader, 1)] if kind == "TripOutputs" else [])

    def test_every_frame_consumer_takes_a_publication(self):
        for module in ("frame", "frame/labels", "game/screen", "game/figures/driver", "game/adapters", "sketch", "sound"):
            with self.subTest(module=module):
                self.runtime_case("game", {module + ".rs": "impl crate::game::TestGame {}"},
                                  {"live-authority"})
                self.runtime_case("game", {module + ".rs": "type S = crate::game::session::RunSession; fn show(_: &S) {}"},
                                  {"live-authority"})
                for kind, expected in (("PublicationPage", set()), ("WorldRun", {"live-authority"})):
                    files = {"run.rs": f"pub struct {kind}; pub struct Scene(pub {kind});",
                             module + ".rs": "fn show(_: &crate::run::Scene) {}"}
                    self.runtime_case("game", files, expected, "run.rs")
        # Host adapters can drive a frame. A cutscene called frame is still game policy.
        for module in ("game/host/screen", "game/host/frame"):
            self.runtime_case("game", {module + ".rs": "impl crate::game::TestGame {}"}, set())

    def test_readers_can_receive_rules_but_cannot_recover_the_live_game(self):
        for module in ("presentation", "playtest/turn"):
            for stored, expected in [
                    ("pub struct Part(pub TestGame); pub struct Loan(pub Part);", True),
                    ("pub enum Loan { InUse(Box<Loan>), Live(TestGame) }", True),
                    ("pub struct Loan(pub fn() -> TestGame);", True),
                    ("type Get = dyn Fn() -> TestGame; pub struct Loan(pub Box<Get>);", True),
                    ("type Rule = dyn Fn(&mut TestGame); pub struct Loan(pub Box<Rule>);", False),
                    ("pub struct Loan(pub fn(&mut TestGame));", False),
                    ("pub struct Candidate(pub u32); pub struct Loan(pub Candidate);", False),
                    ("pub struct Loan { pub page: u32, #[cfg(test)] pub trial: TestGame }", False)]:
                files = {"game.rs": "pub struct TestGame; " + stored,
                         module + ".rs": "fn read(_: crate::game::Loan) {}"}
                self.runtime_case("game", files, {"live-authority"} if expected else set(), "game.rs")

    def test_reader_rechecks_a_provider_edit_even_when_the_signature_does_not_change(self):
        base = "crates/thrum-game/src/"
        self.snippets(warm=True)
        reader = base + "presentation.rs"
        provider = base + "game.rs"
        self.write(reader, "fn read(_: crate::game::Loan) {}")
        for field in ("Page", "TestGame", "Page"):
            self.write(provider, f"pub struct TestGame; pub struct Page; pub struct Loan(pub {field});")
            sites = self.inventory([provider])[1]["live-authority"]
            self.assertEqual({p for p, _ in sites}, {reader} if field == "TestGame" else set())

    def test_registry_aliases_and_immutable_or_lock_only_statics(self):
        for decl in ("static S: Mutex<Vec<u8>> = Mutex::new(Vec::new());",
                     "static S: LazyLock<RwLock<Run>> = LazyLock::new(make);",
                     "use std::sync::{Mutex as L}; type Book = L<Vec<u32>>; static S: Book = make();",
                     "use std::{sync::{LazyLock as Once, RwLock as Lock}}; static S: Once<Lock<Map>> = make();",
                     "use std::cell::Cell as Slot; static S: Slot<bool> = make();",
                     "use std::{thread_local as slot}; slot! { static T: u8 = 0; }",
                     "static mut S: u8 = 0;"):
            self.runtime_case("audio", {"draw_tests.rs": decl}, {"runtime-registry"})
        files = {"lib.rs": "mod live; use std::sync::Mutex as Gate;",
                 "live.rs": "static S: super::Gate<Vec<()>> = make();"}
        self.runtime_case("audio", files, {"runtime-registry"}, "lib.rs")
        for decl in ("static S: OnceLock<&str> = OnceLock::new();",
                     "static S: LazyLock<Vec<u32>> = LazyLock::new(make);",
                     "static S: Mutex<()> = Mutex::new(());",
                     "use std::sync::Mutex as Gate; static S: Gate<()> = Gate::new(());",
                     "#[cfg(test)] fn probe() { static S: Mutex<u8> = make(); }"):
            self.runtime_case("audio", {"live.rs": decl}, set())


    def test_no_session_input_can_initialize_a_process_cell(self):
        static = "static CELL: std::sync::OnceLock<String> = std::sync::OnceLock::new(); "
        for decl in (
                "static FOLDER: OnceLock<PathBuf> = OnceLock::new(); "
                "fn keep_in(folder:&Path) { let _ = FOLDER.set(folder.to_owned()); }",
                static + "fn init(s: &str) { CELL.get_or_init(|| s.to_owned()); }",
                static + "fn init(s: String) { assert!(CELL.set(s).is_ok()); }",
                static + "fn init(s: String) { let a = &CELL; debug_assert!(OnceLock::set(a,s).is_ok()); }",
                static + "fn init(s:&str){let v=s;let dest=&CELL;let _=dest.set(v.to_owned());}",
                static + "impl Run { fn publish(&self) { let _=CELL.set(self.name.clone()); } }",
                static + 'fn save(s:String){CELL.get_or_init(move || format!("{s}"));}',
                "use std::sync::{OnceLock as Store}; type Entry=Store<String>; static A:Entry=Store::new();"
                "fn save(s:String) { let _=Store::set(&A,s); }",
                "fn store(s:String) {" + static + "let _=CELL.try_insert(s);}",
                "fn store(s:String) { static CELL: once_cell::sync::OnceCell<String> = make();"
                "let _=CELL.get_or_try_init(|| Ok(s)); }"):
            self.runtime_case("audio", {"lib.rs": decl}, {"runtime-registry"})
        files = {"lib.rs": "mod values; use values::DATA as HERE; fn save(s:String){let _=HERE.set(s);}",
                 "values.rs": "pub static DATA: std::sync::OnceLock<String> = std::sync::OnceLock::new();"}
        for changed in files:
            self.runtime_case("audio", files, {"runtime-registry"}, changed)
        for decl in (
                static + 'fn load() { CELL.get_or_init(|| "always".to_owned()); }',
                static + "fn load(s:String) { let _=CELL.get(); log(s); }",
                static + "#[cfg(test)] fn check(v:String) { CELL.set(v).unwrap(); }",
                static + "fn put(local:&Run,s:String) { local.slot.set(s).unwrap(); }",
                "struct Run { slot: OnceLock<String> } impl Run { fn start(&self,path:String) {"
                "self.slot.set(path).unwrap();} }",
                "static START: OnceLock<fn()->X> = OnceLock::new(); fn install(f:fn()->X){let _=START.set(f);}",
                "static SHELL: OnceLock<Proxy> = OnceLock::new(); fn run(game:Game){"
                "let event_loop=create(); SHELL.set(event_loop.proxy()).unwrap(); start(game); }"):
            self.runtime_case("audio", {"lib.rs": decl}, set())

    def test_a_selector_cannot_store_a_session_inside_an_enum(self):
        for variants, expected in (("Direct, Parallel", set()), ("Direct, Run(PathBuf)", {"runtime-registry"}),
                                   ("Direct, Value { name: String }", {"runtime-registry"}),
                                   ('Direct, #[cfg(feature="a")] Hold(u32)', {"runtime-registry"})):
            files = {"modes.rs": "pub enum Mode {" + variants + "}",
                     "lib.rs": "mod modes; use modes::Mode as Arm; "
                     "static SETTING: OnceLock<Option<Arm>> = OnceLock::new();"
                     "fn install(arm:Arm) { SETTING.get_or_init(|| Some(arm)); }"}
            self.runtime_case("audio", files, expected, "modes.rs")
        # A collection of fieldless choices is arbitrary data.
        self.runtime_case("audio", {"lib.rs": "enum Mode { Direct, Parallel }"
            "static TABLE:OnceLock<Vec<Mode>>=make();fn save(data:Vec<Mode>){let _=TABLE.set(data);}"},
            {"runtime-registry"})

    def test_a_bounded_scheduler_cannot_hide_a_dynamic_registry(self):
        for state, rules in (("[Option<Task>;2]", set()), ("Book<u64, Task>", {"runtime-registry"}),
                             ("std::collections::BTreeMap<Key,Task>", {"runtime-registry"}),
                             ("std::collections::HashSet<Task>", {"runtime-registry"})):
            files = {"lib.rs": "mod slots; use slots::Jobs; struct Pool { calls: Jobs, ready: Condvar } "
                     "static POOL:Pool=Pool::new();",
                     "slots.rs": "use std::collections::{HashMap as Book}; "
                     "type Slots = " + state + "; pub struct Jobs(std::sync::Mutex<Slots>);"}
            self.runtime_case("audio", files, rules, "slots.rs")

    def test_a_closed_initializer_computes_its_own_values(self):
        head = "static TABLE:OnceLock<Vec<usize>>=make();fn table(count:usize){TABLE.get_or_init(||"
        for body,expected in (("{let count=1; vec![count]}", set()), ("(0..3).map(|count|count).collect()", set()),
                              ("{let count=count+1; vec![count]}", {"runtime-registry"}),
                              ("{let _=format!(\"count\");vec![]}", set())):
            self.runtime_case("audio", {"lib.rs": head + body + ");}"}, expected)

    def test_persistent_storage_follows_the_fields_inside_a_static(self):
        for lock, rules in (("Lock<Vec<()>>", {"runtime-registry"}), ("Lock<()>", set()), ("Vec<u8>", set())):
            files = {"lib.rs": "mod fields; use fields::Record as Entry; static DATA: LazyLock<Entry>=make();",
                     "fields.rs": "use std::sync::Mutex as Lock; pub struct Record(Inner); "
                     "struct Inner { table: " + lock + ", #[cfg(test)] capture: Lock<String> }"}
            self.runtime_case("audio", files, rules, "fields.rs")
        self.runtime_case("audio", {"lib.rs": "struct Record(OnceLock<Mutex<Map>>); "
                          "static TABLE:OnceLock<Record>=make();"}, {"runtime-registry"})

    def test_aliases_and_private_globs_reach_the_named_provider(self):
        for crate, low, high in (("game", "definition", "host"), ("render", "graph", "runtime")):
            root = f"mod {low}; mod {high};"
            files = {f"{low}.rs": "use sdk::H;", f"{high}.rs": "pub struct H;"}
            for dst, expected in ((high, {"module-direction"}), (low, set())):
                self.runtime_case(crate, {**files,
                    "lib.rs": f"extern crate self as sdk; {root} pub use {dst}::H;",
                    low + ".rs": "pub struct H; fn read() -> sdk::H { sdk::H }"}, expected, "lib.rs")
            self.runtime_case(crate, {**files, "lib.rs": root, low + ".rs":
                f"extern crate self as sdk; fn read() -> sdk::{high}::H {{ sdk::{high}::H }}"},
                {"module-direction"})
            bridge = "play" if crate == "game" else "present"
            self.runtime_case(crate, {**files,
                "lib.rs": f"{root} mod {bridge} {{ pub use crate::{high}::*; }} use {bridge}::*;",
                low + ".rs": "use crate::H;"}, {"module-direction", "module-reexport"})
            # The private globs also need to terminate when following an unknown name.
            self.runtime_case(crate, {"lib.rs": f"mod {low};", low + ".rs":
                "mod a { use super::b::*; type A = Unknown; } mod b { use super::a::*; }"},
                {"module-cycle"})

    def test_inline_and_file_variants_cannot_hide_or_revive_each_other(self):
        files = {"host.rs": "pub struct H;", "definition.rs": "#![cfg(test)]"}
        self.runtime_case("game", {**files, "lib.rs":
            "mod host; #[cfg(unix)] mod definition; #[cfg(not(unix))] mod definition { use crate::host::H; }"},
            {"module-direction"})
        self.runtime_case("game", {"lib.rs":
            "mod host; #[cfg(test)] mod definition; #[cfg(not(test))] mod definition {}",
            "host.rs": "pub struct H;", "definition.rs": "use crate::host::H;"}, set())
        for cfg, expected in (("test", set()), ("not(test)", {"module-direction"})):
            attr = f"#[cfg({cfg})]"
            for body in ("enum E { ATTR Item(crate::host::H), Other }",
                         "fn f(ATTR _: crate::host::H) {}",
                         "fn f() { match true { ATTR true => { let _ = crate::host::H; }, _ => () } }",
                         "fn f() { let _ = Row { ATTR h: crate::host::H }; }"):
                self.runtime_case("game", {"lib.rs":"mod definition; mod host;", "host.rs":"pub struct H;",
                    "definition.rs":body.replace("ATTR", attr)}, expected)
        self.runtime_case("game", {"lib.rs": '#[cfg_attr(unix, path = "host.rs")] mod definition;',
                                   "host.rs": "pub struct H;"}, {"path-attribute"})

    def test_a_bot_turn_only_borrows_a_published_view_in_a_mixed_module(self):
        legacy = "fn bot(_: impl FnMut(&mut TestGame)) {} "
        for snippet in ("fn turn(_: impl FnMut(&mut Client)) {}",
                        "impl Playtest { fn turn(&self, _: &mut Client) {} }",
                        "enum Bot { Legacy(fn(&mut TestGame)), Turn(fn(&mut Client)) }",
                        "struct BotTurn<'a> { live: &'a Client }",
                        "use crate::BotTurn as Observe; impl Observe { fn get(&self, _: &Client) {} }"):
            self.runtime_case("game", {"playtest.rs": "use crate::TestGame as Client; " + legacy + snippet},
                              {"live-authority"})
            self.runtime_case("game", {"playtest.rs": "use crate::PublishedView as Client; " + legacy + snippet},
                              set())
        self.runtime_case("game", {"presentation.rs":
            "use crate::runtime::{Candidate as InFlight}; fn draw(_: &InFlight) {}"}, {"live-authority"})

    def test_a_schema_is_independent_of_module_paths_within_macro_arguments(self):
        for source in ('concat!(module_path!(), "::Score")', 'std::any::type_name::<Score>()', 'full::<Score>()'):
            self.runtime_case("game", {"data.rs": "use std::any::type_name as full; "
                "impl Data for Score { const SCHEMA: &str = " + source + "; }"}, {"engine-schema"})
        self.runtime_case("game", {"data.rs": 'impl Data for Score { const SCHEMA: &str = "module_path!()"; }'},
                          set())

    def test_a_static_cannot_claim_the_precompile_collection_by_name(self):
        for declaration in ("static REGISTRY: Mutex<Session> = make();",
                            "static mut REGISTRY: LazyLock<Mutex<Registry>> = make();",
                            "thread_local! { static REGISTRY: Cell<u8> = make(); }"):
            self.runtime_case("game", {"library.rs": declaration}, {"runtime-registry"})
        self.runtime_case("game", {"library.rs": "static REGISTRY: LazyLock<Mutex<Registry>> = make();"}, set())
        self.runtime_case("audio", {"lib.rs": "mod turns; use std::thread_local as slot;",
            "turns.rs": "use super::slot as own; wrapper!(own! { static DATA: u32 = 0; });"},
            {"runtime-registry"}, "lib.rs")

    def test_production_shader_checks_follow_cfg_across_test_looking_paths(self):
        code = ('const WGSL: &str = "struct ViewRecord { x: f32 }"; '
                'fn draw() { let _ = shader.contains("fn light"); let _ = shader.replace("x","y"); }')
        for alternative, rules in (("", set()), ("#[cfg(not(test))] mod draw_tests;",
                {"shader-sniff", "shader-text-edit", "shader-record"})):
            self.runtime_case("render", {"lib.rs":"mod graph;",
                "graph.rs":"#[cfg(test)] mod draw_tests; " + alternative, "graph/draw_tests.rs":code}, rules)

    def test_unchanged_local_matches_use_the_source_digest_and_one_root_per_package(self):
        (self.root / "target").mkdir()
        clean = "crates/engine/build.rs"
        self.write(clean, "// clean\r\n")
        for stem in ("one", "two"):
            self.write(f"crates/engine/src/{stem}.rs", f'const A: &str = include_str!("{stem}");')
        self.assertEqual(self.sites("package-reach"), [])
        sources = shapes.rust_imports.Sources(self.root)
        resolved, resolve, text = [], Path.resolve, sources.text

        def resolving(path):
            resolved.append(path)
            return resolve(path)

        def reading(path, **options):
            self.assertNotEqual(clean, path)
            return text(path, **options)

        with patch.object(sources, "text", reading), patch.object(Path, "resolve", resolving):
            self.assertEqual(shapes.inventory(self.root, sources=sources)[1]["package-reach"], [])
        self.assertEqual(resolved.count(self.root / "crates/engine"), 1)
        for stem in ("one", "two"):
            self.assertIn(self.root / f"crates/engine/src/{stem}", resolved)
        self.write(clean, "// clean\r\n#[allow(x)]")
        self.assertEqual(self.sites("lint-suppression"), [(clean, 2)])

    def test_cached_matches_recheck_role_child_tests_and_include_destinations(self):
        (self.root / "target").mkdir()
        base = "crates/engine/src/"
        self.write(base + "lib.rs", "#[cfg(windows)] mod os;")
        self.write(base + "os.rs", "fn check() {}")
        nested = base + "nested/lib.rs"
        self.write(nested, 'const TEXT: &str = include_str!("../note");')
        self.write(base + "note", "in")
        self.write("crates/thrum-render/src/graph.rs", "#[cfg(test)] mod inspect;")
        source = "crates/thrum-render/src/graph/inspect.rs"
        self.write(source, 'fn draw() { shader.contains("fn light"); }')
        self.assertFalse(self.sites("shader-sniff"))
        with patch.object(shape_matchers, "local_sites", side_effect=AssertionError):
            self.assertFalse(self.sites("whole-file-gpu-gate"))
            self.assertFalse(self.sites("package-reach"))
        self.write(base + "os.rs", "#[test] fn check() {}")
        self.write("crates/thrum-render/src/graph.rs", "mod inspect;")
        # A new owner changes the allowed reach of an untouched include.
        self.write(base + "nested/Cargo.toml", '[package]\nname = "nested"\n')
        for rule, expected in (("shader-sniff", source), ("whole-file-gpu-gate", base + "lib.rs"),
                               ("package-reach", nested)):
            self.assertEqual(self.counted(rule), [expected])
        self.write("target/source-shapes.json", "interrupted")
        self.assertEqual(self.counted("shader-sniff"), [source])

    def test_a_warm_shader_read_uses_its_bytes_and_brackets_every_nested_expression(self):
        (self.root / "target").mkdir()
        path = "crates/thrum-render/src/paint.wgsl"
        bad = "let a = call(0, v[mask & n + 3], (x << 1 + y));"
        good = "let a = call(0, v[mask&(n + 3)], (x <<(1+y))); "
        self.write(path, bad)
        old = (self.root / path).stat()
        self.assertEqual(self.sites("shader-brackets"), [(path, 1), (path, 1)])
        self.write(path, good.ljust(len(bad)))
        os.utime(self.root / path, ns=(old.st_atime_ns, old.st_mtime_ns))
        self.assertFalse(self.sites("shader-brackets"))
        self.write(path, bad)
        self.assertTrue(self.found("shader-brackets", path))

    def test_table_cannot_inherit_a_new_default_hook_on_either_side_of_a_quick_edit(self):
        self.snippets()
        api = "crates/thrum-render/src/contribution.rs"
        table = "crates/thrum-render/src/contribution/list.rs"
        self.write(api, "pub trait FeatureDraw { fn draw(&self) {} fn pick(&self) {} }")
        self.write(table, "impl FeatureDraw for FeatureTable { fn draw(&self) {} /* fn pick(&self) {} */ }"
                          "impl FeatureDraw for Probe { fn pick(&self) {} }")
        for changed in (api, table):
            self.assertTrue(self.found("feature-forwarding", changed))
        self.write(table, "impl crate::contribution::FeatureDraw for FeatureTable { fn draw(&self) {} fn pick(&self) {} }")
        self.assertEqual(self.found("feature-forwarding", table), [])

    def test_forwarding_follows_a_protocol_out_of_its_reexport(self):
        self.snippets()
        src = "crates/thrum-render/src/"
        facade, api, table = [src + f for f in ("contribution.rs", "features/entry.rs", "contribution/list.rs")]
        self.write(facade, "pub use crate::features::entry::FeatureDraw;")
        self.write(api, "pub trait FeatureDraw { fn draw(&self) {} fn pick(&self) {} }")
        self.write(table, "impl FeatureDraw for FeatureTable { fn draw(&self) { fn pick() {} } }")
        for changed in (api, table, facade):
            self.assertIn(f"{api}:1: feature-forwarding:", " ".join(self.found("feature-forwarding", changed)))
        self.assertEqual(self.inventory()[1]["feature-forwarding"], [(api, 1)])
        self.write(table, "impl crate::FeatureDraw for FeatureTable { fn draw(&self) {} fn pick(&self) {} }")
        self.assertFalse(self.found("feature-forwarding", table))
        self.write(api, "pub use crate::passes::FeatureDraw;")
        self.assertTrue(self.found("feature-forwarding", api), "a missing protocol cannot disable this wall")
        moved = src + "passes.rs"
        self.write(moved, "pub trait FeatureDraw { fn draw(&self) {} fn pick(&self) {} }")
        self.assertFalse(self.found("feature-forwarding", moved))
        self.write(moved, "pub trait FeatureDraw { fn draw(&self) {} fn pick(&self) {} fn trace(&self) {} }")
        self.assertTrue(self.found("feature-forwarding", moved))

    def check_forwarding(self, site, *changed):
        rule = "feature-forwarding"
        with self.subTest(full=True, expected=site):
            self.assertEqual(self.sites(rule), [(site, 1)] if site else [])
        for path in changed:
            with self.subTest(only=path, expected=site):
                errors = self.found(rule, path)
                if site:
                    self.assertIn(f"{site}:1: {rule}:", " ".join(errors))
                else:
                    self.assertEqual(errors, [])

    def test_feature_forwarding_uses_the_declaring_modules_test_condition(self):
        self.snippets()
        src = "crates/thrum-render/src/"
        root, owner, api, helper = [src + f for f in (
            "lib.rs", "features.rs", "features/draw_tests.rs", "features/helper.rs")]
        self.write(root, "mod features;")
        self.write(owner, '#[cfg(any(test, feature = "draw"))] mod draw_tests; #[cfg(test)] mod helper;')
        self.write(helper, "trait FeatureHelper { fn helper(&self) {} }")
        hooks = "trait FeatureDraw { fn draw(&self) {} fn pick(&self) {} }\nstruct FeatureTable;\n"
        table = "impl FeatureDraw for FeatureTable { fn draw(&self) {}"
        self.write(api, hooks + table + " }")
        self.check_forwarding(api, api, owner)
        self.write(api, hooks + table + " fn pick(&self) {} }")
        self.check_forwarding(None, helper)
        self.write(owner, '#[cfg(test)] mod draw_tests; mod helper;')
        self.check_forwarding(helper, owner)

    def test_the_forwarder_becoming_test_only_still_checks_the_live_protocol(self):
        self.snippets()
        src = "crates/thrum-render/src/"
        root, api, table = [src + f for f in ("lib.rs", "features.rs", "features/forward_tests.rs")]
        self.write(root, "mod features;")
        self.write(api, "trait FeatureDraw { fn draw(&self) {} } struct FeatureTable; mod forward_tests;")
        body = "impl super::FeatureDraw for super::FeatureTable { fn draw(&self) {} }"
        self.write(table, body)
        self.check_forwarding(None, table)
        self.write(table, "#![cfg(test)]\n" + body)
        self.check_forwarding(api, table)

    def test_view_state_and_blanket_can_move_independently_of_the_table(self):
        self.snippets()
        src = "crates/thrum-render/src/"
        view, erased, table = [src + f for f in ("features/view_state.rs", "features/erased.rs", "contribution/list.rs")]
        self.write(view, "trait RenderFeature { fn create_view(&self) {} } "
                         "trait FeatureViews { fn camera_storage(&self) {} }")
        self.write(erased, "impl<F: RenderFeature> FeatureViews for F { fn camera_storage(&self) {} }")
        self.write(table, "impl RenderFeature for FeatureTable { fn create_view(&self) {} }")
        self.assertFalse(self.found("feature-forwarding", view))
        self.write(erased, "impl<F: RenderFeature> FeatureViews for F {}")
        for changed in (view, erased, table):
            self.assertIn(f"{view}:1: feature-forwarding:", " ".join(self.found("feature-forwarding", changed)))

    def test_production_and_erased_view_hooks_both_need_forwarding(self):
        self.snippets()
        api = "crates/thrum-render/src/contribution.rs"
        table = "crates/thrum-render/src/contribution/list.rs"
        traits = ("trait RenderFeature { fn create_view(&self) {} }"
                  "trait FeatureViews { fn camera_storage(&self) {} }")
        blanket = "impl<F: RenderFeature> FeatureViews for F { fn camera_storage(&self) {} }"
        self.write(api, traits + blanket)
        self.write(table, "impl RenderFeature for FeatureTable {}")
        self.assertTrue(self.found("feature-forwarding", table))
        self.write(table, "impl RenderFeature for FeatureTable { fn create_view(&self) {} }")
        self.assertEqual(self.found("feature-forwarding", api), [])
        self.write(api, traits + blanket.replace("camera_storage", "another_name"))
        self.assertTrue(self.found("feature-forwarding", api))

    def test_engine_schemas_survive_module_moves_and_have_a_single_owner(self):
        self.snippets()
        root = "crates/thrum-game/src/"
        file = root + "profile.rs"
        name = '#[thrum_schema("thrum::Seat", "players")]'
        item = "#[derive(crate::Component, Copy)] pub struct Seat(pub u8);"
        stable = item.replace(" pub struct", f" {name} pub struct")
        self.pair("engine-schema", item, stable, file)
        self.pair("engine-schema", item + " // " + name, stable, file)
        self.pair("engine-schema", stable.replace("thrum::Seat", "thrum::src::Seat"), stable, file)
        self.pair("engine-schema", stable.replace("pub struct", "pub(crate) struct"),
                  stable.replace("pub struct", "pub(crate) struct").replace("thrum::Seat", "thrum::__internal::player::Seat"), file)
        self.pair("engine-schema", "impl Data for Seat { const SCHEMA: &str = module_path!(); }",
                  'impl Data for Seat { const SCHEMA: &str = "thrum::Seat"; }', file)
        self.write(file, stable)
        self.write(root + "lib.rs", "#[cfg(test)] mod witness;")
        self.write(root + "witness.rs", item)
        self.assertEqual(self.found("engine-schema", file), [])
        self.write(root + "second.rs", stable)
        self.assertTrue(self.found("engine-schema", file))
        self.write(root + "second.rs", "")
        self.write(root + "lib.rs", "mod witness;")
        self.assertTrue(self.found("engine-schema", file))

    def test_parser_reports_every_required_field_decision(self):
        # A new owner or method can otherwise fall between the Rust visitor and Python policy.
        self.snippets()
        path = "crates/thrum-game/src/game/session/controls.rs"
        methods = [f"impl {owner} {{ fn {job}(&mut self) {{}} }}"
                   for owner, jobs in shapes.rust_imports.CODECS.items() for job in sorted(jobs)]
        self.write(path, "\n".join(methods))
        reported = set(self.sites("exhaustive-owner"))
        missing = [method for line, method in enumerate(methods, 1) if (path, line) not in reported]
        self.assertEqual(missing, [])

    def test_branch_reset_keeps_one_exhaustive_binding(self):
        self.snippets()
        path = "crates/thrum-game/src/game/session/controls.rs"
        start = "impl InputQueue { fn discard_staged(&mut self) { "
        good = start + "let Self { inputs, sampler: _ } = self; inputs.clear(); } }"
        self.pair("exhaustive-owner", start + "self.inputs.clear(); } }", good, path)
        self.pair("exhaustive-owner", start + "let Self { inputs, .. } = self; } }", good, path)

    def test_state_codec_must_keep_its_field_check(self):
        self.snippets()
        path = "crates/thrum-game/src/runtime/image.rs"
        for owner, method in (("RandomStreams", "encode_digest"), ("RosterState", "write_image"),
                              ("OfferBook", "encode_entries"), ("AuthorityState", "encode_with_resources"),
                              ("NavAuthorityState", "write"), ("EntryCounts", "restore")):
            with self.subTest(owner=owner):
                start = f"impl super::{owner} {{ fn {method}(&self) {{ "
                self.pair("exhaustive-owner", start + "write(self.a); /* let Self { a } = self; */ } }",
                          start + "let Self { a, b: _ } = self; write(a); } }", path)
        self.pair("exhaustive-owner", "impl Clone for super::ScenePhaseState { fn clone_from(&mut self, x: &Self) { self.a = x.a; } }",
                  "impl Clone for super::ScenePhaseState { fn clone_from(&mut self, x: &Self) { let Self { a } = x; self.a = *a; } }", path)
        self.pair("exhaustive-owner", "impl TransformHierarchy { fn read_image() -> Self { Self::default() } }",
                  "impl TransformHierarchy { fn read_image() -> Self { Self { tree, cuts } } }", path)
        self.pair("exhaustive-owner", "impl EntryCounts { fn write_image(self) { let Self { stays, .. } = self; } }",
                  "impl EntryCounts { fn write_image(self) { let Self { stays, piece } = self; } }", path)
        self.pair("exhaustive-owner", "impl Input { fn capture(tick: &TickInputs) { write(tick.frames); } }",
                  "impl Input { fn capture(tick: &TickInputs) { let TickInputs { frames } = tick; write(frames); } }",
                  "crates/thrum-game/src/game/recording.rs")
        self.pair("exhaustive-owner", "impl WorldShape { fn compare(&self) { let Self { scenes, .. } = self; } }",
                  "impl WorldShape { fn compare(&self) { let Self { scenes, maps: _ } = self; } }", path)

    def test_state_codec_check_ignores_neighbors_and_test_helpers(self):
        self.snippets()
        path = "crates/thrum-game/src/run/future_codec.rs"
        self.write(path, "impl RandomStreams { fn advance(&self) { run(self.seed) } } "
                   "impl Score { fn write_image(&self, x: &RandomStreams) { write(x.seed); } } "
                   "#[cfg(test)] mod tests { impl Player { fn read_image() -> Self { todo!() } } }")
        self.assertEqual(self.found("exhaustive-owner", path), [])

    def test_exhaustive_state_and_device_contracts(self):
        self.snippets()
        path = "crates/thrum-game/src/run/codec.rs"
        self.pair("exhaustive-owner", "impl AuthorityState { fn write_image(&self) { let Self { a, .. } = self; } }",
                  "impl AuthorityState { fn write_image(&self) { let Self { a, b } = self; use_bytes(&a[..]); } }", path)
        self.pair("exhaustive-owner", "let RosterState { seats, .. } = roster;",
                  "let RosterState { seats, time } = roster;", path)
        self.pair("exhaustive-owner", "FeatureCapabilities { rain: true, ..Default::default() }",
                  "FeatureCapabilities { rain: true, sound: false }", "crates/thrum-render/src/features.rs")
        self.pair("exhaustive-owner", "let TickInputs { frames, .. } = input;",
                  "let TickInputs { frames, events } = input;", "crates/thrum-game/src/game/recording.rs")
        self.pair("exhaustive-owner", "impl Clone for TickInputs { fn clone_from(&mut self, input: &Self) { let Self { frames, .. } = input; } }",
                  "impl Clone for TickInputs { fn clone_from(&mut self, input: &Self) { let Self { frames, events } = input; } }",
                  "crates/thrum-game/src/run/input.rs")
        self.pair("exhaustive-owner", "crate::run::input::TickInputs { frames, ..Default::default() }",
                  "TickInputs::from_frames(frames)", "crates/thrum-game/src/game/multiplayer.rs")
        self.pair("exhaustive-owner", "HostApp { ..old }", "HostApp { view, game }",
                  "crates/thrum-app/src/lib.rs")

    def test_no_live_authority_in_a_presenter_or_a_bot_turn(self):
        self.snippets()
        for module in ("presentation", "host/extract", "game/play/hosted/solids/extract", "playtest/bot"):
            self.pair("live-authority", "fn turn(game: &'a mut crate::TestGame) {}",
                      "fn turn(view: &PublishedWorld) {}", f"crates/thrum-game/src/{module}.rs")
        self.pair("live-authority", "fn show(g: &TestGame) {}", "fn show(g: &Snapshot) {}",
                  "crates/thrum-game/src/presentation/screen.rs")

    def test_only_a_positive_test_ancestor_exempts_a_fixture_registry(self):
        self.snippets()
        base = "crates/thrum-render/src/"
        self.write(base + "lib.rs", "#[cfg(test)] mod permit;\nmod runtime;")
        self.write(base + "runtime.rs", "#[cfg(all(test, unix))] mod mock;\n#[cfg(any(test, unix))] mod live;")
        self.write(base + "runtime/mock.rs", "mod support;")
        path = base + "runtime/live.rs"
        for child in ("permit.rs", "runtime/mock/support.rs", "runtime/live.rs"):
            self.write(base + child, "std::thread_local! { static FLAG: Cell<bool> = Cell::new(false); }")
        self.assertEqual(self.sites("runtime-registry"), [(path, 1)])
        self.assertEqual(self.inventory([path])[1]["runtime-registry"], [(path, 1)])
        self.assertFalse(self.inventory([base + "runtime/mock/support.rs"])[1]["runtime-registry"])

    def test_a_registry_cannot_enter_production_by_changing_only_its_parent(self):
        self.snippets()
        for crate in ("render", "game", "audio"):
            root = f"crates/thrum-{crate}/src/"
            child = root + "room/watch/id.rs"
            self.write(root + "lib.rs", "mod room;")
            self.write(root + "room.rs", "#[cfg(test)] mod watch;")
            self.write(root + "room/watch/mod.rs", "mod id;")
            self.write(child, "thread_local! { static FLAG: Cell<bool> = Cell::new(false); }")
            def found(*names):
                return self.inventory([root + name for name in names])[1]["runtime-registry"]

            self.assertFalse(found("room.rs"))
            self.write(root + "room.rs", "mod watch;")
            for changed in [("room.rs",), ("lib.rs",), ("room/watch/mod.rs", child)]:
                self.assertEqual(found(*changed), [(child, 1)])
            self.assertFalse(found("other.rs"))

    def test_runtime_registries_and_shader_sniffing(self):
        self.snippets()
        for snippet in ("thread_local! { static S: Cell<u32> = 0; }",
                        "static S: std::sync::OnceLock<Mutex<Map>> = OnceLock::new();",
                        "static S: LazyLock<RwLock<Index>> = LazyLock::new(make);",
                        "static mut S: u32 = 0;"):
            self.pair("runtime-registry", snippet, 'static S: OnceLock<&str> = OnceLock::new();',
                      "crates/thrum-game/src/run.rs")
        self.pair("shader-sniff", 'let lit = shader_source.contains("fn light(");',
                  'let lit = config.light; // shader_source.contains("fn a")',
                  "crates/thrum-render/src/synthetic.rs")

    def test_layering_counts_scoped_use_trees_and_paths(self):
        self.snippets()
        source = """use crate::{
    synthetic::{First, Second},
    atmosphere as sky,
    unrelated as synthetic,
};
fn frame() { super::synthetic::draw(); crate::atmosphere::prepare(); }
// crate::synthetic::comment
const LABEL: &str = "crate::synthetic::literal";
"""
        render = "crates/thrum-render/src/"
        expected = []
        for relative, lines in (
            ("graph.rs", [2, 3, 6, 6]),
            ("present/surface.rs", [2, 6]),
            ("runtime/frame.rs", [2, 6]),
            ("timing/query.rs", [2, 3, 6, 6]),
            ("contribution/graph.rs", []),
            ("runtime_helpers.rs", []),
            ("runtime/example_tests.rs", [2, 6]),
            ("runtime/tests/helper.rs", [2, 6]),
        ):
            self.write(render + relative, source)
            expected.extend((render + relative, line) for line in lines)
        self.assertCountEqual(self.sites("layering"), expected)

    def test_layering_ignores_test_only_modules_and_files(self):
        self.snippets()
        render = "crates/thrum-render/src/"
        self.write(render + "runtime.rs", """#[cfg(all(target_os = "macos", test))]
mod fixtures;
mod sandbox;
#[cfg(test)]
pub(crate) mod local {
    #[cfg(test)]
    mod sandbox;
    use crate::synthetic::Fixture;
}
#[cfg(any(test, feature = "drawing"))]
mod drawing { use crate::synthetic::Draw; }
""")
        reference = "use crate::synthetic::Fixture;"
        self.write(render + "runtime/fixtures.rs", reference)
        self.write(render + "runtime/fixtures/data.rs", reference)
        self.write(render + "runtime/sandbox.rs", reference)
        self.write(render + "runtime/standalone.rs", "#![cfg(test)]\n" + reference)
        self.assertCountEqual(self.sites("layering"), [
            (render + "runtime.rs", 11),
            (render + "runtime/sandbox.rs", 1),
        ])

    KIT = '[packages.support]\nmanifest="crates/support/Cargo.toml"\ntest_role="support"\n'

    def frozen(self, rule, bad, more, path):
        """One more site than the committed count fails the check, which names the kit and the patterns."""
        self.write(path, bad)
        self.committed()
        with contextlib.redirect_stdout(io.StringIO()):
            self.assertEqual(shapes.check(self.root, rule), [])
        self.write(path, bad + "\n" + more)
        with contextlib.redirect_stdout(io.StringIO()):
            errors = "\n".join(shapes.check(self.root, rule))
            refused = shapes.check(self.root, tighten=True)
        self.assertIn(f"{path}:", errors)
        self.assertIn(f"{rule}: ", errors)
        self.assertIn("thrum_test_support::", errors)
        self.assertIn("patterns.md#tests", errors)
        self.assertTrue(refused, "tighten cannot grant the new site")

    READBACK = 'fn read(b: &wgpu::Buffer) { b.slice(..).map_async(wgpu::MapMode::Read, |_| {}); }'

    def test_test_readback(self):
        self.snippets()
        good = 'fn read() -> Vec<u8> { thrum_test_support::readback::buffer(&device, &queue, &source, ..) }'
        self.pair("test-readback", self.READBACK, good, "crates/engine/tests/gpu.rs")
        self.pair("test-readback", 'fn read() { encoder.map_buffer_on_submit(\n        &staging,\n        MapMode::Read,\n        ..,\n        |_| {},\n    );\n}',
                  'fn read() { let bytes = readback.wait(&device, queue.submit([encoder.finish()])); }',
                  "crates/engine/src/visibility/tests.rs")
        # Writing, comments and strings are not a readback.
        self.write("crates/engine/tests/gpu.rs", 'fn write(b: &wgpu::Buffer) { b.map_async(wgpu::MapMode::Write, .., |_| {}); }\n'
                   '// b.map_async(wgpu::MapMode::Read, .., |_| {});\nconst S: &str = "x.map_async(MapMode::Read, ..)";')
        self.assertEqual(self.sites("test-readback"), [])
        # The same code outside a test file, and in the kit itself, is not counted.
        self.write("crates/engine/tests/gpu.rs", "")
        self.write(".config/architecture.toml", self.KIT)
        for path in ("crates/engine/src/readback.rs", "crates/support/src/readback.rs",
                     "crates/support/src/readback/tests.rs", "crates/support/tests/readback.rs"):
            self.write(path, self.READBACK)
        self.assertEqual(self.sites("test-readback"), [])
        self.write("crates/support/src/readback.rs", "")
        self.write(".config/architecture.toml", "")
        self.assertEqual(len(self.sites("test-readback")), 2)

    def test_browser_retirement_cannot_map_around_the_shared_readback(self):
        self.snippets()
        path = "tests/mirror/tests/pool_gpu/retire.rs"
        header = '#[cfg(target_arch = "wasm32")]\nasync fn copy_buffer() {\n'
        for call in ("buffer.map_async(wgpu::MapMode::Read, .., |_| {});",
                     "encoder.map_buffer_on_submit(&buffer, wgpu::MapMode::Read, .., |_| {});"):
            self.write(path, header + "    " + call + "\n}\n")
            with self.subTest(call=call, scan="full"):
                self.assertEqual(len(self.sites("test-readback")), 1)
            with self.subTest(call=call, scan="changed"):
                self.assertIn(f"{path}:3: test-readback:", "\n".join(self.found("test-readback", path)))
        self.write(path, header +
                   "    let copy = thrum_test_support::readback::Readback::buffer(device, &mut encoder, source, ..);\n"
                   "    queue.submit([encoder.finish()]);\n"
                   "    copy.wait_async(device, timeout, Instant::now, pause).await;\n}\n")
        self.assertEqual(self.sites("test-readback"), [])
        self.assertEqual(self.found("test-readback", path), [])

    def test_test_readback_is_frozen(self):
        self.frozen("test-readback", self.READBACK,
                    'fn again(b: &wgpu::Buffer) { b.map_async(wgpu::MapMode::Read, .., |_| {}); }',
                    "crates/engine/tests/gpu.rs")

    DEADLINE = 'fn settle() { loop { assert!(Instant::now() < deadline, "never settled"); } }'

    def test_test_deadline(self):
        self.snippets()
        good = 'fn settle() { thrum_test_support::wait::until("settled", LIMIT, || done().then_some(())); }'
        self.pair("test-deadline", self.DEADLINE, good, "crates/engine/tests/clock.rs")
        self.pair("test-deadline", 'fn settle() { assert!(\n        std::time::Instant::now() <= deadline\n    );\n}', good,
                  "crates/engine/src/sim/tests.rs")
        # A timing bound on elapsed time, a comment and a string are not a hand-written deadline wait.
        self.write("crates/engine/tests/clock.rs", 'fn bound() { assert!(start.elapsed() < LIMIT); }\n'
                   '// assert!(Instant::now() < deadline);\nconst S: &str = "assert!(Instant::now() < deadline)";')
        self.assertEqual(self.sites("test-deadline"), [])
        self.write("crates/engine/tests/clock.rs", "")
        self.write(".config/architecture.toml", self.KIT)
        for path in ("crates/engine/src/clock.rs", "crates/support/src/wait.rs", "crates/support/src/tests.rs"):
            self.write(path, self.DEADLINE)
        self.assertEqual(self.sites("test-deadline"), [])

    def test_test_deadline_is_frozen(self):
        self.frozen("test-deadline", self.DEADLINE,
                    'fn again() { assert!(Instant::now() < deadline); }', "crates/engine/tests/clock.rs")


    # The counts that keep tests quick.

    def committed(self):
        """Record the counts as they stand and commit them, as a landing does."""
        if not hasattr(self, "archive"):
            self.archive = FixtureHistory(self)
        with contextlib.redirect_stdout(io.StringIO()):
            self.assertEqual(shapes.check(self.root, tighten=True), [])
        self.archive.commit()

    def refused(self, rule):
        with contextlib.redirect_stdout(io.StringIO()):
            known = shapes.files_in(self.root)
            sources = shapes.rust_imports.Sources(self.root)
            errors = shapes.check(self.root, rule, known=known, sources=sources)
            whole = shapes.check(self.root, known=known, sources=sources)
        self.assertTrue(errors, rule)
        self.assertTrue(whole, rule)
        return "\n".join(errors)

    def passes(self, rule):
        with contextlib.redirect_stdout(io.StringIO()):
            self.assertEqual(shapes.check(self.root, rule), [])

    NEXTEST = """[profile.default]
slow-timeout = { period = "10s", terminate-after = 1 }

[[profile.default.overrides]]
filter = 'package(engine) & binary(=gpu)'
test-group = 'gpu'

[[profile.default.overrides]]
filter = \'\'\'
    (binary_id(=engine::scene) & test(=settles))
  | (binary_id(=engine::scene) & test(=module::drifts))
\'\'\'
slow-timeout = { period = "10s" }
"""

    def test_controls_limits_and_manifest_lines_use_one_source_snapshot(self):
        manifest = "crates/engine/Cargo.toml"
        controls = "examples/example-game/src/controls.rs"
        nextest = ".config/nextest.toml"
        engine = "crates/engine/src/lib.rs"
        self.write(".config/architecture.toml", '[boundaries]\ngame_manifest="examples/example-game/Cargo.toml"')
        self.write("examples/example-game/Cargo.toml", '[package]\nname="example-game"')
        self.write(controls, 'model.text("garden.label", "Label", "");')
        self.write(engine, 'const KEY: &str = "garden.label";')
        self.write(nextest, self.NEXTEST)
        package = '[package]\nname="engine"\n[lib]\ntest=false\ndoctest=false\n'
        separate = '[[test]]\nname="named"\n'
        self.write(manifest, package + '# Apart: the page loads this binary alone\n' + separate)
        source = shapes.rust_imports.Sources(self.root)
        for path in (manifest, controls, nextest):
            source.get(path)
        self.write(manifest, package + separate)
        self.write(controls, "")
        self.write(nextest, "")
        frozen = shapes.inventory(self.root, sources=source)[1]
        self.assertEqual(frozen["game-names"], [(engine, 1)])
        self.assertEqual(frozen["limit-exempt"], [(nextest, 10), (nextest, 11)])
        self.assertEqual(frozen["test-binary"], [])
        fresh = shapes.inventory(self.root)[1]
        self.assertEqual(fresh["game-names"], [])
        self.assertTrue(any(rule == "limit-exempt" for _, _, rule, _ in fresh["refused"]))
        self.assertEqual(fresh["test-binary"], [(manifest, 7)])

    def test_limit_exempt_counts_names_and_only_falls(self):
        self.write(".config/nextest.toml", self.NEXTEST)
        self.assertEqual(self.sites("limit-exempt"), [(".config/nextest.toml", 10), (".config/nextest.toml", 11)])
        self.committed()
        self.passes("limit-exempt")
        # A name added fails, with the remedy and the pattern entry that names the rule.
        self.write(".config/nextest.toml", self.NEXTEST.replace(
            "test(=module::drifts))\n", "test(=module::drifts))\n  | (binary_id(=engine::scene) & test(=slow))\n"))
        errors = self.refused("limit-exempt")
        self.assertIn(".config/nextest.toml:12: limit-exempt: ", errors)
        self.assertIn("make the test fast", errors)
        self.assertIn("patterns.md#the-smallest-world", errors)
        with contextlib.redirect_stdout(io.StringIO()):
            self.assertTrue(shapes.check(self.root, tighten=True), "tighten cannot grant the new name")
        # A name removed is recorded, after which the count stands lower.
        self.write(".config/nextest.toml", self.NEXTEST.replace("  | (binary_id(=engine::scene) & test(=module::drifts))\n", ""))
        self.committed()
        self.write(".config/nextest.toml", self.NEXTEST)
        self.assertIn("exceeds historical low 1", self.refused("limit-exempt"))

    def test_limit_exempt_refuses_a_wide_override_and_a_later_default(self):
        self.write(".config/nextest.toml", self.NEXTEST)
        self.committed()
        for wide in ("binary_id(=engine::scene)", "package(engine)",
                     "(binary_id(=engine::scene) & test(settles))",
                     "(binary_id(=engine::scene) & test(=settles)) | binary(=gpu)"):
            self.write(".config/nextest.toml", self.NEXTEST + f"\n[[profile.default.overrides]]\nfilter = '{wide}'\n"
                       "slow-timeout = { period = \"10s\" }\n")
            errors = self.refused("limit-exempt")
            self.assertIn(".config/nextest.toml:15: limit-exempt: an override that changes the limit", errors)
            self.assertIn("patterns.md#the-smallest-world", errors)
        # An override that changes no limit is not counted, whatever it names.
        self.write(".config/nextest.toml", self.NEXTEST + "\n[[profile.default.overrides]]\nfilter = 'package(x)'\n"
                   "threads-required = 4\n")
        self.passes("limit-exempt")
        for default in ('{ period = "10s", terminate-after = 4 }', '{ period = "31s", terminate-after = 1 }',
                        '{ period = "10s", terminate-after = 6 }', '{ period = "10s" }', '"10s"',
                        '{ period = "2m", terminate-after = 1 }'):
            self.write(".config/nextest.toml", self.NEXTEST.replace(
                'slow-timeout = { period = "10s", terminate-after = 1 }', f"slow-timeout = {default}"))
            errors = self.refused("limit-exempt")
            self.assertIn(".config/nextest.toml:2: limit-exempt: the default limit on one test is missing, later", errors)
        self.write(".config/nextest.toml", self.NEXTEST.replace('"10s", terminate-after = 1', '"15s", terminate-after = 2'))
        self.passes("limit-exempt")
        # A deleted default is cargo-nextest's own, which stops no test.
        self.write(".config/nextest.toml", self.NEXTEST.replace(
            'slow-timeout = { period = "10s", terminate-after = 1 }\n', ""))
        self.assertIn(".config/nextest.toml:1: limit-exempt: the default limit on one test is missing",
                      self.refused("limit-exempt"))
        # A default written as a sub-table is read, and refused at its own header.
        table = '[profile.default.slow-timeout]\nperiod = "15s"\nterminate-after = {after}\n'
        config = self.NEXTEST.replace('slow-timeout = { period = "10s", terminate-after = 1 }\n', "")
        self.write(".config/nextest.toml", config + "\n" + table.format(after=4))
        self.assertIn(".config/nextest.toml:14: limit-exempt: the default limit", self.refused("limit-exempt"))
        self.write(".config/nextest.toml", config + "\n" + table.format(after=2))
        self.passes("limit-exempt")

    def test_game_startup_declarations_do_not_escape_an_individual_test(self):
        self.snippets()
        rule = "shared-test-declaration"
        shared = "crates/thrum-game/tests/save_compat.rs"
        declare = 'prefabs! { const PACK: Prefab = "pack"; }'
        self.pair(rule, declare, 'let source = r#"' + declare + '"#;', shared)
        self.pair(rule, 'fn one() { thrum::prefabs /* link */ ! (pub(crate) const P: Prefab = "p";); }',
                  'fn one() { thrum::__library_load_scope(|| PACK.__register()); }', shared)
        self.pair(rule, 'use thrum::ids as names; names! [#[doc = "unit"] pub const A: Id<Unit> = "a";]',
                  '// ids! { const A: Id<Unit> = "a"; }', "crates/thrum-game/src/game/tests/ids.rs")
        self.pair(rule, '#[cfg(test)] mod example { ' + declare + ' }',
                  'prefabs!(A Ia 0, B Ib 1);', "crates/thrum-game/src/save/kept.rs")
        for path in ("crates/thrum-game/src/bin/fixture.rs", "crates/thrum-game/test-fixtures/one.rs",
                     "examples/game/src/lib.rs"):
            self.write(path, declare)
            self.assertEqual(self.found(rule, path), [])
        self.write(shared, "\n" + declare)
        self.assertEqual(self.sites(rule), [(shared, 2)])

    def test_test_binary_refuses_a_second_target_without_a_reason(self):
        self.write("crates/engine/tests/it.rs", "mod scene_more;\n")
        self.write("crates/engine/tests/scene.rs", "#[test]\nfn settles() {}\n")
        self.write("crates/engine/tests/flow/main.rs", "mod helper;\n")
        self.write("crates/engine/tests/flow/helper.rs", "")
        self.write("crates/engine/tests/support/mod.rs", "")
        self.write("crates/listed/Cargo.toml", '[package]\nname = "listed"\nautotests = false\n\n'
                   '# Apart: too short a reason\n[[test]]\nname = "kept"\npath = "tests/support/kept.rs"\n\n'
                   '[[test]]\nname = "probe"\nrequired-features = ["probe"]\n\n'
                   '# Apart: a wasm32 program the browser runner loads whole,\n# as a page.\n'
                   '[[test]]\npath = "tests/page.rs"\nname = "page"\n')
        self.write("crates/listed/tests/support/kept.rs", "")
        self.write("crates/listed/tests/ignored.rs", "")
        # A helper module, `it`, a file under autotests = false and a target with its reason are not counted.
        self.assertEqual(sorted(self.sites("test-binary")),
                         [("crates/engine/tests/flow/main.rs", 1), ("crates/engine/tests/scene.rs", 1),
                          ("crates/listed/Cargo.toml", 7), ("crates/listed/Cargo.toml", 11)])
        self.committed()
        self.passes("test-binary")
        self.write("crates/engine/tests/drift.rs", "#[test]\nfn drifts() {}\n")
        errors = self.refused("test-binary")
        self.assertIn("crates/engine/tests/drift.rs:1: test-binary: 1 above historical file count 0", errors)
        self.assertIn("`mod <file>;` in tests/it.rs", errors)
        self.assertIn("`# Apart: ", errors)
        self.assertIn("patterns.md#an-existing-test-binary", errors)

    def test_quick_checks_a_new_unit_test_against_its_unchanged_target_flags(self):
        manifest = "crates/engine/Cargo.toml"
        parent = "crates/engine/src/lib.rs"
        child = "crates/engine/src/lower.rs"
        self.write(parent, "mod lower;\n")
        self.write(child, "#[test]\nfn distance() {}\n")
        self.assertIn("test = false", "\n".join(self.found("test-flags", child)))
        self.write(manifest, '[package]\nname = "engine"\n[lib]\ndoctest = false\n')
        self.assertEqual(self.found("test-flags", child), [])
        self.write(manifest, '[package]\nname = "engine"\n[lib]\ntest = false\ndoctest = false\n')
        self.assertIn("test = false", "\n".join(self.found("test-flags", manifest)))
        self.write(child, "")
        self.assertEqual(self.found("test-flags", parent), [])
        self.write(manifest, '[package]\nname = "engine"\n[lib]\ndoctest = false\n')
        (self.root / child).unlink()
        self.assertIn("holds no unit test", "\n".join(self.found("test-flags", child)))

    def test_unit_and_doc_flags_use_the_same_source_as_the_parser(self):
        folder = Path("crates/engine")
        path = (folder / "src/lib.rs").as_posix()
        self.write(path, "/// ```\r\n/// let _ = 1;\r\n/// ```\r\n#[test]\r\nfn checked() {}")
        owners = {folder: {"package": {"name": "engine"}, "lib": {"test": False, "doctest": False}}}
        source = shapes.rust_imports.Sources(self.root)
        source.get(path)
        # Replacing the file between consumers cannot produce two versions within one inventory.
        self.write(path, "")
        self.assertEqual(len(shape_matchers.test_flags([path], owners, source)), 2)
        self.assertEqual(shape_matchers.test_flags([path], owners, shapes.rust_imports.Sources(self.root)), [])

    def test_the_test_flags_say_what_a_target_holds(self):
        def manifest(lib, bin):
            self.write("crates/sums/Cargo.toml", f'[package]\nname = "sums"\n[lib]\n{lib}\n'
                       f'[[bin]]\nname = "sum"\npath = "src/main.rs"\n{bin}')
        off, no_doc = "test = false\n", "doctest = false\n"
        self.write("crates/sums/src/lib.rs", "// #[test] in a comment\n/// ```text\n/// 1 + 1\n/// ```\nmod add;\n")
        self.write("crates/sums/src/main.rs", "fn main() {}\n")
        self.write("crates/sums/src/add.rs", "")
        manifest(off + no_doc, off)
        self.committed()
        self.passes("test-flags")
        manifest("", "")
        errors = self.refused("test-flags")
        self.assertIn("crates/sums/src/lib.rs holds no unit test", errors)
        self.assertIn("crates/sums/src/lib.rs holds no doc example", errors)
        self.assertIn("crates/sums/src/main.rs holds no unit test", errors)
        # What a module of the library holds is the library's, and does not run while the flag is off.
        self.write("crates/sums/src/add.rs", "/// ```\n/// sums::add();\n/// ```\npub fn add() {}\n#[test]\nfn adds() {}\n")
        manifest("", off)
        self.passes("test-flags")
        manifest(off + no_doc, off)
        errors = self.refused("test-flags")
        self.assertIn("`test = false` keeps from running", errors)
        self.assertIn("`doctest = false` keeps from running", errors)

    def test_an_example_that_names_its_own_crate_is_compiled_alone(self):
        def example(fence, line):
            self.write("tools/sums/src/rules.rs", f"/// ```{fence}\n/// {line}\n/// ```\npub fn rules() {{}}\n")
        example("", "let module = declared(\"crate::rules\");")
        self.committed()
        self.passes("doc-example")
        example("standalone_crate", "add(rules_module!(crate::rules));")
        self.passes("doc-example")
        example("text", "add(rules_module!(crate::rules));")
        self.passes("doc-example")
        example("no_run", "add(rules_module!(crate::rules));")
        errors = self.refused("doc-example")
        self.assertIn("tools/sums/src/rules.rs:2: doc-example: ", errors)
        self.assertIn("patterns.md#a-doc-example", errors)

    def test_a_refusal_does_not_hide_another_rules_errors(self):
        self.write(".config/nextest.toml", self.NEXTEST)
        self.committed()
        self.write(".config/nextest.toml", self.NEXTEST.replace("terminate-after = 1", "terminate-after = 9"))
        self.write("crates/engine/src/lib.rs", "pub fn load() -> Result<(), String> { todo!() }")
        with contextlib.redirect_stdout(io.StringIO()):
            errors = "\n".join(shapes.check(self.root))
        self.assertIn("limit-exempt: the default limit", errors)
        self.assertIn("string-errors", errors)

    def test_the_pattern_entries_exist_and_name_their_rules(self):
        sections, name = {}, None
        for line in (Path(shapes.ROOT) / shapes.PATTERNS).read_text().splitlines():
            if line.startswith("## "):
                name = line[3:].lower().replace(" ", "-")
            elif line.startswith("<a id="):
                name = line.split('"')[1]
            sections[name] = sections.get(name, "") + line
        for rule, (_, section, _) in shapes.RULES.items():
            self.assertIn(f"`{rule}`", sections.get(section, ""), rule)


if __name__ == "__main__":
    unittest.main()
