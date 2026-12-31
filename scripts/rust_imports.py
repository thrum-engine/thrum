"""Resolve production module dependencies from xtask's Rust syntax records.

Every engine crate must form directed acyclic graphs of both files and modules. In the two
layered crates every production root, including inline roots, also needs a rank. Each rank
can import its own rank and the ones above it in the table.
"""
from collections import defaultdict
from contextlib import ExitStack, contextmanager
from copy import copy
from contextvars import ContextVar
from functools import cached_property, lru_cache
import gc
import hashlib
import json
import os
from operator import itemgetter
from pathlib import Path
import posixpath
import re
import subprocess
import tempfile
import tomllib
from typing import NamedTuple


TIER_2A = frozenset({"thrum-core", "thrum-sim2d", "thrum-sim3d", "thrum-dynamics3d",
                     "thrum-land", "thrum-nav", "thrum-npc"})
DEVICE_CRATES = frozenset({"web_time", "web_sys", "js_sys", "wgpu", "winit", "metal", "objc2",
                           "libc", "windows", "thrum_render"})
# The syntax tree describes imports from local crates. Only these standard-library
# names need a definition for a simulation's glob imports (for example time::*).
OUTSIDE_SIMULATION = {
    ("std", "env"), ("std", "os"), ("std", "net"), ("std", "fs"), ("std", "process"),
    ("std", "time", "Instant"), ("std", "time", "SystemTime"),
    ("std", "collections", "HashMap"), ("std", "collections", "HashSet"),
    ("std", "collections", "hash_map", "HashMap"), ("std", "collections", "hash_set", "HashSet"),
}
SIMULATION_GLOB_ITEMS = {p[:i] for p in OUTSIDE_SIMULATION for i in range(2, len(p) + 1)}
SIMULATION_ROOTS = tuple(f"crates/{name}/src/" for name in TIER_2A)


def simulation_path(parts):
    if parts and parts[0] == "":
        parts = parts[1:]
    return bool(parts) and (parts[0] in DEVICE_CRATES or (
        parts[0] == "std" and any(parts[:n] in OUTSIDE_SIMULATION for n in (2, 3, 4))
    ))


# The game module spans several layers. A new child must choose its own
# layer, even when it shares its last name with a root of the crate.
GAME = (
    "support ids data observation number time error names made logging choice list entity fault input notice player space space3d transform"
    " game::input game::observation",
    "definition content library prefab rule scene scenery settings level level3d doors3d assets bindings models rules_module"
    " game::assets game::definition game::rules_module",
    "run runtime simulation execution physics physics3d walkers3d weather solid_layer checked leaving seating work"
    " game::seating",
    "session game multiplayer playtest recording restart save labels idle admission crew queries seat"
    " game::crew game::multiplayer game::queries game::recording game::restart game::save game::seat game::session",
    "presentation frame screen screen_events figures sketch sound camera camera3d listen"
    " game::adapters game::figures game::screen",
    "host play dev reload prelude __derive"
    " game::dev game::host game::play game::reload",
)
RENDER = (
    "abi attribution capabilities device records monitor binding error memory render_config shader_constants shaders joined_text pass_key",
    "graph graph_record command_recording timing timestamp_permit",
    "resources pools products shared_gpu live_pipeline live_shaders history hook",
    "lighting atmosphere light light_group sun_path wetness look",
    "features synthetic solid sprite visibility pick",
    "frame governor contribution extract runtime_host apple_tile registry_audit",
    "runtime present cloud_sea drawn3d rain",
    "runtime_entry",
)
ROOTS = {"crates/thrum-game/src/": GAME, "crates/thrum-render/src/": RENDER}
SOURCE = re.compile(r"(?:crates|tools)/[^/]+/src/|site/games/[^/]+/src/")
SOURCE_ROOTS = ("crates/", "tools/", "site/games/")
RUNTIME = re.compile(r"crates/thrum-(?:game|core|render|app|animation|asset(?:-gpu)?|audio(?:-format)?|nav(?:-overlay)?|"
                     r"npc|land(?:-gpu)?|sim[23]d|dynamics3d|water(?:-model)?|clouds|cloud-model|controls|deformables|"
                     r"hearing|link|network|rain-model|river-model|scenery|sea(?:-model)?|transport|ui)/src/")
# Deleting a complete binding defeats a rest-pattern ban. Keep one
# compiler-checked decision at each hand-written storage boundary.
STATE_IO = frozenset(("clone_from", "encode_digest", "write_image", "read_image"))
CODECS = {
    **dict.fromkeys(("ScenePhaseState", "RosterState", "TransformHierarchy",
                     "EnvironmentState", "RandomStreams"), STATE_IO),
    "AuthorityState": STATE_IO | {"encode_with_resources"},
    "OfferBook": {"clone_from", "encode_entries"},
    "EntryCounts": {"write_image", "read_image", "restore"},
    "NavAuthorityState": {"write", "read"},
    "WorldShape": {"compare"},
    "TickInputs": {"clone_from", "discard_staged"},
    "InputQueue": {"discard_staged"},
}

# Every required field decision must also reject a rest binding.
OWNERS = {*CODECS, "FeatureCapabilities", "HostApp"}
# A fixed scheduler can own synchronization primitives and bounded work slots.
# The same structure cannot retain a keyed registry, or hide a mutable lazy table.
TABLES = {"OnceCell", "LazyCell", "OnceLock", "LazyLock", "HashMap", "HashSet", "BTreeMap",
          "BTreeSet", "IndexMap", "IndexSet", "DashMap", "DashSet", "SlotMap", "Slab", "Registry"}
LIVE = {"TestGame", "WorldRun", "RunSession", "WorldSeat", "Candidate"}
# Only the selected viewer reaches figure callbacks. A prediction also defines Presentation.
ALL_VIEWERS = {("presentation", "driver", "FrameDriver"), ("presentation", "Presentation"),
               ("frame", "ViewerScreen")}
TICK_AUTHORITY = {("runtime", "CommitPolicy"), ("runtime", "TripOutputs")}
MUTABLE = {"Mutex", "RwLock", "Cell", "RefCell", "UnsafeCell", "SyncUnsafeCell", "DashMap", "DashSet", "Registry"}
PRESENTER = re.compile(r"(?:^|::)(?:presentation|presenters?|host::(?:extract\w*|presentation)|"
                       r"game::play::hosted::(?:solids|drawn3d|extraction|figures|props|wheels)|"
                       r"playtest::(?:bot\w*|turns?))(?=::|$)")
TOKEN = re.compile(r"(?:r#)?(\w+)|([{},*])")


# The deterministic-profile text matcher also uses this small use-tree reader.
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


def module(path, entry="lib.rs"):
    name = str(path).replace(os.sep, "/")
    if name == entry:
        return ()
    parts = tuple(name.removesuffix(".rs").split("/"))
    return parts[:-1] if parts[-1] == "mod" else parts


def layer_root(rows, path):
    return path[:2] if rows is GAME and path[:1] == ("game",) else path[:1]


