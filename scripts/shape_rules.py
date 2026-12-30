"""Count recurring code shapes and hold their first-parent historical low marks.

    python3 scripts/shape_rules.py check       every rule, over the repository
    python3 scripts/shape_rules.py check --only PATH...  the same checks as a changed-file run
    python3 scripts/shape_rules.py tighten     record lower counts; it never grants a higher one
    python3 scripts/shape_rules.py inventory   print the counts
"""
import argparse
from collections import Counter
from functools import lru_cache
import hashlib
import io
import json
import os
from pathlib import Path
import re
import subprocess
import sys
from typing import NamedTuple

import device_tests

import rust_imports
from checkout_files import files_in, git, owns_history
from package_reach import PATTERNS, advice, external_boundary
from shape_matchers import (
    CODE, NEXTEST, RULES, SOURCE_SUFFIXES, TextSites, architecture_sites, dependency_sites, extra_test_binaries,
    feature_forwarding, game_names, history_names, limit_exempt, line_of,
    rust_sites, test_edge_sites, test_flags, uncalled_scripts, unrun_benches,
)

BASELINE = ".config/shape-baseline.json"
ROOT = Path(__file__).resolve().parents[1]
# The one script that may wake the display or hold it awake, and what does so when it is started.
LEASES = "scripts/background_launch.py"
# Quoted in a list of arguments, or a shell's own command.
WAKE_PROGRAM = re.compile(r"caffeinate\b")
WAKES = re.compile(
    rf"""["'](?:/usr/bin/)?{WAKE_PROGRAM.pattern}["']"""
    rf"|^\s*(?:exec\s+)?(?:/usr/bin/)?{WAKE_PROGRAM.pattern}\s+-", re.MULTILINE,
)


@lru_cache(maxsize=2048)
def local_path(relative):
    """Only share lexical components, never a resolution or stat from an earlier scan."""
    return Path(relative)


@lru_cache(maxsize=256)
def ancestors(relative):
    return tuple(local_path(relative).parents)


def manifests_in(root, paths, sources=None):
    """Each package's manifest, by its folder."""
    sources = sources or rust_imports.Sources(root)
    found = {}
    for path in paths:
        if path == "Cargo.toml" or path.endswith("/Cargo.toml"):
            manifest = sources.toml(path)
            if "package" in manifest:
                found[local_path(path).parent] = manifest
    return found


def manifest_paths(paths, only, registry):
    """Select the changed packages and their nested owners, including deleted sources.

    Test inventory and manifest changes need all packages. The game identifier check also
    needs the registered game's manifest on any run.
    """
    if only is None or device_tests.INVENTORY in only or any(p.endswith("Cargo.toml") for p in only):
        return paths
    manifests = [p for p in paths if p.endswith("/Cargo.toml")]
    if not manifests:
        return []
    parents = {folder.as_posix() for p in only for folder in ancestors(p)}
    prefixes = tuple(p[:-len("Cargo.toml")] for p in manifests if p.rpartition("/")[0] in parents)
    boundary = registry.get("boundaries", {})
    proving = registry.get("packages", {}).get(boundary.get("proving_ground"), {})
    games = {boundary.get("game_manifest"), proving.get("manifest")}
    return [p for p in manifests if p in games or p.startswith(prefixes)]


