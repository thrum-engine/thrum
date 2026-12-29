"""Rust module imports for the two composition crates. The caller masks comments, strings and test modules."""
from collections import defaultdict
import hashlib
import json
from pathlib import Path
import re
import tempfile


# Each row can import the rows above it. Intermediate modules can stay at the same level if acyclic.
GAME = (
    "support ids data observation number time error names made logging choice list entity fault input notice player space space3d transform",
    "definition content library prefab rule scene scenery settings level level3d doors3d assets bindings models rules_module",
    "run runtime simulation execution physics physics3d walkers3d weather solid_layer checked leaving seating work",
    "session game multiplayer playtest recording restart save labels idle",
    "presentation frame screen screen_events figures sketch sound camera camera3d listen",
    "host play dev reload",
)
RENDER = (
    "abi capabilities device records monitor binding error memory render_config shader_constants shaders joined_text pass_key",
    "graph graph_record command_recording timing timestamp_permit",
    "resources pools products shared_gpu live_pipeline live_shaders history hook",
    "lighting atmosphere light light_group sun_path wetness look",
    "features synthetic solid sprite visibility pick",
    "runtime_host runtime present frame governor contribution extract apple_tile registry_audit cloud_sea drawn3d rain",
)
ROOTS = {"crates/thrum-game/src/": GAME, "crates/thrum-render/src/": RENDER}
# A restricted visibility names an ancestor, without reading anything from it.
PATHS = re.compile(r"(?P<scope>\bpub\s*\(\s*in\s+(?:crate|super|self)(?:\s*::\s*(?:r#)?\w+)*\s*\))|"
                   r"\buse\s+(?=[\w:{])(?P<tree>[^;]+);|\b(?:super|crate|self)(?:\s*::\s*(?:r#)?\w+)+")
TOKEN = re.compile(r"(?:r#)?(\w+)|([{},*])")
EXPORT = re.compile(r"\bpub(?:\s*\([^)]*\))?\s*$")


def tree(text):
    """Parse nested UseTree branches, including group-local self, renames and glob leaves."""
    parents, branch, rename, alias = [], (), False, None
    for word, mark in TOKEN.findall(text):
        if word == "as":
            rename = True
        elif rename:
            alias, rename = word, False
        elif word or mark == "*":
            branch += (word or mark,)
        elif mark == "{":
            parents.append(branch)
        else:
            if branch and (not parents or branch != parents[-1]):
                yield branch, alias
            if mark == "}" and parents:
                parents.pop()
            branch, alias = (parents[-1] if parents else ()), None
    if branch:
        yield branch, alias


def imports(code):
    """Record all paths before resolving any, so the file order and an unchanged re-export cannot hide an edge."""
    for match in PATHS.finditer(code):
        if match["scope"]:
            continue
        reexport = match["tree"] and EXPORT.search(code, max(0, match.start() - 72), match.start())
        line = code.count("\n", 0, match.start()) + 1
        for parts, alias in tree(match["tree"] or match[0]):
            if parts[0] in ("std", "core", "alloc"):
                continue
            yield line, parts, alias, bool(reexport)


def module(path):
    parts = Path(path).with_suffix("").parts
    return parts[:-1] if parts[-1] in ("lib", "mod") else parts


def resolve_relative(owner, parts, known):
    path = ()
    if parts[0] in ("self", "super") or owner + parts[:1] in known:
        path = owner
    for part in parts:
        if part == "super":
            path = path[:-1]
        elif part == "crate":
            path = ()
        elif part != "self":
            path += (part,)
    return path


def follow(path, aliases):
    """Resolve a renamed or re-exported module as well as a re-exported item."""
    seen = set()
    while path:
        for i in range(1, len(path) + 1):
            prefix = path[:i]
            if prefix in aliases and prefix not in seen:
                seen.add(prefix)
                path = aliases[prefix] + path[i:]
                break
        else:
            break
    return path


def layers(rows):
    by_name = {part: rank for rank, row in enumerate(rows) for part in row.split()}

    def rank(path):
        if rows is GAME and len(path) > 1 and path[0] == "game":
            return by_name.get(path[1], by_name["game"])
        return by_name.get(path[0]) if path else None

    return rank