@lru_cache(maxsize=len(ROOTS))
def named_layers(rows):
    return {tuple(part.split("::")): rank for rank, row in enumerate(rows) for part in row.split()}


def layers(rows):
    by_name = named_layers(rows)

    def rank(path):
        if not path:
            return len(rows)  # The composition root.
        return by_name.get(layer_root(rows, tuple(path)))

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


def production(parsed, entry=""):
    """Interpret test-only declarations across files and inline scopes before checking any site."""
    children, external, scopes, blocked, inline = {}, {}, [], set(), set()
    # Standalone tools have a binary crate root. Keep its actual filename in diagnostics.
    entry = entry or ("lib.rs" if "lib.rs" in parsed else "main.rs")
    relative, _, root_file = entry.rpartition("/")
    directory = relative + "/" if relative else ""

    def physical(path):
        return module(path.removeprefix(directory), root_file)

    for path, modules in parsed.items():
        owner = physical(path)
        if not modules:
            blocked.add(owner)
        for info in modules:
            here = owner + tuple(info["scope"])
            scopes.append((here, path, info))
            if info["scope"]:
                inline.add(here)
            for declared, table in (("children", children), ("external", external)):
                for child, enabled in info[declared].items():
                    key = here + (child,)
                    table[key] = table.get(key, False) or enabled
    # A test-only physical file must neither erase a production inline alternative of the
    # same name nor gain production status from that alternative.
    blocked.difference_update(inline)
    blocked.update(name for name, enabled in children.items() if not enabled)

    def ordinary(owner, path):
        return external.get(physical(path)) is not False and not any(
            owner[:i] in blocked for i in range(len(owner) + 1))

    # A single physical file can implement a platform module and be compiled
    # a second time under a different name for tests. Keep each live route.
    alternatives = defaultdict(set)
    for owner, path, info in scopes:
        for name, literal, live in info.get("path_modules", ()):
            parent = directory + "/".join(owner) if info["scope"] else posixpath.dirname(path)
            destination = posixpath.normpath(posixpath.join(parent, literal))
            targets = alternatives[destination]
            if live and ordinary(owner, path):
                targets.add(owner + (name,))
    for owner, path, info in scopes:
        if path not in alternatives:
            if ordinary(owner, path):
                yield owner, path, info
            continue
        default = physical(path)
        targets = alternatives[path].copy()
        if external.get(default) and ordinary(owner, path):
            targets.add(default)
        for target in sorted(targets):
            yield target + tuple(info["scope"]), path, info


class Resolution(NamedTuple):
    """Keep ultimate providers separate from the module that lends the written name."""

    providers: tuple
    via: tuple = ()