def inventory(root, only=None, known=None, sources=None):
    """Check both ranked crates and every changed crate, including their unchanged readers."""
    paths = everything = files_in(root) if known is None else known
    sources = sources or rust_imports.Sources(root)

    def configuration(path):
        return sources.toml(path, optional=path not in everything)

    registry = configuration(".config/architecture.toml")
    cargo = configuration("Cargo.toml")
    workspace = cargo.get("workspace", {}).get("dependencies", {})
    selected = paths if "package" in cargo else manifest_paths(paths, only, registry)
    manifests = manifests_in(root, selected, sources)
    local = TextSites(sources, reuse=only is None and sources.caching)
    game_name = game_names(local, registry, manifests)
    sites = {name: [] for name in RULES}
    refusals = []
    test_only = set()
    for rule, path, line in architecture_sites(root, paths, only, test_only, sources):
        sites[rule].append((path, line))
    sites["feature-forwarding"] = list(feature_forwarding(root, only, everything, sources, test_only))
    if only is None:
        sites["script-caller"] = [(p, 1) for p in uncalled_scripts(local, paths)]
        sites["bench-runner"] = list(unrun_benches(root, paths, manifests, sources))
        sites["test-binary"] = extra_test_binaries(sources, paths, manifests)
    # A newly added test can silently disappear when the owning library
    # disables its test binary. Inspect every sibling even on a deletion.
    affected = manifests
    if only is not None:
        only = set(only)
        if manifests:
            owners = {parent for name in only if name.endswith((".rs", "Cargo.toml")) for parent in ancestors(name)}
            affected = {folder: manifest for folder, manifest in manifests.items() if folder in owners}
        paths = [path for path in paths if path in only]
    refusals += [(path, line, "test-flags", why) for path, line, why in test_flags(everything, affected, sources)]
    if only is None or NEXTEST in only:
        sites["limit-exempt"], refused = limit_exempt(sources, paths)
        refusals += [(path, line, "limit-exempt", why) for path, line, why in refused]
    changed = None if only is None or device_tests.INVENTORY in only else only
    refusals += [(path, line, device_tests.RULE, why)
                 for path, line, why in device_tests.guard(root, everything, manifests, changed, sources)]
    for relative in paths:
        path = local_path(relative)
        if not path.parts or path.parts[0] not in {"crates", "examples", "tests", "tools", "scripts"} \
                or path.parts[:2] == ("tests", "fixtures"):
            continue
        if path.parts[0] == "crates" and game_name and path.suffix in SOURCE_SUFFIXES | {".toml", ".md", ".json"}:
            for line, name in game_name(relative):
                sites["game-names"].append((relative, line))
                refusals.append((relative, line, "game-names", f"game name {name!r}"))
        # A link is judged where its file is.
        if path.suffix == ".rs" and not sources.symlink(relative):
            testing = relative in test_only if rust_imports.RUNTIME.match(relative) else None
            matches = rust_sites(local, relative, manifests, registry, testing)
            for rule, line in local.locations(relative, matches):
                sites[rule].append((relative, line))
        if any(CODE.search(part) for part in path.parts):
            sites["history-names"].append((relative, 1))
        if path.parts[0] == "scripts" and path.suffix != ".md" and not path.stem.startswith("test_") and relative != LEASES:
            source = sources.search_text(relative)
            # Skip the multiline expression on scripts that never name the program.
            if WAKE_PROGRAM.search(source):
                sites["display-wake"].extend((relative, line_of(source, hit.start())) for hit in WAKES.finditer(source))
        if path.suffix in {".py", ".mjs", ".js", ".sh", ".ps1", ".toml", ".html", ".wgsl", ".metal",
                           ".swift", ".c", ".h", ".cpp", ".mm", ".ts", ".tsx", ".jsx", ".kt"}:
            matches = local.facts(relative, None) if path.suffix == ".wgsl" else history_names(sources.text(relative))
            for rule, line in local.locations(relative, matches):
                sites[rule].append((relative, line))
        if path.name == "Cargo.toml":
            manifest = manifests.get(path.parent, {})
            text = sources.text(relative)
            for alias in test_edge_sites(manifest, workspace, registry):
                match = re.search(r'(?m)^\s*' + re.escape(alias) + r'\s*=', text)
                sites["test-crate-edges"].append((relative, text.count("\n", 0, match.start()) + 1 if match else 1))
            fields = [(key, manifest.get("package", {}).get(key, "")) for key in ("name", "description")]
            fields.append(("name", manifest.get("lib", {}).get("name", "")))
            for kind in ("bin", "test", "bench", "example"):
                fields.extend(("name", target.get("name", "")) for target in manifest.get(kind, []))
            for key, value in fields:
                if isinstance(value, str) and CODE.search(value):
                    offset = text.find(value)
                    if offset < 0:
                        match = re.search(r'(?m)^\s*' + key + r'\s*=', text)
                        offset = match.start() if match else 0
                    sites["history-names"].append((relative, text.count("\n", 0, offset) + 1))
            if path.parts[0] == "crates" and path.parts[1] != "thrum-cli":
                for name, dependency in dependency_sites(manifest, path.parent):
                    if isinstance(dependency, dict) and dependency.get("workspace"):
                        dependency = workspace.get(name, {})
                        base = Path(".")
                    else:
                        base = path.parent
                    if isinstance(dependency, dict) and "path" in dependency:
                        destination = (root / base / dependency["path"]).resolve()
                        if destination.is_relative_to(root / "examples") or destination.is_relative_to(root / "tests"):
                            match = re.search(r'(?m)^\s*' + re.escape(name) + r'\s*=', text)
                            sites["package-reach"].append((relative, text.count("\n", 0, match.start()) + 1 if match else 1))
    local.save()
    counts = {}
    for rule, hits in sites.items():
        files = dict(sorted(Counter(path for path, _ in hits).items())) if hits else {}
        counts[rule] = {"version": RULES[rule][0], "files": files}
    # Refusals ride beside the sites: no count records them, and check() fails on any.
    sites["refused"] = refusals
    return {"schema": 1, "rules": counts}, sites


