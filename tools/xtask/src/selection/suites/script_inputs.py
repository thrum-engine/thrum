"""Find checkout script inputs by name without importing or executing a suite."""

import ast
import hashlib
import io
import json
import re
import sys
import tempfile
import tokenize
from collections import defaultdict
from contextlib import suppress
from pathlib import Path, PurePosixPath

SCRIPTS = PurePosixPath("scripts")


def modules(base, dotted):
    """Include package initializers as well as a possible final module."""
    if not dotted:
        return
    for part in dotted.split("."):
        base /= part
        yield str(base / "__init__.py")
    yield str(base.with_suffix(".py"))


def imports(source, tree):
    # Follow every statement body, including handlers and match arms.
    # An expression cannot contain an import statement.
    pending = [tree]
    while pending:
        node = pending.pop()
        if isinstance(node, ast.Import):
            names = [alias.name for alias in node.names]
        elif isinstance(node, ast.ImportFrom):
            dotted = node.module or ""
            names = [dotted]
            names.extend(".".join(filter(None, (dotted, alias.name)))
                         for alias in node.names if alias.name != "*")
        else:
            if not isinstance(node, ast.expr):
                pending.extend(ast.iter_child_nodes(node))
            continue
        level = node.level if isinstance(node, ast.ImportFrom) else 0
        for dotted in names:
            if level:
                if level <= len(source.parents):
                    base = source.parents[level - 1]
                    if dotted:
                        yield from modules(base, dotted)
                    else:
                        yield str(base / "__init__.py")
            else:
                yield from modules(SCRIPTS, dotted)
                yield from modules(source.parent, dotted)
                if dotted == "scripts" or dotted.startswith("scripts."):
                    yield from modules(PurePosixPath("."), dotted)


def checksum(version, body):
    return hashlib.sha256(version + body).hexdigest().encode()


def read_cache(path, version):
    try:
        stamp, body = path.read_bytes().split(b"\n", 1)
        if stamp == checksum(version, body):
            records = json.loads(body)
            if isinstance(records, dict):
                return records
    except (OSError, ValueError):
        pass
    return {}


def write_cache(path, version, records):
    body = json.dumps(records, separators=(",", ":")).encode()
    temporary = None
    try:
        with tempfile.NamedTemporaryFile(dir=path.parent, delete=False) as output:
            temporary = Path(output.name)
            output.write(checksum(version, body) + b"\n" + body)
        temporary.replace(path)
    except OSError:
        # A concurrent clean or a read-only target cannot change which tests run.
        if temporary is not None:
            with suppress(OSError):
                temporary.unlink(missing_ok=True)


class ScriptInputs:
    def __init__(self, candidates, prior):
        self.prior = prior
        self.current = {}
        self.candidates = set(candidates)
        self.links = {}
        self.by_name = defaultdict(set)
        for path in self.candidates:
            self.by_name[PurePosixPath(path).name].add(path)
        # Match complete filename spellings, not prefixes of longer filenames.
        # Ambiguous basenames deliberately link to every matching checkout file.
        # Tokenise ordinary names in one pass. A sentence may end in
        # "file.py." but "file.py.bak" must not reach file.py. Keep the
        # literal matcher for filenames with spaces or other punctuation.
        self.spelling = None
        if any(not re.fullmatch(r"[\w.-]*[\w-]", name) for name in self.by_name):
            names = "|".join(re.escape(name) for name in sorted(self.by_name, key=lambda n: (-len(n), n)))
            self.spelling = re.compile(r"(?<![\w.-])(?:" + names + r")(?![\w-]|\.+[\w-])")

    def read_links(self, path):
        source = PurePosixPath(path)
        edges = set()
        try:
            data = Path(path).read_bytes()
            digest = hashlib.sha256(data).hexdigest()
            record = self.prior.get(path)
            if (isinstance(record, list) and len(record) == 2 and record[0] == digest
                    and isinstance(record[1], list)
                    and all(isinstance(p, str) and p in self.candidates for p in record[1])):
                self.current[path] = record
                return set(record[1])
            if source.suffix == ".py":
                stream = io.BytesIO(data)
                encoding, _ = tokenize.detect_encoding(stream.readline)
                stream.seek(0)
                with io.TextIOWrapper(stream, encoding=encoding) as reader:
                    text = reader.read()
                edges.update(self.candidates.intersection(imports(source, ast.parse(text, filename=path))))
            else:
                if b"\0" in data:  # Binary inputs are leaves, not source.
                    return edges
                text = data.decode("utf-8")
        except (FileNotFoundError, IsADirectoryError):
            # A deleted input or tracked directory symlink remains an input.
            # Neither contains script text to follow here.
            return edges
        except (OSError, SyntaxError, UnicodeError, LookupError, ValueError):
            return None  # The suite's inputs are not established.
        if self.spelling is None:
            for token in re.findall(r"[\w.-]+", text):
                if matches := self.by_name.get(token.rstrip(".")):
                    edges.update(matches)
        else:
            for name in self.spelling.findall(text):
                edges.update(self.by_name[name])
        self.current[path] = [digest, sorted(edges)]
        return edges

    def closure(self, root):
        pending, visited = [root], set()
        while pending:
            path = pending.pop()
            if path in visited:
                continue
            visited.add(path)
            if path not in self.links:
                self.links[path] = self.read_links(path)
            edges = self.links[path]
            if edges is None:
                return None
            pending.extend(edges - visited)
        return sorted(visited)


if __name__ == "__main__":
    candidates, roots = json.load(sys.stdin)
    # A new or deleted name can change how an untouched caller resolves a literal
    # or an import. Only reuse direct links for an identical reader and name set.
    cache = Path("target/script-inputs.json")
    enabled = len(sys.argv) > 1 and cache.parent.is_dir()
    version = json.dumps([sys.argv[1], sys.version, sorted(candidates)]).encode() if enabled else b""
    prior = read_cache(cache, version) if enabled else {}
    scripts = ScriptInputs(candidates, prior)
    json.dump({root: scripts.closure(root) for root in roots}, sys.stdout)
    if enabled and scripts.current != prior:
        write_cache(cache, version, scripts.current)