class Crate:
    """Resolve module, item and alias paths in the union of production configurations.

    A name may have several providers (native, web, feature-on, feature-off). Keep all of them.
    An explicit name like bridge::Item consumes both bridge's binding and Item's provider.
    Private glob imports bring their supplying module and the items actually read from it.
    Layered crates refuse exported globs even without a reader.
    """

    def __init__(self, prefix, parsed, *, lexical=False, entry=""):
        self.prefix = prefix
        self.entry = entry
        self.simulation = prefix.startswith(SIMULATION_ROOTS)
        self.rows = ROOTS.get(prefix + entry)
        self.rank = layers(self.rows) if self.rows else None
        self.modules_in = parsed
        self.scopes = list(production(parsed, entry))
        self.files = defaultdict(list)
        for owner, path, _ in self.scopes:
            self.files[owner].append(path)
        self.test_only = parsed.keys() - {path for _, path, _ in self.scopes}
        self.modules = {k[:i] for k in self.files for i in range(len(k) + 1)}
        self.crate_names = {"crate"} | {n for owner, _, data in self.scopes if not owner for n in data["crate_names"]}
        self.named = {owner + (name,) for owner, _, data in self.scopes for name in data["definitions"]}
        self.imports, self.globs, self.aliases = defaultdict(list), defaultdict(list), defaultdict(list)
        self.storage, self.stored_aliases = defaultdict(list), defaultdict(list)
        self.choices = {}
        for owner, _, data in self.scopes:
            for alias in data["crate_names"]:
                self.imports[owner + (alias,)].append("crate")
            bindings = (data.get("lexical") if lexical else None) or data
            for _, text, local, _ in bindings["imports"]:
                if local == "*":
                    self.globs[owner].append(text)
                elif local != "_":
                    self.imports[owner + (local,)].append(text)
            for name, types, stored in data["aliases"]:
                self.stored_aliases[owner + (name,)].extend(stored)
                self.aliases[owner + (name,)].extend(types)
            for name, types in data["fields"]:
                self.storage[owner + (name,)].extend(types)
            for name, finite in data["choices"]:
                key = owner + (name,)
                self.choices[key] = self.choices.get(key, True) and finite
        self.resolved = {}
        self.reader = None
        self.observed = set()

    def observe(self, scope, name):
        # Even a failed lookup through an alias or a glob can start succeeding after an edit.
        # Treat physical alternatives and process-wide cell writes as outside readers too.
        if self.files.get(scope) != [self.reader]:
            self.observed.add("::".join(name))

    def resolve(self, owner, text, seen=()):
        """Resolve a path to the item or module it reads. Keep external names for the owner checks."""
        return self.resolution(owner, text, seen).providers

    def resolution(self, owner, text, seen=()):
        key = owner, text
        memo = self.reader, key
        if memo in self.resolved:
            return self.resolved[memo]
        if key in seen:
            return Resolution(())
        active = seen + (key,)
        parts = tuple(text.split("::"))
        head = parts[0]
        # In Rust 2018 and later ::name starts in the extern prelude. A
        # local module cannot hide it. Keep extern crate self aliases local.
        if head == "":
            if len(parts) < 2 or parts[1] not in self.crate_names:
                return Resolution((parts,))
            base, parts = (), parts[2:]
        elif head in self.crate_names:
            base, parts = (), parts[1:]
        elif head in {"self", "super"}:
            base = owner
            while parts and parts[0] in {"self", "super"}:
                if parts[0] == "super":
                    base = base[:-1]
                parts = parts[1:]
        else:
            base = owner
            if owner and (owner not in self.globs or (self.simulation and head == "std")):
                local = owner + parts[:1]
                self.observe(owner, local)
                if local not in self.named and local not in self.modules and local not in self.imports:
                    return Resolution((("",) + parts,))
        found = self.lookup(base, parts, active)
        if not seen:
            self.resolved[memo] = found
        return found

    def lookup(self, base, parts, seen, through_glob=False):
        # A pair of private glob imports can point at each other. Track the item being
        # sought separately from the import expressions used to reach it.
        key = base, parts
        if key in seen:
            return Resolution(())
        seen = seen + (key,)
        while parts:
            name = base + (parts[0],)
            self.observe(base, name)
            tail = parts[1:]
            if name in self.imports:
                found = set()
                for text in self.imports[name]:
                    for target in self.resolve(base, text, seen):
                        if tail and target in self.modules:
                            found.update(self.lookup(target, tail, seen).providers)
                        else:
                            found.add(target + tail)
                if name in self.named or name in self.modules:
                    found.add(name + tail)
                    return Resolution(tuple(sorted(found)))
                if found:
                    # Only the binding written in this path belongs to this reader.
                    # Later re-exports have edges at their own use declarations.
                    return Resolution(tuple(sorted(found)), base)
            if name in self.modules:
                through_glob = False
                base, parts = name, tail
                continue
            if name in self.named:
                return Resolution((name + tail,))
            if base in self.globs:
                found = set()
                for glob in self.globs[base]:
                    for src in self.resolve(base, glob, seen):
                        candidate = src + parts[:1]
                        self.observe(src, candidate)
                        if self.simulation:
                            external = candidate[1:] if candidate[0] == "" else candidate
                            if external in SIMULATION_GLOB_ITEMS:
                                found.add(src + parts)
                        if (src in self.globs or candidate in self.named
                                or candidate in self.modules or candidate in self.imports):
                            found.update(self.lookup(src, parts, seen, through_glob=True).providers)
                if found:
                    return Resolution(tuple(sorted(found)))
            # The following member may have been generated by a macro. Its explicit module
            # path is still an edge. A path relative to the current module stays local.
            return Resolution(() if through_glob else (base + parts,))
        return Resolution((base,))

    def names(self, owner, text, seen=(), *, fields=False):
        """Follow both use renames and aliases. Only storage checks inspect the fields of a type."""
        for target in self.resolve(owner, text.removesuffix("<()>")):
            if target and not (text.endswith("<()>") and target[-1] in {"Mutex", "RwLock"}):
                yield target[-1]
            if target in seen:
                continue
            for ty in self.aliases.get(target, ()):
                yield from self.names(target[:-1], ty, seen + (target,), fields=fields)
            if fields:
                for ty in self.storage.get(target, ()):
                    yield from self.names(target[:-1], ty, seen + (target,), fields=True)

    def defined(self, name):
        # A resolved alias can carry a tail past the module visited by lookup.
        # The checks that also consult that name must invalidate on its first definition.
        self.observe(name[:-1], name)
        return name in self.named

    def carries_live(self, owner, text):
        """Inspect the stored types once per item, including recursive records and aliases."""
        pending = list(self.resolve(owner, text))
        visited = set()
        while pending:
            target = pending.pop()
            if not target or target in visited:
                continue
            visited.add(target)
            if owner[:2] == ("game", "figures") and target in ALL_VIEWERS:
                return True
            # Candidate is also a common local domain name. Only a runtime candidate
            # carries a world by identity. Other records still get their fields checked.
            if target[-1] in LIVE and (target[-1] != "Candidate" or target[0] == "runtime"
                                       or not self.defined(target)):
                return True
            for table in (self.stored_aliases, self.storage):
                for ty in table.get(target, ()):
                    pending.extend(self.resolve(target[:-1], ty))
        return False

    def tick_authority(self, owner, text, seen=()):
        """Follow renames, type aliases and associated constructors to the actual runtime record."""
        for target in self.resolve(owner, text):
            if target[:2] in TICK_AUTHORITY:
                return True
            # Both Alias { .. } and Alias::default() can construct a record.
            for alias in (target, target[:-1]):
                if alias not in seen and any(self.tick_authority(alias[:-1], ty, seen + (alias,))
                                             for ty in self.aliases.get(alias, ())):
                    return True
        return False

    def policy(self, owner, types):
        """One optional fieldless startup choice carries no payload. Check every cfg branch."""
        if len(types) != 3:
            return False
        for ty, names in zip(types, ({"OnceLock", "OnceCell"}, {"Option"})):
            targets = self.resolve(owner, ty)
            if not targets or any(not t or t[-1] not in names or self.defined(t) for t in targets):
                return False
        candidates = self.resolve(owner, types[2])
        return bool(candidates) and all(self.choices.get(target) for target in candidates)

    def captures(self):
        """A process cell cannot retain an argument supplied by whichever game started first."""
        self.reader = None
        writes = set()
        for owner, _, data in self.scopes:
            for slot in data["stores"]:
                if "::" not in slot:
                    writes.add(owner + (slot,))  # Includes statics declared inside a function.
                writes.update(self.resolve(owner, slot))
        return writes

    def references(self, reused=()):
        for owner, path, data in self.scopes:
            if path in reused:
                continue
            self.reader = path
            imports = ((text, line) for line, text, _, _ in data["imports"])
            for values in (imports, data["paths"]):
                for text, line in values:
                    symbols, via = self.resolution(owner, text)
                    for symbol in symbols:
                        target = symbol
                        while target and target not in self.files:
                            target = target[:-1]
                        if target == owner:
                            continue
                        if not target and symbol and not self.defined(symbol[:1]):
                            # Unresolved names at the root are often external crates. A known
                            # rank still matters in incomplete trees (e.g. a deleted module).
                            if not self.rank or self.rank(symbol) is None:
                                continue
                            target = symbol[:1]
                        if target == via:
                            via = ()
                        yield owner, target, path, line, text
                    # Root aliases expose the public API. Only an item actually
                    # declared at the root charges that module above.
                    if via and via != owner:
                        yield owner, via, path, line, text

    def bindings(self, prior=None, reused=(), *, relocate=False):
        """Keep resolved dependencies, including physical providers of each cfg variant."""
        ids, roots, globs, edges = {}, [], [], []
        for owner, path, data in self.scopes:
            index = ids.setdefault((owner, path), len(ids))
            if not self.rows:
                continue
            root = layer_root(self.rows, owner)
            if owner and (owner == root or (root not in self.files and self.rank(owner) is None)):
                roots.append((index, data["line"]))
            for line, text, local, public in data["imports"]:
                if public and local == "*":
                    globs.append((index, line, text))
        if reused:
            locations, _, _, references = prior
            # Incomplete trees can have extra logical destinations after the physical ones.
            for owner, path in locations:
                if path is None:
                    ids[tuple(owner), path] = len(ids)
            edges = [row for row in references if locations[row[0]][1] in reused]
            if relocate:
                # A new inline scope shifts the indices of every file that follows.
                positions = [ids.get((tuple(owner), path)) for owner, path in locations]
                if any(positions[a] is None or positions[b] is None for a, b, _, _ in edges):
                    return None
                edges = [(positions[a], positions[b], line, text) for a, b, line, text in edges]
        for owner, target, path, line, text in self.references(reused):
            source = ids[owner, path]
            for file in self.files.get(target, (None,)):
                dest = ids.setdefault((target, file), len(ids))
                edges.append((source, dest, line, text))
        if reused:
            edges.sort(key=itemgetter(0))
        return list(ids), roots, globs, edges

    def graph(self):
        return check_graph(self.rows, self.bindings())

    def in_block(self, owner, block):
        """Overlay only this block's bindings. Sibling functions can use the same short name."""
        inner = copy(self)
        inner.resolved = {}
        inner.imports = self.imports.copy()
        inner.globs = self.globs.copy()
        local = {owner + (name,) for name in block["definitions"]}
        for key in local:
            inner.imports.pop(key, None)
        inner.named = self.named | local
        aliases = defaultdict(list)
        for _, text, name, _ in block["imports"]:
            if name == "*":
                inner.globs[owner] = [*inner.globs.get(owner, ()), text]
            else:
                aliases[owner + (name,)].append(text)
        inner.imports.update(aliases)
        return inner

    def simulation_lines(self, owner, bindings):
        # Resolve the original source of a name even if only its re-export changed.
        uses = [(text, line) for line, text, _, _ in bindings["imports"]]
        paths = bindings["paths"]
        uses.extend(paths.items() if isinstance(paths, dict) else paths)
        for text, line in uses:
            if any(simulation_path(target) for target in self.resolve(owner, text)):
                yield line
        for child in bindings.get("nested", ()):
            yield from self.in_block(owner, child).simulation_lines(owner, child)

    def owners(self, reused=()):
        simulation = self
        if self.simulation and any(data.get("lexical") for _, _, data in self.scopes):
            simulation = Crate(self.prefix, self.modules_in, lexical=True, entry=self.entry)
        named = set()
        writes = self.captures()
        for owner, path, data in self.scopes:
            if path in reused:
                if self.rows is GAME:
                    named.update(name for _, name in data["schemas"])
                continue
            self.reader = path
            if self.simulation:
                simulation.reader = path
                bindings = data.get("lexical") or data
                for line in sorted(set(simulation.simulation_lines(owner, bindings))):
                    yield "simulation-import", path, line
            if self.rows is GAME:
                if owner[:1] not in (("run",), ("runtime",)) and owner[:2] != ("game", "session"):
                    imports = ((name, line) for line, name, _, _ in data["imports"])
                    uses = (imports, data["types"].items(), data["paths"])
                    for line in sorted({line for group in uses for name, line in group
                                        if self.tick_authority(owner, name)}):
                        yield "tick-authority", path, line
                for line, name in data["schemas"]:
                    if not name or name in named:
                        yield "engine-schema", path, line
                    named.add(name)
                for line in sorted({line for line, text in data["schema_sources"]
                                    if not {"type_name", "module_path"}.isdisjoint(self.names(owner, text))}):
                    yield "engine-schema", path, line
                for line, target, job, records in data["codecs"]:
                    targets = set(self.names(owner, target))
                    required = {name for name in targets if job in CODECS.get(name, ())}
                    if job == "capture" and "Input" in targets and owner[:2] == ("game", "recording"):
                        required.add("TickInputs")
                    if required and any(
                            not any(name in (targets if record == "Self" else self.names(owner, record))
                                    for record in records)
                            for name in required):
                        yield "exhaustive-owner", path, line
                # New presentation roots inherit the same publication boundary. A few
                # host extractors and bot turns also operate as readers.
                if self.rank(owner) == self.rank(("presentation",)) or PRESENTER.search("::".join(owner)):
                    readers = [data["types"]]
                else:
                    # In a mixed module only the migrated bot turn is a reader. The legacy
                    # Playtest::bot callback and the session orchestrator still own a game.
                    readers = [types for target, types in data["readers"].items()
                               if (target == "@turn" and "playtest" in owner)
                               or "BotTurn" in self.names(owner, target)]
                for line in sorted({line for types in readers for ty, line in types.items()
                                    if self.carries_live(owner, ty)}):
                    yield "live-authority", path, line
            if self.rows is RENDER and owner:
                for line, layer in data["layers"]:
                    if owner[0] in ("graph", "timing") or (owner[0] in ("runtime", "present") and layer == "synthetic"):
                        yield "layering", path, line
            if self.rows:
                for line in data["redirected"]:
                    yield "path-attribute", path, line
            for line, record in data["updates"]:
                if not OWNERS.isdisjoint(self.names(owner, record)) or (
                        record == "Self" and any(n.startswith(("codec", "authority")) for n in owner)):
                    yield "exhaustive-owner", path, line
            for call, line in data["macros"]:
                if "thread_local" in self.names(owner, call):
                    yield "runtime-registry", path, line
            for line, name, mutable, types in data["statics"]:
                if (self.rows is GAME and owner == ("library",) and path == "library.rs" and name == "REGISTRY"
                        and not mutable and types == ["LazyLock", "Mutex", "Registry"]):
                    continue  # Raw declaration collection at library_set load, before compile.
                direct = {n for ty in types for n in self.names(owner, ty)}
                stored = {n for ty in types for n in self.names(owner, ty, fields=True)}
                initialized = (owner + (name,) in writes and not stored.isdisjoint({"OnceLock", "OnceCell"})
                               and not self.policy(owner, types))
                keyed = not TABLES.isdisjoint(stored) and not MUTABLE.isdisjoint(stored)
                if mutable or initialized or keyed or not MUTABLE.isdisjoint(direct):
                    yield "runtime-registry", path, line

    def facts(self, sources, previous):
        facts = {
            "prefix": self.prefix,
            "test_only": sorted(self.test_only),
            "owners": list(self.owners()) if RUNTIME.match(self.prefix) else [],
        }
        if self.rows:
            # Resolution depends on this ordered set of providers, declarations and
            # imports. A change to any of them invalidates *all* consumers in the crate.
            fields = [(owner, path, info["definitions"], [item[1:] for item in info["imports"]],
                       info["aliases"], info["children"], info["external"], info["crate_names"])
                      for owner, path, info in self.scopes]
            interface = hashlib.sha256(json.dumps(fields).encode()).hexdigest()
            digests = {path: sources.get(self.prefix + path)[0] for _, path, _ in self.scopes}
            reused = set()
            if previous.get("interface") == interface:
                reused = {p for p, digest in digests.items() if previous["digests"].get(p) == digest}
            facts.update(interface=interface, digests=digests, bindings=self.bindings(previous.get("bindings"), reused))
            # Reused edges keep every earlier lookup, including names with no provider yet.
            if reused:
                self.observed.update(previous["observed"])
            facts["observed"] = sorted(self.observed)
        else:
            # Smaller crates reuse unchanged answers and syntax. Resolve the whole
            # affected graph when its syntax changes, including every provider.
            facts["graph"] = [site[:3] for site in self.graph()]
        return facts