def stored_baselines(root, revisions):
    """Read the first-parent baselines in one Git process, in log order.

    A commit may have deleted the file. Keep looking back through the
    deletion, rejecting malformed or incomplete replies.
    """
    refs = [f"{revision}:{BASELINE}" for revision in revisions]
    result = subprocess.run(["git", "-C", str(root), "cat-file", "--batch"],
                            input="".join(f"{ref}\n" for ref in refs).encode(),
                            capture_output=True, check=True)
    stream = io.BytesIO(result.stdout)
    for revision, ref in zip(revisions, refs):
        header = stream.readline()
        if header == f"{ref} missing\n".encode():
            continue
        _, kind, size = header.split()
        if kind != b"blob":
            raise ValueError(f"{ref}: expected a baseline file")
        data = stream.read(int(size))
        if stream.read(1) != b"\n":
            raise ValueError(f"{ref}: incomplete Git response")
        yield revision, data


def baseline_blobs(root, revisions):
    for revision, data in history(root).baselines(revisions):
        ref = f"{revision}:{BASELINE}"
        try:
            past = json.loads(data)
        except ValueError as error:
            raise ValueError(f"{ref}: invalid JSON: {error}") from error
        if not valid_registry(past, historical=True):
            raise ValueError(f"{ref}: invalid historical rule registry or count")
        yield revision, past


MODULE_RULES = ("module-cycle", "module-direction")


def budgets(rule, entry):
    """A module move may carry its sites inside its crate. The two DAGs have separate goals."""
    files = entry["files"]
    yield "", files
    if rule in MODULE_RULES:
        for root in rust_imports.ROOTS:
            # Include a zero, even when this root has never had a violation.
            yield root, {path: count for path, count in files.items() if path.startswith(root)}


@lru_cache(maxsize=8)
def historical_lows(root, revision):
    """Reuse only immutable, full first-parent walks. Never cache the tree or the current HEAD."""
    # A new HEAD, changed counting code or a different set of DAGs makes
    # a different history. No working-tree allowance is in this cache.
    cache = root / "target" / "shape-history.json"
    stamp = hashlib.sha256(Path(__file__).read_bytes() + revision.encode()
                           + repr(tuple(rust_imports.ROOTS)).encode()).hexdigest()
    if saved := rust_imports.read_cache(cache, stamp):
        return {(rule, version, scope): (sum(files.values()), files, at)
                for rule, version, scope, files, at in saved}
    revisions = history(root).revisions(revision)
    lows = {}
    for revision, past in baseline_blobs(root, revisions):
        for rule, entry in past["rules"].items():
            for scope, files in budgets(rule, entry):
                key = rule, entry["version"], scope
                total = sum(files.values())
                if key not in lows or total <= lows[key][0]:
                    lows[key] = (total, files, revision)
    if cache.parent.is_dir():
        rust_imports.write_cache(cache, stamp, [[*key, files, at] for key, (_, files, at) in lows.items()])
    return lows


class Tip(NamedTuple):
    shallow: bool
    revision: str | None


class History:
    """Read immutable commits from the source checkout or its linked worktree."""

    def __init__(self, root):
        self.root = root

    def head(self):
        tip = git(self.root, "rev-parse", "--is-shallow-repository", "--verify", "HEAD")
        lines = tip.stdout.splitlines()
        return Tip(lines[:1] == ["true"], None if tip.returncode else lines[-1])

    def revisions(self, revision):
        result = git(self.root, "log", "--first-parent", "--format=%H", revision, "--", BASELINE)
        if result.returncode:
            raise ValueError(f"cannot read {BASELINE} history: {result.stderr.strip()}")
        return result.stdout.splitlines()

    def baselines(self, revisions):
        return stored_baselines(self.root, revisions)

    def contents(self, revision, path):
        shown = git(self.root, "show", f"{revision}:{path}")
        if not shown.returncode:
            return shown.stdout


def history(root):
    if owns_history(root):
        return History(root)


def head(root):
    if archive := history(root):
        return archive.head()


