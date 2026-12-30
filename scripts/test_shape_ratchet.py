"""Real scratch Git history: no remote, branch name or review-base parameter."""
import contextlib
import io
import json
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import patch

from shape_fixtures import FixtureHistory, fixtures
import shape_rules as shapes


def setUpModule():
    unittest.enterModuleContext(fixtures())


class Ratchet(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.initial = None

    def setUp(self):
        self.directory = tempfile.TemporaryDirectory()
        self.addCleanup(self.directory.cleanup)
        self.root = Path(self.directory.name) / "repo"
        self.archive = FixtureHistory(self)
        if self.initial:
            for path, text in self.initial:
                self.write(path, text)
            self.archive.tip = self.first
            return
        self.root.mkdir()
        self.write("crates/engine/Cargo.toml", '[package]\nname="engine"\n[lib]\ntest=false\ndoctest=false\n')
        self.write("crates/engine/src/lib.rs", 'pub fn first() -> Result<(), String> { todo!() }')
        self.assertEqual(self.tighten(), [])
        self.commit()
        type(self).first = self.archive.tip
        type(self).initial = tuple((path, (self.root / path).read_text()) for path in shapes.files_in(self.root))

    def checkout(self, revision, branch=None):
        target = Path(self.directory.name) / "other"
        return self.archive.store.checkout(target, revision, branch)

    def use_checkout(self, revision, branch=None):
        self.root = self.checkout(revision, branch)
        self.archive.follow(self.root)

    def git(self, *args):
        command = ["git", "-C", str(self.root), "-c", "maintenance.auto=false",
                   "-c", "user.email=fixture@example.invalid", "-c", "user.name=Shape fixture", *args]
        return subprocess.check_output(command, text=True, stderr=subprocess.STDOUT)

    def write(self, relative, text):
        path = self.root / relative
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text)

    def commit(self):
        if not self.archive.linked:
            self.archive.commit()
        else:
            self.git("add", ".")
            self.git("commit", "-qm", "fixture")

    def tighten(self, known=None):
        with contextlib.redirect_stdout(io.StringIO()):
            return shapes.check(self.root, tighten=True, known=known)

    def check(self, root=None, *, known=None):
        with contextlib.redirect_stdout(io.StringIO()):
            return shapes.check(root or self.root, known=known)

    def inflate(self):
        self.write("crates/engine/src/new.rs", '// new source\npub fn second() -> Result<(), String> { todo!() }')
        files = shapes.files_in(self.root)
        current = shapes.inventory(self.root, known=files)[0]
        shapes.save_baseline(self.root / shapes.BASELINE, current)
        return files

    def test_uncommitted_committed_second_worktree_and_recovery(self):
        self.write("crates/engine/src/new.rs", 'pub fn second() -> Result<(), String> { todo!() }')
        self.assertTrue(self.check())
        self.assertTrue(self.tighten())
        self.inflate()
        self.assertIn("crates/engine/src/new.rs:2: string-errors:", "\n".join(self.check()))
        self.commit()
        self.assertTrue(self.check())
        other = self.checkout(self.archive.tip)
        self.assertTrue((other / ".git").is_file())
        self.assertTrue(self.check(other))
        (self.root / "crates/engine/src/new.rs").unlink()
        self.assertEqual(self.tighten(), [])
        self.assertEqual(self.check(), [])
        self.commit()
        # A committed reduction establishes a strictly lower mark.
        self.write("crates/engine/src/lib.rs", "")
        self.assertEqual(self.tighten(), [])
        self.commit()
        self.inflate()
        self.assertTrue(self.check())

    def test_deleting_then_restoring_a_baseline_keeps_earlier_lows(self):
        (self.root / shapes.BASELINE).unlink()
        self.commit()
        self.inflate()
        self.commit()
        self.assertIn("exceeds historical low", "\n".join(self.check()))

    def register_graph(self):
        # The initial graph has three wrong-way imports on a single component, all in game.
        self.write("crates/thrum-game/src/lib.rs", "mod error; mod frame; mod host; mod data;")
        self.write("crates/thrum-game/src/data.rs", "")
        self.write("crates/thrum-game/src/error.rs", "pub struct C; use crate::host::A;\nuse crate::frame::B;")
        self.write("crates/thrum-game/src/frame.rs", "pub struct B; use crate::host::A;")
        self.write("crates/thrum-render/src/lib.rs", "mod abi; mod runtime;")
        self.write("crates/thrum-game/src/host.rs", "pub struct A; use crate::error::C;")
        self.write("crates/thrum-render/src/abi.rs", "")
        self.write("crates/thrum-render/src/runtime.rs", "")
        current = shapes.inventory(self.root)[0]
        self.assertEqual(sum(current["rules"]["module-direction"]["files"].values()), 3)
        self.assertEqual(sum(current["rules"]["module-cycle"]["files"].values()), 4)
        shapes.save_baseline(self.root / shapes.BASELINE, current)
        self.archive.commit(replace=True)

    def test_reducing_game_cannot_fund_new_render_cycles_even_after_commit(self):
        self.register_graph()
        self.write("crates/thrum-game/src/error.rs", "")
        self.write("crates/thrum-game/src/frame.rs", "")
        self.write("crates/thrum-game/src/host.rs", "")
        self.write("crates/thrum-render/src/abi.rs", "pub struct Row; use crate::runtime::Frame;")
        self.write("crates/thrum-render/src/runtime.rs", "pub struct Frame; use crate::abi::Row;")
        before = (self.root / shapes.BASELINE).read_bytes()
        errors = "\n".join(self.tighten())
        for rule in ("module-direction", "module-cycle"):
            self.assertIn(f"{rule}: crates/thrum-render/src/", errors)
        self.assertEqual((self.root / shapes.BASELINE).read_bytes(), before)
        # Replacing the baseline by hand must fail in quick and in full CI.
        shapes.save_baseline(self.root / shapes.BASELINE, shapes.inventory(self.root)[0])
        self.assertTrue(shapes.check_files(self.root, [shapes.BASELINE]))
        self.commit()
        quick = shapes.check_files(self.root, ["crates/engine/src/lib.rs"])
        for rule in shapes.MODULE_RULES:
            self.assertIn(f"{rule}: crates/thrum-render/src/ total", "\n".join(quick))
        self.assertTrue(self.check())
        self.assertTrue(self.tighten())
        self.write("crates/thrum-render/src/abi.rs", "")
        self.write("crates/thrum-render/src/runtime.rs", "")
        self.assertEqual(self.tighten(), [])
        self.assertEqual(self.check(), [])

    def test_moving_a_graph_site_within_its_crate_is_visible_and_allowed(self):
        self.register_graph()
        self.write("crates/thrum-game/src/error.rs", "")
        self.write("crates/thrum-game/src/frame.rs", "")
        self.write("crates/thrum-game/src/data.rs", "pub struct C; use crate::host::A;")
        self.write("crates/thrum-game/src/host.rs", "pub struct A; use crate::data::C;")
        with contextlib.redirect_stdout(io.StringIO()) as output:
            self.assertEqual(shapes.check(self.root, tighten=True), [])
        self.assertIn("module-cycle: crates/thrum-game/src/data.rs 0 -> 1", output.getvalue())
        self.assertEqual(self.check(), [])

    def test_quick_rejects_relabelled_shape_allowances(self):
        baseline = shapes.inventory(self.root)[0]
        baseline["rules"]["module-cycle"]["version"] += 1
        shapes.save_baseline(self.root / shapes.BASELINE, baseline)
        self.assertTrue(shapes.check_files(self.root, [shapes.BASELINE]))

    def test_invalid_budget_cannot_cancel_other_sites(self):
        path = "crates/thrum-render/src/abi.rs"
        for value in (None, {}, -1, 0, False, 1.5):
            baseline = shapes.inventory(self.root)[0]
            entry = baseline["rules"]["module-cycle"]
            if value is None:
                del entry["files"]
            else:
                entry["files"][path] = value
            self.write(shapes.BASELINE, json.dumps(baseline))
            self.assertTrue(shapes.check_files(self.root, [shapes.BASELINE]))
            self.assertTrue(self.check())

    def test_minima_can_come_from_three_different_commits(self):
        # Even a history already containing regressions keeps every low.
        game = "crates/thrum-game/src/error.rs"
        render = "crates/thrum-render/src/abi.rs"
        baseline = shapes.inventory(self.root)[0]
        for index, (first, second) in enumerate(((5, 9), (8, 2), (6, 3))):
            for name in shapes.MODULE_RULES:
                baseline["rules"][name]["files"] = {game: first, render: second}
            shapes.save_baseline(self.root / shapes.BASELINE, baseline)
            if index:
                self.commit()
            else:
                self.archive.commit(replace=True)
        errors = "\n".join(shapes.history_errors(self.root, baseline)[0])
        for name in shapes.MODULE_RULES:
            self.assertIn(f"{name}: crates/thrum-game/src/ total 6 exceeds historical low 5", errors)
            self.assertIn(f"{name}: crates/thrum-render/src/ total 3 exceeds historical low 2", errors)
            self.assertNotIn(f"{name}: total", errors)
            baseline["rules"][name]["files"][render] += 1
        errors = "\n".join(shapes.history_errors(self.root, baseline)[0])
        for name in shapes.MODULE_RULES:
            self.assertIn(f"{name}: total 10 exceeds historical low 9", errors)

    def test_warm_history_still_checks_the_live_baseline_and_new_commits(self):
        self.use_checkout(self.first)
        path = "crates/engine/src/lib.rs"
        self.write(".gitignore", "target/\n")
        (self.root / "target").mkdir()
        files = shapes.files_in(self.root)
        self.assertEqual(shapes.check_files(self.root, [path], known=files), [])
        shapes.historical_lows.cache_clear()
        with patch.object(shapes, "baseline_blobs", side_effect=AssertionError("warm cache missed")):
            self.assertEqual(shapes.check_files(self.root, [path], known=files), [])
        # Keep the original site on line one. The diagnostic must single out the added line
        # on either side of the commit, even in a linked worktree with a warm history.
        first = (self.root / path).read_text()
        self.write(path, first + '\npub fn second() -> Result<(), String> { todo!() }')
        shapes.save_baseline(self.root / shapes.BASELINE, shapes.inventory(self.root, known=files)[0])
        for committed in (False, True):
            if committed:
                self.commit()
            errors = "\n".join(shapes.check_files(self.root, [path], known=files))
            self.assertIn("exceeds historical low", errors)
            self.assertIn(f"{path}:2: string-errors:", errors)
            self.assertNotIn(f"{path}:1: string-errors:", errors)
        (self.root / "target/shape-history.json").write_text("interrupted write")
        shapes.historical_lows.cache_clear()
        self.assertTrue(self.check(known=files))

    def test_invalid_historical_count_is_diagnosed_with_the_revision(self):
        baseline = shapes.inventory(self.root)[0]
        baseline["rules"]["module-cycle"]["files"]["crates/thrum-render/src/abi.rs"] = -1
        shapes.save_baseline(self.root / shapes.BASELINE, baseline)
        self.commit()
        revision = self.archive.tip
        shapes.save_baseline(self.root / shapes.BASELINE, shapes.inventory(self.root)[0])
        for errors in (self.check(), self.tighten(), shapes.check_files(self.root, [shapes.BASELINE])):
            self.assertIn(f"{revision}:{shapes.BASELINE}: invalid historical", "\n".join(errors))

    def test_move_and_split_carry_allowance(self):
        self.write("crates/engine/src/first.rs", (self.root / "crates/engine/src/lib.rs").read_text())
        self.write("crates/engine/src/lib.rs", "mod first;")
        self.assertEqual(self.tighten(), [])
        self.commit()
        self.assertEqual(self.check(), [])
        (self.root / "crates/engine/src/first.rs").rename(self.root / "crates/engine/src/moved.rs")
        self.assertEqual(self.tighten(), [])
        self.commit()
        self.assertEqual(self.check(), [])

    def test_moved_base_requires_first_registration_at_new_counts(self):
        # Main has no rule yet; the builder registers it on a private branch.
        (self.root / shapes.BASELINE).unlink()
        self.archive.commit(replace=True)
        base = self.archive.tip
        self.assertEqual(self.tighten(), [])
        self.commit()
        builder = self.archive.tip
        # Both histories start at the unregistered commit.
        self.archive.tip = base
        (self.root / shapes.BASELINE).unlink()
        self.write("crates/engine/src/new.rs", 'pub fn second() -> Result<(), String> { todo!() }')
        self.commit()
        self.archive.name_branch("main")
        # A second run of the suite can share the object store without reusing a checked-out branch.
        self.use_checkout(builder, f"builder-{Path(self.directory.name).name}")
        self.git("rebase", "main")
        # A soft reset, tighten and commit change history and contents, never the source list.
        files = shapes.files_in(self.root)
        self.assertTrue(self.check(known=files))
        self.assertTrue(self.tighten(known=files))
        # Remake only unpublished builder history. Every replacement commit's
        # baseline equals its tree; no commit raises an already registered mark.
        self.git("reset", "--soft", "main")
        self.assertEqual(self.tighten(known=files), [])
        # The soft reset kept the new baseline in the index.
        self.git("commit", "-qam", "fixture")
        self.assertEqual(self.check(known=files), [])
        revisions = self.git("rev-list", "main..HEAD").splitlines()
        self.assertEqual(len(revisions), 1)
        recorded = json.loads(self.git("show", f"{revisions[0]}:{shapes.BASELINE}"))
        self.assertEqual(recorded, shapes.inventory(self.root, known=files)[0])
        self.assertEqual(sum(recorded["rules"]["string-errors"]["files"].values()), 2)

    def test_new_rule_and_version_start_history(self):
        baseline = json.loads((self.root / shapes.BASELINE).read_text())
        del baseline["rules"]["path-attribute"]
        shapes.save_baseline(self.root / shapes.BASELINE, baseline)
        self.commit()
        current = shapes.inventory(self.root)[0]
        # A previously absent rule name starts at its registration count.
        current["rules"]["new-rule"] = {"version": 1, "files": {"fixture.rs": 5}}
        self.assertEqual(shapes.history_errors(self.root, current)[0], [])
        current["rules"]["string-errors"] = {"version": shapes.RULES["string-errors"][0] + 1, "files": {"fixture.rs": 9}}
        self.assertEqual(shapes.history_errors(self.root, current)[0], [])
        # Merely changing the baseline version cannot bypass the live matcher.
        shapes.save_baseline(self.root / shapes.BASELINE, current)
        self.assertTrue(self.check())

    def test_new_registration_and_matcher_version_pass_tree_check(self):
        baseline = json.loads((self.root / shapes.BASELINE).read_text())
        # Make a history in which this rule has not yet been registered.
        del baseline["rules"]["path-attribute"]
        shapes.save_baseline(self.root / shapes.BASELINE, baseline)
        self.archive.commit(replace=True)
        self.write("crates/engine/src/lib.rs", '#[path="local.rs"] mod local;')
        self.assertEqual(self.tighten(), [])
        self.commit()
        self.assertEqual(self.check(), [])
        self.inflate()
        version, section, remedy = shapes.RULES["string-errors"]
        with patch.dict(shapes.RULES, {"string-errors": (version + 1, section, remedy)}):
            self.assertEqual(self.tighten(), [])
            self.commit()
            self.assertEqual(self.check(), [])


if __name__ == "__main__":
    unittest.main()