def check_graph(rows, bindings):
    """Check direction and strongly connected components of both graphs."""
    locations, roots, globs, references = bindings
    modules = [tuple(owner) for owner, _ in locations]
    ranks = list(map(layers(rows), modules)) if rows else [None] * len(modules)
    edges, files = defaultdict(dict), defaultdict(dict)
    seen = set()
    for source, line in roots:
        if ranks[source] is None:
            yield "module-direction", locations[source][1], line, modules[source], (), "assign a rank"
    for source, line, text in globs:
        yield "module-reexport", locations[source][1], line, modules[source], (), text + "::*"
    for source, dest, line, text in references:
        owner, target = modules[source], modules[dest]
        path, file = locations[source][1], locations[dest][1]
        a, b = ranks[source], ranks[dest]
        site = path, line, owner, target, text
        if a is not None and b is not None and a < b and (path, line, b) not in seen:
            seen.add((path, line, b))
            yield ("module-direction", *site)
        if file:
            edges[owner].setdefault(target, site)
            if path != file:
                files[path].setdefault(file, site)
    for site in dict.fromkeys((*cycles(edges), *cycles(files))):
        yield ("module-cycle", *site)


ROOT = Path(__file__).resolve().parents[1]
PARSER = ROOT / "tools/xtask/src/shape_syntax.rs"