def cycles(edges):
    """Return all edges within a nontrivial strongly connected component (Tarjan)."""
    active, stack, ids, low = set(), [], {}, {}

    def visit(node):
        ids[node] = low[node] = len(ids)
        stack.append(node)
        active.add(node)
        for dest in edges.get(node, ()):
            if dest not in ids:
                yield from visit(dest)
                low[node] = min(low[node], low[dest])
            elif dest in active:
                low[node] = min(low[node], ids[dest])
        if ids[node] == low[node]:
            group = set()
            while node not in group:
                member = stack.pop()
                active.remove(member)
                group.add(member)
            if len(group) > 1:
                for source in sorted(group):
                    for target, site in edges[source].items():
                        if target in group:
                            yield site
    for node in edges:
        if node not in ids:
            yield from visit(node)


def graph(rows, parsed):
    rank = layers(rows)
    sources, aliases, blocked = {}, {}, set()
    for path, (skip, children, uses, _) in parsed.items():
        owner = module(path)
        if skip:
            blocked.add(owner)
        blocked.update(owner + (child,) for child in children)
        sources[owner] = path, uses
    for key in list(sources):
        if any(key[:i] in blocked for i in range(1, len(key) + 1)):
            del sources[key]
    if rows == GAME:
        named = set()
        for path, _ in sorted(sources.values()):
            for line, name in parsed[path][3]:
                if not name or name in named:
                    yield "engine-schema", path, line
                named.add(name)
    refs = []
    for owner, (path, uses) in sources.items():
        for line, parts, alias, exported in uses:
            origin = resolve_relative(owner, tuple(parts), sources)
            if not origin:
                continue
            if exported:
                local = owner + (alias or origin[-1],)
                if local != origin:
                    aliases[local] = origin
            # A facade forwarding its public items doesn't consume them.
            if owner:
                refs.append((owner, path, line, origin))
    edges = defaultdict(dict)
    seen = set()
    for owner, path, line, origin in refs:
        target = follow(origin, aliases)
        if not target:
            continue
        a, b = rank(owner), rank(target)
        if a is not None and b is not None and a < b and (path, line, b) not in seen:
            seen.add((path, line, b))
            yield "module-direction", path, line
        while target and target not in sources:
            target = target[:-1]
        if target and target != owner:
            edges[owner].setdefault(target, (path, line))
    for path, line in cycles(edges):
        yield "module-cycle", path, line


def scan(root, paths, prefix, parse, quick):
    """Reuse only content-identical syntax. Always resolve the complete production graph, even on a one-file edit."""
    selected = [p for p in paths if p.startswith(prefix) and p.endswith(".rs")]
    if not selected:
        return
    cache = root / "target" / (prefix.split("/")[1] + "-imports.json")
    previous = {}
    if cache.parent.is_dir():
        version = hashlib.sha256(Path(__file__).read_bytes() + Path(__file__).with_name("shape_matchers.py").read_bytes()).hexdigest()
        if quick and cache.is_file():
            try:
                stored = json.loads(cache.read_bytes())
                if stored.get("version") == version and isinstance(stored.get("files"), dict):
                    previous = stored["files"]
            except (OSError, KeyError, ValueError, AttributeError):
                pass
    current = {}
    for path in selected:
        text = (root / path).read_bytes()
        stamp = hashlib.sha256(text).hexdigest()
        entry = previous.get(path)
        if not isinstance(entry, list) or len(entry) != 2 or entry[0] != stamp:
            entry = (stamp, parse(text.decode()))
        current[path] = entry

    def resolve():
        parsed = {p[len(prefix):]: data for p, (_, data) in current.items()}
        return list(graph(ROOTS[prefix], parsed))

    try:
        problems = resolve()
    except (ValueError, KeyError, IndexError, TypeError, AttributeError):
        if quick and previous:
            yield from scan(root, paths, prefix, parse, False)
            return
        raise
    if cache.parent.is_dir() and previous != current:
        with tempfile.NamedTemporaryFile(dir=cache.parent, delete=False) as output:
            output.write(json.dumps(dict(version=version, files=current), separators=(",", ":")).encode())
        Path(output.name).replace(cache)
    for rule, path, line in problems:
        yield rule, prefix + path, line
