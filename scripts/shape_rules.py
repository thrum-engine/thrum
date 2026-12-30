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
import tomllib
import device_tests

import rust_imports
from shape_matchers import (
    CODE, NEXTEST, RULES, SOURCE_SUFFIXES, TextSites, architecture_sites, dependency_sites, extra_test_binaries,
    feature_forwarding, game_names, history_names, limit_exempt, line_of, local_sites, package_for, read,
    rust_sites, test_edge_sites, test_flags, text_of, uncalled_scripts, unrun_benches,
)

BASELINE = ".config/shape-baseline.json"
PATTERNS = ".agents/skills/thrum-engineering/references/patterns.md"
ROOT = Path(__file__).resolve().parents[1]
# The one script that may wake the display or hold it awake, and what does so when it is started.
LEASES = "scripts/background_launch.py"
# Quoted in a list of arguments, or a shell's own command.
WAKES = re.compile(r"""["'](?:/usr/bin/)?caffeinate["']|^\s*(?:exec\s+)?(?:/usr/bin/)?caffeinate\s+-""", re.MULTILINE)


def git(root, *args):
    return subprocess.run(["git", "-C", str(root), *args], capture_output=True, text=True)


def owns_history(root):
    # A linked worktree has a .git file. An exported tree or test fixture has neither form.
    return (root / ".git").exists()


def files_in(root):
    if owns_history(root):
        result = git(root, "ls-files", "-co", "--exclude-standard", "-z")
        if result.returncode:
            raise ValueError(f"cannot inventory Git files: {result.stderr.strip()}")
        prefix = os.fspath(root) + os.sep
        return sorted({p for p in result.stdout.split("\0") if p and os.path.isfile(prefix + p)})
    paths = []
    for folder, dirs, names in os.walk(root):
        dirs[:] = [n for n in dirs if n not in {".git", "target", "target.noindex", "tmp", "__pycache__"}]
        prefix = os.path.relpath(folder, root)
        prefix = "" if prefix == "." else prefix.replace(os.sep, "/") + "/"
        paths.extend(prefix + n for n in names)
    return sorted(paths)


def manifests_in(root, paths):
    """Each package's manifest, by its folder."""
    found = {}
    for path in paths:
        if path == "Cargo.toml" or path.endswith("/Cargo.toml"):
            manifest = tomllib.loads((root / path).read_text())
            if "package" in manifest:
                found[Path(path).parent] = manifest
    return found


def manifest_paths(paths, only, registry):
    """Select the changed packages and their nested owners, including deleted sources.

    Test inventory and manifest changes need all packages. The game identifier check also
    needs the registered game's manifest on any run.
    """
    if only is None or device_tests.INVENTORY in only or any(p.endswith("Cargo.toml") for p in only):
        return paths
    parents = {folder.as_posix() for p in only for folder in Path(p).parents}
    manifests = [p for p in paths if p.endswith("/Cargo.toml")]
    prefixes = tuple(p[:-len("Cargo.toml")] for p in manifests if p.rpartition("/")[0] in parents)
    boundary = registry.get("boundaries", {})
    proving = registry.get("packages", {}).get(boundary.get("proving_ground"), {})
    games = {boundary.get("game_manifest"), proving.get("manifest")}
    return [p for p in manifests if p in games or p.startswith(prefixes)]