def _parser_inputs(parser):
    return parser, *sorted(parser.with_suffix("").rglob("*.rs"))


def parser_version(*paths):
    """Match the Rust parser and its children, then include any extra policy readers."""
    session = _session.get()
    files = session.parser_inputs(PARSER) if session else _parser_inputs(PARSER)
    return policy_version(*files, *paths)


_session = ContextVar("rust_syntax", default=None)


def _version(*paths):
    digest = hashlib.sha256()
    for path in paths:
        digest.update(Path(path).read_bytes())
    return digest.hexdigest()


class ParserSession:
    def __init__(self, children):
        self.children = children
        self.requests = {}
        self.version = lru_cache(maxsize=8)(_version)
        self.parser_inputs = lru_cache(maxsize=2)(_parser_inputs)


def policy_version(*paths):
    """Fingerprint the guard source, once per fixed parser session or fresh for each CLI scan."""
    if session := _session.get():
        return session.version(*paths)
    return _version(*paths)


@contextmanager
def parser_session():
    """Share one parser across many small inventories, each with its own source snapshots."""
    with ExitStack() as children:
        token = _session.set(ParserSession(children))
        try:
            yield
        finally:
            _session.reset(token)


def syntax_record(line):
    """Treat bad transport records separately from diagnostics for invalid Rust."""
    try:
        record = json.loads(line)
    except ValueError as error:
        raise ValueError(f"unreadable Rust syntax reply: {error}") from error
    if isinstance(record, dict):
        if isinstance(record.get("files"), list) and isinstance(record.get("scopes"), list):
            return record
        if isinstance(record.get("error"), str) and isinstance(record.get("line"), int):
            return record
    raise ValueError("malformed Rust syntax reply")


def request_line(source):
    return (json.dumps(source.decode(), ensure_ascii=False) + "\n").encode()


def stream(session, exe, version, sources):
    """Read one reply per request. An empty line flushes through a record boundary."""
    requests = session.requests
    key = exe, version
    if key not in requests:
        if not exe.is_file():
            return None
        process = subprocess.Popen([exe, "shape-syntax"], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                   stderr=subprocess.PIPE, cwd=ROOT)
        process.stdin.write(b"\n")
        process.stdin.flush()
        if process.stdout.readline().rstrip() != version.encode():
            process.communicate()
            return None
        session.children.enter_context(process)

        @lru_cache(maxsize=512)
        def request(source):
            process.stdin.write(request_line(source) + b"\n")
            process.stdin.flush()
            return process.stdout.readline()

        requests[key] = request
    return [syntax_record(requests[key](source)) for source in sources]


@lru_cache(maxsize=4)
def parser_path(root, destination, windows):
    return root / destination / "debug" / ("xtask.exe" if windows else "xtask")


def parse(sources, version):
    """Use the same parser as ./dev quick, building it only for a cold standalone Python run."""
    session = _session.get()
    if not session:
        payload = b"".join(map(request_line, sources))
    windows = os.name == "nt"
    exe = parser_path(ROOT, os.environ.get("CARGO_TARGET_DIR", "target"), windows)
    for attempt in range(2):
        if session:
            rows = stream(session, exe, version, sources)
            if rows is not None:
                return rows
        elif exe.is_file():
            run = subprocess.run([exe, "shape-syntax"], input=payload, capture_output=True, cwd=ROOT)
            stamp, _, records = run.stdout.partition(b"\n")
            if stamp == version.encode():
                run.check_returncode()
                rows = [syntax_record(row) for row in records.splitlines()]
                if len(rows) != payload.count(b"\n"):
                    raise ValueError("wrong number of Rust syntax replies")
                return rows
        if not attempt:
            dev = ["pwsh", "-File", "./dev.ps1"] if windows else ["./dev"]
            subprocess.run([*dev, "cargo", "build", "--quiet", "--offline", "--locked", "--no-default-features",
                            "-p", "xtask"], check=True, cwd=ROOT)
    raise RuntimeError(f"{exe} did not provide the matching Rust syntax parser")


def cache_bytes(version, records):
    # These are JSON trees. Even cyclic dependencies are stored as integer
    # edges, never as Python containers referring to one another.
    body = json.dumps(records, separators=(",", ":"), check_circular=False).encode()
    return version.encode() + b"\n" + hashlib.sha256(body).hexdigest().encode() + b"\n" + body


def cache_records(version, data):
    stamp, check, body = data.split(b"\n", 2)
    if stamp == version.encode() and hashlib.sha256(body).hexdigest().encode() == check:
        return json.loads(body)
    return {}


def read_cache(path, version):
    try:
        return cache_records(version, path.read_bytes())
    except (OSError, ValueError):
        return {}


def write_cache(path, version, records):
    data = cache_bytes(version, records)
    with tempfile.NamedTemporaryFile(dir=path.parent, delete=False) as out:
        out.write(data)
    Path(out.name).replace(path)


