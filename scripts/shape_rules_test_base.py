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


class ShapeFixtureCase(unittest.TestCase):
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

    def counted(self, rule):
        return sorted({path for path, _ in self.sites(rule)})

    def bench_manifest(self):
        self.write("crates/engine/Cargo.toml", '[package]\nname="engine"\n[[bench]]\nname="frame"\nharness=false\n'
                   '[[bench]]\nname="valley_culling"\nharness=false\n')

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

    DEADLINE = 'fn settle() { loop { assert!(Instant::now() < deadline, "never settled"); } }'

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