def history_errors(root, baseline, sites=None, *, current=None):
    if current is None:
        current = head(root)
    if current is None:
        return [], "shape_rules: no Git history; tree counts only"
    # Reject shallow history rather than silently lose a rule's accepted low mark.
    shallow, revision = current
    if shallow:
        return ["shape_rules: fetch full history before checking the ratchet"], ""
    if not revision:
        return [], "shape_rules: no committed baseline yet; registering rules"
    try:
        lows = historical_lows(root, revision)
    except (OSError, ValueError, subprocess.CalledProcessError) as error:
        return [f"{BASELINE}: cannot check historical counts: {error}"], ""
    errors = []
    for rule, entry in baseline["rules"].items():
        for scope, files in budgets(rule, entry):
            low = lows.get((rule, entry["version"], scope))
            total = sum(files.values())
            if not low or total <= low[0]:
                continue
            label = f"{scope} total" if scope else "total"
            errors.append(f"{rule}: {label} {total} exceeds historical low {low[0]} at {low[2]}")
            for path, count in files.items():
                if count > low[1].get(path, 0):
                    lines = [line for file, line in (sites or {}).get(rule, []) if file == path] or [1]
                    for line in added_lines(root, low[2], path, lines):
                        errors.append(f"{path}:{line}: {rule}: {count} above historical file count {low[1].get(path, 0)}; {guidance(rule)}")
    return errors, ""


@lru_cache(maxsize=32)
def previous_lines(root, revision, path):
    """Only historical_lows' immutable commit IDs enter this cache."""
    shown = history(root).contents(revision, path)
    if shown is not None:
        return frozenset(line.strip() for line in shown.splitlines())


def added_lines(root, revision, path, lines):
    """The site lines whose text the file did not hold at `revision`, so a refusal names what was added.

    Falls back to every site line when none is new by its text, such as a copy of an existing line.
    """
    before = previous_lines(root, revision, path)
    if before is None:
        return lines
    try:
        text = (root / path).read_text(errors="ignore").splitlines()
    except OSError:
        return lines
    added = [line for line in lines if 0 < line <= len(text) and text[line - 1].strip() not in before]
    return added or lines


def guidance(rule):
    return advice(RULES[rule])


def save_baseline(path, value):
    # One file entry per line, sorted by path, for independent builders' edits.
    lines = ['{', '  "schema": 1,', '  "rules": {']
    for index, (rule, entry) in enumerate(sorted(value["rules"].items())):
        lines.extend([f'    "{rule}": {{', f'      "version": {entry["version"]},', '      "files": {'])
        for number, (name, count) in enumerate(sorted(entry["files"].items())):
            lines.append(f'        {json.dumps(name)}: {count}' + ("," if number + 1 < len(entry["files"]) else ""))
        lines.extend(['      }', '    }' + ("," if index + 1 < len(value["rules"]) else "")])
    lines.extend(['  }', '}'])
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text("\n".join(lines) + "\n")


def valid_registry(data, *, historical=False):
    """Old commits may have fewer or different rules. Their counts must still be valid."""
    rules = data.get("rules") if isinstance(data, dict) else None
    if not isinstance(rules, dict) or type(data.get("schema")) is not int or data["schema"] != 1:
        return False
    if not historical and rules.keys() != RULES.keys():
        return False
    for name, entry in rules.items():
        if not isinstance(entry, dict) or type(entry.get("version")) is not int or entry["version"] < 1:
            return False
        if not historical and entry["version"] != RULES[name][0]:
            return False
        files = entry.get("files")
        if not isinstance(files, dict):
            return False
        for path, count in files.items():
            if type(count) is not int or count < 1:
                return False
            if name in MODULE_RULES and not path.startswith(tuple(rust_imports.ROOTS)):
                return False
    return True


def review_module_moves(root, current, tip):
    """Show newly charged paths before rewriting counts. A split or rename can be legitimate."""
    if not tip or not tip.revision:
        return
    previous = history(root).contents(tip.revision, BASELINE)
    if previous is None:
        return
    old = json.loads(previous)["rules"]
    for rule in MODULE_RULES:
        entry = current["rules"][rule]
        if old.get(rule, {}).get("version") != entry["version"]:
            continue
        for path, count in sorted(entry["files"].items()):
            before = old[rule]["files"].get(path, 0)
            if count > before:
                print(f"review moved allowance: {rule}: {path} {before} -> {count}")