class Sources:
    """One inventory's source snapshots. Reuse the bytes, never a timestamp, for lint caches."""

    def __init__(self, root):
        self.root = root
        self.entries = {}
        self.links = {}
        self.test_only = set()
        self.parsed = {}
        self.configuration = {}
        self.prefix = root.as_posix().rstrip("/") + "/"

    @cached_property
    def caching(self):
        return (self.root / "target").is_dir()

    def get(self, path):
        if path not in self.entries:
            with open(os.path.join(self.prefix, path), "rb") as source:
                raw = source.read()
            self.entries[path] = self.entry(raw)
        return self.entries[path]

    @staticmethod
    def entry(raw):
        return hashlib.sha256(raw).hexdigest(), raw

    def text(self, path, *, errors="strict"):
        """Share the exact source the parser saw, with the same newlines as Path.read_text()."""
        text = self.get(path)[1].decode(errors=errors)
        return text.replace("\r\n", "\n").replace("\r", "\n") if "\r" in text else text

    def toml(self, path, *, optional=False):
        """One read-only configuration for the callers selecting packages and Cargo targets."""
        if path not in self.configuration:
            try:
                self.configuration[path] = tomllib.loads(self.text(path))
            except FileNotFoundError:
                if optional:
                    return {}
                raise
        return self.configuration[path]

    def package_manifests(self, paths):
        """Read package declarations from this snapshot, keyed by their owning directory."""
        found = {}
        for path in paths:
            if path == "Cargo.toml" or path.endswith("/Cargo.toml"):
                manifest = self.toml(path)
                if "package" in manifest:
                    found[Path(path).parent] = manifest
        return found

    def symlink(self, path):
        return os.path.islink(os.path.join(self.prefix, path))

    def search_text(self, path):
        """Literal references in arbitrary files can include non-UTF-8 or missing inputs."""
        try:
            return self.text(path, errors="ignore")
        except OSError:
            return ""

    def declarations(self, paths):
        """Prime non-runtime Cargo targets in a batch, sharing links with the runtime guard.

        Rust snippets in unrelated fixtures may be intentionally ill-formed. Report a parse
        error only if the traversal actually reaches that file from a Cargo target.
        """
        pending = [path for path in paths if path not in self.links]
        if not pending:
            return
        version = parser_version()
        cache = self.root / "target/source-modules.json"
        previous = read_cache(cache, version) if self.caching else {}
        changed = {}
        for path in pending:
            digest, raw = self.get(path)
            if b"mod" not in raw and b"include" not in raw:
                self.links[path] = []
            elif path in previous and previous[path][0] == digest:
                self.links[path] = previous[path][1]
            else:
                changed[path] = raw
        if changed:
            for path, facts in zip(changed, parse(changed.values(), version), strict=True):
                links = facts.get("files", facts)
                self.links[path] = links
                previous[path] = [self.get(path)[0], links]
            if self.caching:
                write_cache(cache, version, previous)

    def links_from(self, file):
        path = file.as_posix().removeprefix(self.prefix)
        if path not in self.links:
            if not file.is_file():
                return None
            self.declarations([path])
        links = self.links[path]
        if isinstance(links, dict):
            raise ValueError(f"{path}:{links['line']}: unable to parse Rust syntax: {links['error']}")
        return links


def parse_files(paths, sources):
    pending = [path for path in paths if path not in sources.parsed]
    if not pending:
        return
    version = parser_version()
    replies = parse((sources.get(path)[1] for path in pending), version)
    for path, facts in zip(pending, replies, strict=True):
        if "error" in facts:
            raise ValueError(f"{path}:{facts['line']}: unable to parse Rust syntax: {facts['error']}")
        stamp = hashlib.sha256(json.dumps(facts, separators=(",", ":")).encode()).hexdigest()
        sources.parsed[path] = [facts, stamp]


def cache_name(prefix):
    """Nested Cargo packages must not replace their enclosing package's cache."""
    return prefix.removeprefix("crates/").removesuffix("/src/").rstrip("/").replace("/", ".")


def manifest(prefix):
    return prefix.removesuffix("/src/").rstrip("/") + "/Cargo.toml"


def cargo_source(prefix, sources):
    """Use the same manifest snapshot for target choice and cache identity."""
    try:
        return sources.get(manifest(prefix))
    except FileNotFoundError:
        return "", b""  # A syntax fixture need not be a Cargo package.


def syntax(root, prefix, paths, sources):
    """Parse only changed source files, including untracked additions."""
    version = parser_version()
    cache = root / "target" / (cache_name(prefix) + "-syntax.json")
    previous = read_cache(cache, version) if sources.caching else {}
    current, changed = {}, []
    for path in paths:
        digest = sources.get(path)[0]
        entry = previous.get(path)
        if entry and len(entry) == 3 and entry[0] == digest:
            sources.parsed[path] = entry[1:]
        else:
            changed.append(path)
    parse_files(changed, sources)
    for path in paths:
        facts, stamp = sources.parsed[path]
        current[path] = [sources.get(path)[0], facts, stamp]
        sources.links[path] = facts["files"]
    if sources.caching and (changed or previous.keys() != current.keys()):
        write_cache(cache, version, current)
    return {p[len(prefix):]: facts["scopes"] for p, (_, facts, _) in current.items()}


def grouped(paths, only):
    """Always inspect both layered DAGs, plus every target of the changed crates."""
    # Also recognise nested packages with src/lib.rs or a sibling Cargo.toml and lib.rs.
    def nested():
        known = set(paths)
        return tuple(prefix for path in paths if path.startswith("crates/") and path.endswith("/lib.rs")
                     and not SOURCE.match(path) and manifest(prefix := path.removesuffix("lib.rs")) in known)

    extra = ()
    if only is None:
        extra = nested()
        selected = SOURCE_ROOTS
    else:
        affected = set(ROOTS)
        for path in only:
            if not path.startswith(SOURCE_ROOTS) or not path.endswith((".rs", "/Cargo.toml")):
                continue
            if match := SOURCE.match(path):
                affected.add(match[0])
            else:
                extra = extra or nested()
                affected.update(prefix for prefix in extra if path.startswith(prefix))
                if path.endswith("/Cargo.toml"):
                    affected.add(path.removesuffix("Cargo.toml") + "src/")
        selected = tuple(affected)
    by_prefix = defaultdict(list)
    for path in paths:
        if path.endswith(".rs") and path.startswith(selected):
            if match := SOURCE.match(path):
                by_prefix[match[0]].append(path)
            else:
                for prefix in extra:
                    if path.startswith(prefix):
                        by_prefix[prefix].append(path)
    return by_prefix.items()


def binaries(prefix, parsed, sources):
    """A Cargo binary owns its own crate:: namespace, even beside a library."""
    config = sources.toml(manifest(prefix), optional=True)
    # An explicit executable need not have src/main.rs or anything under src/bin.
    names = {path.removeprefix("src/") for target in config.get("bin", ())
             if (path := posixpath.normpath(target.get("path", ""))).startswith("src/")}
    if config.get("package", {}).get("autobins", True):
        names.update(path for path in parsed if path == "main.rs" or
                     (path.startswith("bin/") and (path.count("/") == 1 or path.endswith("/main.rs"))))
    if "lib.rs" not in parsed:
        names.discard("main.rs")
    return names.intersection(parsed)


def target_sources(entry, prefix, parsed, sources):
    """Follow syn's file links in all configurations. Each executable can share children."""
    pending = [(entry, posixpath.dirname(entry))]
    seen = set()
    while pending:
        path, own = pending.pop()
        if path not in parsed or path in seen:
            continue
        seen.add(path)
        for _, kind, part in sources.links[prefix + path]:
            if kind == "module":
                child = posixpath.join(own, part)
                pending.extend(((child + ".rs", child), (child + "/mod.rs", child)))
            else:
                parent = own if kind == "inline" else posixpath.dirname(path)
                child = posixpath.normpath(posixpath.join(parent, part))
                pending.append((child, posixpath.dirname(child)))
    return seen


