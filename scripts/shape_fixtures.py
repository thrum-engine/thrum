"""Import small independent fixture trees into one real, temporary Git object store."""
from contextlib import ExitStack, contextmanager
from contextvars import ContextVar
from functools import cached_property
import json
import os
from pathlib import Path
import subprocess
import tempfile
from unittest.mock import patch

import shape_rules as shapes


@contextmanager
def scratch_git():
    """An outer Git hook must never redirect fixture writes to its own checkout or index."""
    with patch.dict(os.environ):
        for name in ("GIT_DIR", "GIT_WORK_TREE", "GIT_COMMON_DIR", "GIT_INDEX_FILE",
                     "GIT_OBJECT_DIRECTORY", "GIT_ALTERNATE_OBJECT_DIRECTORIES", "GIT_NAMESPACE"):
            os.environ.pop(name, None)
        # No user hooks or commit settings should affect these scratch repositories.
        os.environ.update(GIT_CONFIG_NOSYSTEM="1", GIT_CONFIG_GLOBAL=os.devnull)
        yield


class Fixtures(ExitStack):
    @cached_property
    def store(self):
        return Imports(self.callback)


_current = ContextVar("guard_fixtures", default=None)


@contextmanager
def fixtures():
    """Share the parser and Git object store for one command. Each test still owns its tree and refs."""
    if _current.get() is not None:
        yield
        return
    with scratch_git(), shapes.rust_imports.parser_session(), Fixtures() as batch:
        token = _current.set(batch)
        try:
            yield
        finally:
            _current.reset(token)


class Imports:
    """One Git process can write commits and read their exact historical blobs."""

    def __init__(self, cleanup):
        folder = tempfile.TemporaryDirectory()
        cleanup(folder.cleanup)
        self.root = Path(folder.name)
        subprocess.run(["git", "init", "--template=", "-b", "fixture", "-q", str(self.root)], check=True)
        # Keep each checkpoint packed. Rewriting it as loose objects starts a child per checkpoint.
        self.process = subprocess.Popen(
            ["git", "-C", str(self.root), "-c", "maintenance.auto=false",
             "-c", "fastimport.unpackLimit=0", "fast-import", "--quiet"],
            stdin=subprocess.PIPE, stdout=subprocess.PIPE,
        )
        cleanup(self.close)
        self.count = 0
        self.marks = {}
        self.parents = {}
        self.changed = set()
        self.blobs = {}

    def close(self):
        self.process.communicate(b"done\n")
        if self.process.returncode:
            raise RuntimeError(f"git fast-import failed with {self.process.returncode}")
        # Verify the exact inputs used for every first-parent walk against Git itself.
        # All refs have at most one parent, so two whole-store reads suffice.
        parents = {}
        for line in self.git("rev-list", "--branches=case-*", "--parents"):
            sha, *others = line.split()
            parents[sha] = others
        if parents != self.parents:
            raise AssertionError("imported parent graph differs from Git's rev-list")
        changed = self.git("log", "--branches=case-*", "--first-parent", "--format=%H", "--", shapes.BASELINE)
        if set(changed) != self.changed:
            raise AssertionError("imported baseline history differs from Git's first-parent log")

    def git(self, *args):
        return subprocess.check_output(["git", "-C", str(self.root), *args], text=True).splitlines()

    def ask(self, line):
        self.process.stdin.write(line.encode() + b"\n")
        self.process.stdin.flush()
        result = self.process.stdout.readline()
        if not result:
            raise RuntimeError(f"git fast-import failed at {line!r}")
        return result

    def save(self, tree, parent):
        self.count += 1
        mark = self.count
        # A distinct ref and an explicit parent keep each case independent, including amended roots.
        out = self.process.stdin
        out.write(f"commit refs/heads/case-{mark}\nmark :{mark}\n".encode())
        out.write(b"committer Shape fixture <fixture@example.invalid> 1 +0000\ndata 7\nfixture\n")
        if parent:
            out.write(f"from :{self.marks[parent]}\n".encode())
        out.write(b"deleteall\n")
        for path in shapes.files_in(tree):
            data = (tree / path).read_bytes()
            out.write(f"M 100644 inline {json.dumps(path, ensure_ascii=False)}\ndata {len(data)}\n".encode())
            out.write(data)
            out.write(b"\n")
        out.write(b"\n")
        revision = self.ask(f"get-mark :{mark}").decode().strip()
        self.marks[revision] = mark
        self.parents[revision] = [parent] if parent else []
        if self.blob(revision, shapes.BASELINE) != (self.blob(parent, shapes.BASELINE) if parent else None):
            self.changed.add(revision)
        return revision

    def checkout(self, folder, revision, branch):
        # Make the imported refs visible to an ordinary linked checkout, including the native index.
        self.ask(f"checkpoint\nget-mark :{self.count}")
        mode = ["-b", branch] if branch else ["--detach"]
        self.git("worktree", "add", "-q", *mode, str(folder), revision)
        return folder

    def blob(self, revision, path):
        key = revision, path
        if key not in self.blobs:
            self.blobs[key] = self.read_blob(revision, path)
        return self.blobs[key]

    def read_blob(self, revision, path):
        line = self.ask(f"ls {revision} {json.dumps(path, ensure_ascii=False)}")
        if line.startswith(b"missing "):
            return None
        _, kind, name = line.partition(b"\t")[0].split()
        if kind != b"blob":
            raise ValueError(f"{revision}:{path}: expected a blob")
        sha, kind, size = self.ask(f"cat-blob {name.decode()}").split()
        data = self.process.stdout.read(int(size))
        if sha != name or kind != b"blob" or self.process.stdout.read(1) != b"\n":
            raise ValueError(f"{revision}:{path}: incomplete Git response")
        return data