def check_files(root, files, known=None, sources=None):
    """The faults in `files` alone: a refusal, or a rule with more sites in a file than its baseline."""
    sources = sources or rust_imports.Sources(root)
    current, sites = inventory(root, files, known, sources)
    errors = [f"{path}:{line}: {rule}: {why}; {guidance(rule)}" for path, line, rule, why in sites["refused"]]
    try:
        recorded = json.loads(sources.text(BASELINE))
    except (OSError, ValueError) as error:
        return errors + [f"{BASELINE}: {error}"]
    if not valid_registry(recorded):
        return errors + [f"{BASELINE}: rule registry/schema mismatch; run shape_rules.py tighten"]
    # A hand-edited allowance must fail even after it was committed, or
    # when only a Rust file is named. Both complete DAGs are in inventory.
    errors.extend(history_errors(root, recorded, sites)[0])
    baseline = recorded["rules"]
    for rule, entry in current["rules"].items():
        if not entry["files"]:
            continue
        allowed = baseline.get(rule, {}).get("files", {})
        over = {path for path, count in entry["files"].items() if count > allowed.get(path, 0)}
        if over:
            errors += [f"{path}:{line}: {rule}: {guidance(rule)}" for path, line in sites[rule] if path in over]
    return sorted(set(errors))


def check(root, rule=None, tighten=False, *, known=None, sources=None):
    current, sites = inventory(root, known=known, sources=sources)
    # What a rule refuses outright, whatever the counts: a site it cannot count, or one outside its list.
    refused = [f"{relative}:{line}: {name}: {why}; {guidance(name)}"
               for relative, line, name, why in sites["refused"] if rule in (None, name)]
    path = root / BASELINE
    if not path.exists() and not tighten:
        return sorted(set(refused)) + [f"{BASELINE}: missing; initialise with shape_rules.py tighten"]
    # The tree and its reviewed allowance are compared against the same commit.
    tip = head(root)
    errors, note = history_errors(root, current, sites, current=tip)
    if note:
        print(note)
    # Refusals are reported beside every count error, and tighten records nothing while any stands.
    if tighten:
        errors += refused
        # Only the two ranked crates ever had module allowances. A new
        # crate cannot acquire one, even in a checkout without Git history.
        errors += [f"{path}:{line}: module-cycle: {guidance('module-cycle')}"
                   for path, line in sites["module-cycle"] if not path.startswith(tuple(rust_imports.ROOTS))]
        if not errors:
            review_module_moves(root, current, tip)
            save_baseline(path, current)
        return sorted(set(errors))
    try:
        expected = json.loads(path.read_text())
    except (OSError, ValueError) as error:
        return sorted(set(errors + refused)) + [f"{BASELINE}: {error}"]
    if not valid_registry(expected):
        return sorted(set(errors + refused)) + [f"{BASELINE}: rule registry/schema mismatch; run shape_rules.py tighten"]
    # A file the history check already refused is named once, by the lines it added.
    named = {(error.split(":", 1)[0], error.split(": ", 2)[1]) for error in errors if "above historical file count" in error}
    for name in ([rule] if rule else RULES):
        entry = expected["rules"][name]
        actual = current["rules"][name]
        if entry != actual:
            errors.append(f"{BASELINE}: {name}: counts/version differ; remove new violations or run shape_rules.py tighten after removing old ones")
            for relative, line in sites[name]:
                if (relative, name) in named:
                    continue
                if actual["files"][relative] > entry["files"].get(relative, 0):
                    errors.append(f"{relative}:{line}: {name}: {guidance(name)}")
    # Check the reviewed baseline too, so stale or inflated allowances are refused.
    if expected != current:
        extra, _ = history_errors(root, expected, sites, current=tip)
        errors.extend(extra)
    return sorted(set(errors + refused))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("command", choices=["check", "tighten", "inventory"])
    scope = parser.add_mutually_exclusive_group()
    scope.add_argument("--rule", choices=sorted(RULES))
    scope.add_argument("--only", nargs="+", metavar="PATH")
    args = parser.parse_args()
    # Match include paths relative to ROOT, independent of the invoking directory.
    os.chdir(ROOT)
    if args.only and args.command != "check":
        parser.error("--only is for check. A baseline needs the whole tree.")
    if args.command == "inventory":
        print(json.dumps(inventory(ROOT)[0], indent=2))
        return 0
    errors = check_files(ROOT, args.only) if args.only else check(ROOT, args.rule, args.command == "tighten")
    if errors:
        print("\n".join(errors), file=sys.stderr)
        return 1
    print(f"shape_rules: {args.command} passed")
    return 0


if __name__ == "__main__":
    sys.exit(main())