def crates(root, prefix, selected, sources):
    parsed = syntax(root, prefix, selected, sources)
    bins = {path: target_sources(path, prefix, parsed, sources) for path in sorted(binaries(prefix, parsed, sources))}
    if not bins:
        yield Crate(prefix, parsed)
        return
    entry = "lib.rs" if "lib.rs" in parsed else "main.rs"
    exclusive = set().union(*bins.values()) - target_sources(entry, prefix, parsed, sources)
    yield Crate(prefix, {path: scopes for path, scopes in parsed.items() if path not in exclusive})
    for path, files in bins.items():
        yield Crate(prefix, {file: parsed[file] for file in sorted(files)}, entry=path)


def same_routes(before, after):
    """Reuse a clean direction and cycle result only for the same two graphs.

    Cached arrays decode as lists. Compare each logical module and physical file
    at the same index, then the root and reference indices. Lines and spellings
    only locate diagnostics, so they cannot affect a previously clean result.
    """
    places, roots, globs, edges = before
    current, starts, exports, references = after
    if globs or exports or len(places) != len(current) or len(roots) != len(starts) or len(edges) != len(references):
        return False
    if any(path != file or tuple(owner) != tuple(current_owner)
           for (owner, path), (current_owner, file) in zip(places, current)):
        return False
    if any(old[0] != new[0] for old, new in zip(roots, starts)):
        return False
    return all(old is new or (old[0] == new[0] and old[1] == new[1]) for old, new in zip(edges, references))


def compact(facts, previous_clean=None):
    """Keep enough for the unchanged path, without decoding every dependency edge."""
    graph = facts.get("graph", [])
    if "bindings" in facts and not (previous_clean and same_routes(previous_clean, facts["bindings"])):
        graph = [r[:3] for r in check_graph(ROOTS[facts["prefix"]], facts["bindings"])]
    return {"prefix": facts["prefix"], "test_only": facts["test_only"],
            "owners": sorted(map(tuple, facts["owners"])), "graph": graph}


# These checks read the references of one consumer. Everything else, including
# new parser facts, may change another file's bindings or ownership checks.
# The lexical tree describes block-scoped imports for the simulation check.
# The layered crates resolve the top-level imports, aliases and stores below.
LOCAL = {"codecs", "lexical", "paths", "types", "readers", "updates", "layers", "redirected", "macros", "schema_sources"}


def declarations(scopes):
    return [{k: v for k, v in info.items() if k not in LOCAL} for info in scopes]


def local_names(owner, before, after, observed):
    """Changes to a definition or import stay local only if no other reader looked it up."""
    def names(info):
        return {(text, local) for _, text, local, _ in info["imports"]}

    if len(before) != len(after):
        return False
    for old, new in zip(before, after):
        if old | {"imports": new["imports"], "definitions": new["definitions"]} != new:
            return False
        changed = {name for _, name in names(old) ^ names(new)}
        changed.update(set(old["definitions"]) ^ set(new["definitions"]))
        if any(name == "*" or "::".join((*owner, *new["scope"], name)) in observed for name in changed):
            return False
    return True


def isolated_child(prefix, key, before, after, parsed, sources):
    """One new or removed inline module, with no route from an unchanged reader."""
    if len(before) > len(after):
        before, after = after, before
    if len(after) != len(before) + 1:
        return False
    i = next((i for i, old in enumerate(before) if old["scope"] != after[i]["scope"]), len(before))
    child = after[i]
    local = {"line", "scope", "definitions", "imports", "aliases", "fields", "choices", "statics"}
    if not child["scope"] or any(value for k, value in child.items() if k not in local):
        return False
    name = child["scope"][-1]
    # Include aliases and re-exports in the edited file, and physical paths and failed
    # lookups elsewhere. A coincidental spelling costs only a complete resolution.
    if not name.isascii() or name == "bin" or name in json.dumps(before):
        return False
    for old, new in zip(before, after[:i] + after[i + 1:]):
        if old["scope"] == child["scope"][:-1]:
            old = old | {"children": old["children"] | {name: True}}
        if old | {"line": new["line"], "imports": new["imports"]} != new:
            return False
        if [v[1:] for v in old["imports"]] != [v[1:] for v in new["imports"]]:
            return False
    word = name.encode()
    return all(name not in path and word not in sources.get(prefix + path)[1] for path in parsed if path != key)


def body_signature(data, crate_names):
    """For a sole, unambiguous leaf, retain all paths that can name this crate.

    Unqualified paths without a local binding resolve to the external prelude.
    Only a clean reader can ignore the positions of identical type reads.
    All other locations, declarations and ownership inputs stay exact.
    """
    if len(data) != 1:
        return None
    scope = data[0]
    names = {"", "self", "super", *crate_names, *scope["crate_names"], *scope["definitions"]}
    names.update(local for _, _, local, _ in scope["imports"])
    visible = [row for row in scope["paths"] if row[0].partition("::")[0] in names]
    readers = {reader: list(types) for reader, types in scope["readers"].items()}
    kept = scope | {"paths": visible, "types": list(scope["types"]), "readers": readers}
    return hashlib.sha256(json.dumps(kept, separators=(",", ":")).encode()).hexdigest()


def remember_reader(row, crate, key):
    """A second edit to the same body can leave every binding and decision intact."""
    owner = module(key)
    if (not owner or row["owners"] or len(crate.modules_in[key]) != 1
            or crate.files.get(owner) != [key] or owner in crate.globs
            or any(name[:-1] == owner for name in crate.modules)):
        return
    if sum(files.count(key) for files in crate.files.values()) != 1:
        return
    names = sorted(crate.crate_names)
    row["reader"] = (key, names, body_signature(crate.modules_in[key], names))


def rebind(prefix, changed, sources, previous, providers):
    """Reuse bindings only when no unchanged reader could observe a different provider.

    Keep both loan writes and schema names for checks that span multiple files.
    Always update locations, reference lines and owner decisions for later edits.
    """
    if prefix.startswith(SIMULATION_ROOTS):
        return False
    parsed = read_cache(providers, previous["providers"])
    if not parsed:
        return False
    row = previous["facts"][prefix]
    reader = row.pop("reader", None)
    if reader and len(changed) == 1 and changed[0] == prefix + reader[0]:
        key, names, stamp = reader
        if stamp == body_signature(sources.parsed[changed[0]][0]["scopes"], names):
            row["reader"] = reader
            row["digests"][key] = sources.get(changed[0])[0]
            return True
    # The shared table stays immutable until the next complete resolution. Keep the
    # edited local names with the bindings they produced, under the same digest.
    overrides = row.setdefault("overrides", {})
    parsed.update(overrides)
    observed = set(row["observed"])
    relocate = False
    for path in changed:
        key = path[len(prefix):]
        new = declarations(sources.parsed[path][0]["scopes"])
        if parsed.get(key) != new:
            if key not in parsed:
                return False
            if not local_names(module(key), parsed[key], new, observed):
                if len(changed) != 1 or not isolated_child(prefix, key, parsed[key], new, parsed, sources):
                    return False
                relocate = True
            # A path remap changes the logical name used by other readers.
            ordinary = {module(key) + tuple(info["scope"]) for info in parsed[key]}
            if any(tuple(owner) not in ordinary for owner, file in row["bindings"][0] if file == key):
                return False
            overrides[key] = new
            row["interface"] = None  # The broader fallback cannot reuse a pre-edit signature.
    for path in changed:
        parsed[path[len(prefix):]] = sources.parsed[path][0]["scopes"]
    crate = Crate(prefix, parsed)
    reused = parsed.keys() - {p[len(prefix):] for p in changed}
    bindings = crate.bindings(row["bindings"], reused, relocate=relocate)
    if bindings is None or (relocate and crate.test_only != set(row["test_only"])):
        return False
    row["bindings"] = bindings
    row["owners"] = [site for site in row["owners"] if site[1] in reused] + list(crate.owners(reused))
    row["observed"].extend(sorted(crate.observed - observed))
    if len(changed) == 1:
        remember_reader(row, crate, changed[0][len(prefix):])
    for path in changed:
        row["digests"][path[len(prefix):]] = sources.get(path)[0]
    return True