class FixtureHistory(shapes.History):
    """Reuse Git's blob reader. Linked checkouts still ask Git for HEAD and first-parent history."""

    def __init__(self, test):
        self.store = _current.get().store
        super().__init__(self.store.root)
        self.tree = test.root
        self.linked = False
        self.tip = None
        self.served = {}
        test.addCleanup(self.verify_linked)
        test.enterContext(patch.object(shapes, "history", self.reader))

    def reader(self, root):
        if root == self.tree:
            return self
        if shapes.owns_history(root):
            return shapes.History(root)
        raise ValueError(f"unexpected fixture root {root}")

    def commit(self, *, replace=False):
        self.tip = self.store.save(self.tree, None if replace else self.tip)

    def name_branch(self, name):
        # The next checkout checkpoints this ref along with the imported commits.
        mark = self.store.marks[self.tip]
        self.store.process.stdin.write(f"reset refs/heads/{name}\nfrom :{mark}\n\n".encode())

    def follow(self, checkout):
        self.linked = True
        self.root = self.tree = checkout

    def head(self):
        return super().head() if self.linked else shapes.Tip(False, self.tip)

    def revisions(self, revision):
        if self.linked:
            yield from super().revisions(revision)
            return
        while revision:
            if revision in self.store.changed:
                yield revision
            revision = next(iter(self.store.parents[revision]), None)

    def verify_linked(self):
        # Exercise the ordinary batch reader in the same live checkout, before teardown.
        if self.linked:
            actual = dict(super().baselines(self.served))
            expected = {rev: data for rev, data in self.served.items() if data is not None}
            if actual != expected:
                raise AssertionError("linked baselines differ from Git's batch reader")

    def read(self, revision, path):
        data = self.store.blob(revision, path)
        if self.linked and path == shapes.BASELINE:
            self.served[revision] = data
        return data

    def baselines(self, revisions):
        for revision in revisions:
            data = self.read(revision, shapes.BASELINE)
            if data is not None:
                yield revision, data

    def contents(self, revision, path):
        if self.linked:
            return super().contents(revision, path)
        data = self.read(revision, path)
        if data is not None:
            return data.decode()