def inventory(root, only=None, known=None, sources=None):
    """Count each rule's sites. Even a narrow changed-file run checks both complete module DAGs."""
    paths = everything = files_in(root) if known is None else known
    registry_path = root / ".config/architecture.toml"
    registry = tomllib.loads(registry_path.read_text()) if registry_path.exists() else {}
    workspace_path = root / "Cargo.toml"
    cargo = tomllib.loads(workspace_path.read_text()) if workspace_path.exists() else {}
    workspace = cargo.get("workspace", {}).get("dependencies", {})
    selected = paths if "package" in cargo else manifest_paths(paths, only, registry)
    manifests = manifests_in(root, selected)
    game_name = game_names(root, registry, manifests)
    sites = {name: [] for name in RULES}
    refusals = []
    test_only = set()
    sources = sources or rust_imports.Sources(root)
    for rule, path, line in architecture_sites(root, paths, only, test_only, sources):
        sites[rule].append((path, line))
    sites["feature-forwarding"] = list(feature_forwarding(root, only, everything, sources, test_only))
    text_cache = TextSites(root) if only is None and (root / "target").is_dir() else None
    if only is None:
        sites["script-caller"] = [(p, 1) for p in uncalled_scripts(root, paths)]
        sites["bench-runner"] = list(unrun_benches(root, paths, manifests))
        sites["test-binary"] = extra_test_binaries(root, paths, manifests)
    # A newly added test can silently disappear when the owning library
    # disables its test binary. Inspect every sibling even on a deletion.
    affected = manifests
    if only is not None:
        only = set(only)
        owners = {parent for name in only if name.endswith((".rs", "Cargo.toml")) for parent in Path(name).parents}
        affected = {folder: manifest for folder, manifest in manifests.items() if folder in owners}
        paths = [path for path in paths if path in only]
    refusals += [(path, line, "test-flags", why) for path, line, why in test_flags(everything, affected, sources)]
    if only is None or NEXTEST in only:
        sites["limit-exempt"], refused = limit_exempt(root, paths)
        refusals += [(path, line, "limit-exempt", why) for path, line, why in refused]
    changed = None if only is None or device_tests.INVENTORY in only else only
    refusals += [(path, line, device_tests.RULE, why)
                 for path, line, why in device_tests.guard(root, everything, manifests, changed, sources)]
    for relative in paths:
        path = Path(relative)
        if not path.parts or path.parts[0] not in {"crates", "examples", "tests", "tools", "scripts"} \
                or path.parts[:2] == ("tests", "fixtures"):
            continue
        if path.parts[0] == "crates" and game_name is not None:
            source = read(root, relative) if path.suffix in SOURCE_SUFFIXES | {".toml", ".md", ".json"} else ""
            last = 0
            for match in game_name(source):
                line = line_of(source, match.start())
                if line != last:
                    sites["game-names"].append((relative, line))
                    refusals.append((relative, line, "game-names", f"game name {match[0]!r}"))
                last = line
        # A link is judged where its file is.
        if path.suffix == ".rs" and not (root / path).is_symlink():
            package = package_for(path, manifests)
            text = sources.text(relative)
            # Matchers resolve relative includes from the repository root.
            testing = relative in test_only if rust_imports.RUNTIME.match(relative) else None
            for rule, offset in rust_sites(root, relative, text, package, manifests.get(package), registry, testing, text_cache):
                sites[rule].append((relative, text.count("\n", 0, offset) + 1))
        if any(CODE.search(part) for part in path.parts):
            sites["history-names"].append((relative, 1))
        if path.parts[0] == "scripts" and path.suffix != ".md" and not path.stem.startswith("test_") and relative != LEASES:
            sites["display-wake"] += [(relative, line_of(source, match.start()))
                                      for source in [read(root, relative)]
                                      for match in WAKES.finditer(source)]
        if path.suffix in {".py", ".mjs", ".js", ".sh", ".ps1", ".toml", ".html", ".wgsl", ".metal",
                           ".swift", ".c", ".h", ".cpp", ".mm", ".ts", ".tsx", ".jsx", ".kt"}:
            text = text_of(root / path)
            if path.suffix == ".wgsl":
                matches = text_cache.facts(relative, text, None) if text_cache else local_sites(relative, text, None)
            else:
                matches = history_names(text)
            for rule, at in matches:
                sites[rule].append((relative, line_of(text, at)))
        if path.name == "Cargo.toml":
            manifest = manifests.get(path.parent, {})
            text = (root / path).read_text()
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
    if text_cache:
        text_cache.save()
    counts = {rule: {"version": RULES[rule][0], "files": dict(sorted(Counter(p for p, _ in sites[rule]).items()))}
              for rule in RULES}
    # Refusals ride beside the sites: no count records them, and check() fails on any.
    sites["refused"] = refusals
    return {"schema": 1, "rules": counts}, sites


def baseline_blobs(root, revisions):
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
    revisions = git(root, "log", "--first-parent", "--format=%H", revision, "--", BASELINE)
    if revisions.returncode:
        raise ValueError(f"cannot read {BASELINE} history: {revisions.stderr.strip()}")
    lows = {}
    for revision, past in baseline_blobs(root, revisions.stdout.splitlines()):
        for rule, entry in past["rules"].items():
            for scope, files in budgets(rule, entry):
                key = rule, entry["version"], scope
                total = sum(files.values())
                if key not in lows or total <= lows[key][0]:
                    lows[key] = (total, files, revision)
    if cache.parent.is_dir():
        rust_imports.write_cache(cache, stamp, [[*key, files, at] for key, (_, files, at) in lows.items()])
    return lows


def head(root):
    if owns_history(root):
        return git(root, "rev-parse", "--is-shallow-repository", "--verify", "HEAD")


def history_errors(root, baseline, sites=None, *, current=None):
    if current is None:
        current = head(root)
    if current is None:
        return [], "shape_rules: no Git history; tree counts only"
    # Reject shallow history rather than silently lose a rule's accepted low mark.
    if current.stdout.splitlines()[:1] == ["true"]:
        return ["shape_rules: fetch full history before checking the ratchet"], ""
    if current.returncode:
        return [], "shape_rules: no committed baseline yet; registering rules"
    try:
        lows = historical_lows(root, current.stdout.splitlines()[-1])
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
    shown = git(root, "show", f"{revision}:{path}")
    if not shown.returncode:
        return frozenset(line.strip() for line in shown.stdout.splitlines())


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
    _, section, remedy = RULES[rule]
    return f"{remedy}; read {PATTERNS}#{section}"