def binding_version(policy, syntax):
    """Never splice caches from concurrent checks of different source snapshots."""
    return policy + hashlib.sha256(json.dumps(syntax, separators=(",", ":")).encode()).hexdigest()


def snapshot(root, prefix, selected, sources, policy):
    """Read each source once, collecting the changed inputs to parse in one Rust invocation."""
    folder = root / "target"
    package = cache_name(prefix)
    answer = folder / (package + "-resolved.json")
    prior = read_cache(answer, policy) if sources.caching else {}
    current = {path: sources.get(path)[0] for path in selected}
    if not prior or current.keys() != prior["inputs"].keys():
        return answer, current, prior, None
    changed = [path for path, digest in current.items() if digest != prior["inputs"][path]]
    return answer, current, prior, changed


def answers(root, prefix, selected, sources, policy, snapshot):
    """Reuse an untouched graph only when the parser verifies every changed file."""
    answer, current, prior, changed = snapshot
    if changed is not None and all(sources.parsed[path][1] == prior["syntax"][path] for path in changed):
        if changed:
            prior["inputs"] = current
            write_cache(answer, policy, prior)
        sources.links.update(prior["links"])
        return prior["targets"]
    folder, package = answer.parent, cache_name(prefix)
    cache = folder / (package + "-bindings.json")
    providers = folder / (package + "-providers.json")
    stored = read_cache(cache, binding_version(policy, prior["syntax"])) if prior and prefix in ROOTS else {}
    before = stored.get("facts", {}).get(prefix, {}).get("bindings")
    clean = {}
    if (before and changed and set(changed).isdisjoint(stored.get("companions", ()))
            and rebind(prefix, changed, sources, stored, providers)):
        # The binding cache is keyed by the full prior syntax. Never carry a
        # diagnostic forward: even a shifted line needs a fresh report.
        if all(not t["graph"] for t in prior["targets"]):
            clean[prefix] = before
        syntax = prior["syntax"]
        sources.links.update(prior["links"])
        for path in changed:
            data, syntax[path] = sources.parsed[path]
            sources.links[path] = data["files"]
    else:
        previous = stored.get("facts", {})
        stored = {"facts": {}}
        live = set()
        for crate in crates(root, prefix, selected, sources):
            key = prefix + crate.entry
            stored["facts"][key] = crate.facts(sources, previous.get(key, {}))
            live.update(crate.modules_in.keys() - crate.test_only)
            if crate.entry:
                stored.setdefault("companions", []).extend(prefix + path for path in crate.modules_in)
            if sources.caching and crate.rows:
                # The provider table is immutable across a sequence of body-only edits.
                definitions = {p: declarations(info) for p, info in crate.modules_in.items()}
                stored["providers"] = binding_version(policy, current)
                write_cache(providers, stored["providers"], definitions)
        # Any production use wins over a test-only declaration in a sibling target.
        for facts in stored["facts"].values():
            facts["test_only"] = sorted(set(facts["test_only"]) - live)
        syntax = {path: sources.parsed[path][1] for path in selected}
    targets = [compact(row, clean.get(row["prefix"])) for row in stored["facts"].values()]
    if sources.caching:
        links = {path: sources.links[path] for path in selected}
        if prefix in ROOTS:
            write_cache(cache, binding_version(policy, syntax), stored)
        write_cache(answer, policy, {"inputs": current, "syntax": syntax, "targets": targets, "links": links})
    return targets


@contextmanager
def resolving():
    # The temporary syntax trees, maps and bindings are acyclic. Repeated cycle
    # collections while decoding them cost more than resolving an edited body.
    enabled = gc.isenabled()
    try:
        gc.disable()
        yield
    finally:
        if enabled:
            gc.enable()


def scan(root, paths, only, test_only=None, sources=None):
    groups = grouped(paths, only)
    if not groups:
        return
    sources = sources or Sources(root)
    policy = parser_version(__file__)
    versions = {prefix: policy + cargo_source(prefix, sources)[0] for prefix, _ in groups}
    changed = None if only is None else set(only)
    snapshots = {prefix: snapshot(root, prefix, selected, sources, versions[prefix]) for prefix, selected in groups}
    parse_files([path for _, _, _, changed in snapshots.values() for path in changed or ()], sources)
    for prefix, selected in groups:
        with resolving():
            targets = answers(root, prefix, selected, sources, versions[prefix], snapshots[prefix])
        for facts in targets:
            base = facts["prefix"]
            excluded = {base + file for file in facts["test_only"]}
            sources.test_only.update(excluded)
            if test_only is not None:
                test_only.update(excluded)
            live_edit = changed is None or any(p.startswith(base) and p in changed and p not in excluded for p in selected)
            for rule, file, line in facts["graph"]:
                yield rule, base + file, line
            for rule, file, line in facts["owners"]:
                if rule != "runtime-registry" or live_edit:
                    yield rule, base + file, line


def main():
    """Name both ends of each dependency for the contributor moving a shared decision."""
    import argparse
    parser = argparse.ArgumentParser(description=__doc__)
    root = Path.cwd()
    parser.add_argument("crate", choices=sorted(p.parent.name.removeprefix("thrum-")
                                               for p in (root / "crates").glob("thrum-*/src")))
    parser.add_argument("--all", action="store_true", help="show legal dependencies too")
    args = parser.parse_args()
    prefix = f"crates/thrum-{args.crate}/src/"
    paths = sorted(p.relative_to(root).as_posix() for p in (root / prefix).rglob("*.rs"))
    if not paths:
        parser.error("run from a Thrum checkout")
    sources = Sources(root)
    for crate in crates(root, prefix, paths, sources):
        if args.all:
            rows = (("dependency", file, line, source, target, text)
                    for source, target, file, line, text in crate.references())
        else:
            rows = crate.graph()
        for rule, file, line, source, target, text in sorted(rows):
            print(rule, file, line, "::".join(source), "::".join(target), text, sep="\t")


if __name__ == "__main__":
    main()