def external_boundary(game, engine):
    """Apply package reach and test-edge rules to a detached external consumer.

    Paths between packages of the game are allowed. Paths leaving the game
    may target registered engine crates. Includes and module paths stay
    within their own game package.
    """
    registry = tomllib.loads((engine / ".config/architecture.toml").read_text())
    # An external consumer cannot be the engine's registered proving ground,
    # even if the game's package has the same name as that in-tree package.
    registry = dict(registry, boundaries={})
    manifests = {p.parent: tomllib.loads(p.read_text()) for p in game.rglob("Cargo.toml")}
    workspace_folder = game
    workspace_manifest = manifests.get(game, {})
    if "workspace" not in workspace_manifest and (game.parent / "Cargo.toml").is_file():
        workspace_folder = game.parent
        workspace_manifest = tomllib.loads((workspace_folder / "Cargo.toml").read_text())
    workspace = workspace_manifest.get("workspace", {}).get("dependencies", {})
    registered = {(engine / entry["manifest"]).resolve().parent
                  for entry in registry.get("packages", {}).values()}
    errors = []
    game_root = game.resolve()
    local_packages = {folder.resolve() for folder, manifest in manifests.items() if "package" in manifest}
    for folder, manifest in manifests.items():
        targets = [manifest.get("lib", {})]
        for kind in ("bin", "test", "bench", "example"):
            targets.extend(manifest.get(kind, []))
        build = manifest.get("package", {}).get("build")
        if isinstance(build, str):
            targets.append({"path": build})
        for target in targets:
            if "path" in target and not (folder / target["path"]).resolve().is_relative_to(game):
                errors.append(f"{folder.relative_to(game)}/Cargo.toml: package-reach: target source leaves game")
        for alias, dependency in dependency_sites(manifest, folder):
            base = folder
            if isinstance(dependency, dict) and dependency.get("workspace"):
                if alias not in workspace:
                    errors.append(f"{folder.relative_to(game)}/Cargo.toml: package-reach: unresolved workspace dependency {alias}")
                    continue
                dependency, base = workspace[alias], workspace_folder
            if isinstance(dependency, dict) and "path" in dependency:
                destination = (base / dependency["path"]).resolve()
                if destination.is_relative_to(game_root) and destination in local_packages:
                    continue
                if destination not in registered or not destination.is_relative_to((engine / "crates").resolve()):
                    errors.append(f"{folder.relative_to(game)}/Cargo.toml: package-reach: {alias} must name an engine crates package")
        for alias in test_edge_sites(manifest, workspace, registry):
            errors.append(f"{folder.relative_to(game)}/Cargo.toml: test-crate-edges: {alias}: {guidance('test-crate-edges')}")
    packages = {folder.relative_to(game): manifest for folder, manifest in manifests.items() if "package" in manifest}
    for path in game.rglob("*.rs"):
        relative = path.relative_to(game)
        package = package_for(relative, packages)
        for rule, offset in rust_sites(game, relative.as_posix(), path.read_text(), package, packages.get(package), registry):
            if rule == "package-reach":
                errors.append(f"{relative}:{path.read_text().count(chr(10), 0, offset) + 1}: {rule}: {guidance(rule)}")
    return errors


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
        if not isinstance(files, dict) or not all(type(n) is int and n > 0 for n in files.values()):
            return False
        if name in MODULE_RULES and any(not p.startswith(tuple(rust_imports.ROOTS)) for p in files):
            return False
    return True


def review_module_moves(root, current):
    """Show newly charged paths before rewriting counts. A split or rename can be legitimate."""
    if not owns_history(root):
        return
    head = git(root, "show", f"HEAD:{BASELINE}")
    if head.returncode:
        return
    old = json.loads(head.stdout)["rules"]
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
    current, sites = inventory(root, files, known, sources)
    errors = [f"{path}:{line}: {rule}: {why}; {guidance(rule)}" for path, line, rule, why in sites["refused"]]
    try:
        recorded = json.loads((root / BASELINE).read_text())
    except (OSError, ValueError) as error:
        return errors + [f"{BASELINE}: {error}"]
    if not valid_registry(recorded):
        return errors + [f"{BASELINE}: rule registry/schema mismatch; run shape_rules.py tighten"]
    # A hand-edited allowance must fail even after it was committed, or
    # when only a Rust file is named. Both complete DAGs are in inventory.
    errors.extend(history_errors(root, recorded, sites)[0])
    baseline = recorded["rules"]
    for rule, entry in current["rules"].items():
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
        if not errors:
            review_module_moves(root, current)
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
