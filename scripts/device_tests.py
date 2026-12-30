"""The tests that need a GPU, `.config/device-tests.tsv`. A CPU test is listed nowhere.

    python3 scripts/device_tests.py add <binary ID> <case> <build>
    python3 scripts/device_tests.py tidy

`add` lists one test. `./dev check` runs the CPU tests with the GPU refused, so a test that opens one
without a row here fails there and prints its own `add` command. `tidy` merges repeated rows, drops the ones whose
test is gone, marks each as its test is marked and sorts the rest; run it after a merge, which keeps the rows of both sides.
"""
from pathlib import Path
import re
import sys

import rust_imports
from shape_matchers import LONG_TESTS, POLICY, main_tier_lines, mask, package_for, test_targets

ROOT = Path(__file__).resolve().parents[1]
INVENTORY = ".config/device-tests.tsv"
RULE = "device-tests"
TIDY = "run python3 scripts/device_tests.py tidy"
HEADER = """\
# The tests that need a GPU, one to a line: Nextest binary ID, case, and the builds it runs in.
# A CPU test is listed nowhere. A test that opens a device without a line here fails in ./dev check
# with the command that adds its line; ./dev check-docs refuses a line whose test is gone.
# A build is workspace, draw-probe, or a line of long-tests.txt: feature:<package>:<features> or
# long:<package>:<binary>[::<module>]:<profile>. ignored: before one marks a case that build holds and skips.
"""

# The project's spelled-out test attributes. This is a lint, not Rust expansion or cfg evaluation.
ATTR_CONTENT = r"[^\[\]]*"
ATTRIBUTES = r"((?:#\s*\[" + ATTR_CONTENT + r"\]\s*)+)(?:pub(?:\s*\([^)]*\))?\s+)?(?:async\s+)?\bfn\s+(\w+)\s*\("
GPU_MACRO = r"\bmacos_gpu_test!\s*\{\s*(?:#\s*\[" + ATTR_CONTENT + r"\]\s*)*fn\s+(\w+)\s*\("
IGNORED = re.compile(r"\[\s*ignore\b")
TEST = re.compile(r"\[\s*(?:cfg_attr\s*\(.*,\s*)?(?:\w+::)*(?:test|wasm_bindgen_test)\s*[\])(]", re.S)


def test_functions(text):
    """Each function of a Rust source file that carries a test attribute, with whether it is ignored."""
    for pattern in (ATTRIBUTES, GPU_MACRO):
        for match in re.finditer(pattern, text):
            if pattern is GPU_MACRO or TEST.search(match[1]):
                yield match[match.lastindex], IGNORED.search(match[0]) is not None


def read_rows(text):
    """Each row as (line number, binary, case, [build]), and the numbers of rows of the older form.

    The older form had five fields, `binary, case, cpu|device, builds, source`; a CPU row is dropped, and
    so is a `target:` build, which no run on this Mac held.
    """
    rows, older = [], []
    for number, line in enumerate(text.splitlines(), 1):
        if not line.strip() or line.startswith("#"):
            continue
        fields = line.split("\t")
        if len(fields) == 5 and fields[2] in ("cpu", "device"):
            older.append(number)
            if fields[2] == "cpu":
                continue
            builds = [build for build in fields[3].split(", ") if not build.startswith("target:")]
            if not builds:
                continue
            fields = [fields[0], fields[1], ", ".join(builds)]
        if len(fields) != 3 or any(not field or field != field.strip() for field in fields):
            raise ValueError(f"{INVENTORY}:{number}: expected `binary ID, case, builds` between tabs")
        rows.append((number, fields[0], fields[1], fields[2].split(", ")))
    return rows, older


def tidied(text, kept=lambda binary, case, variants: variants):
    """The list with repeated rows merged. `kept` returns the builds of a row that still stand."""
    builds = {}
    for _, binary, case, variants in read_rows(text)[0]:
        listed = builds.setdefault((binary, case), [])
        listed += [variant for variant in variants if variant not in listed]
    builds = {(binary, case): left for (binary, case), variants in builds.items()
              if (left := kept(binary, case, variants))}
    return HEADER + "".join(f"{binary}\t{case}\t{', '.join(variants)}\n"
                            for (binary, case), variants in sorted(builds.items()))


def known_builds(root, sources=None):
    builds = {"workspace", "draw-probe"}
    for _, (package, kind, *rest) in main_tier_lines(root, [LONG_TESTS], sources):
        if kind.startswith("features="):
            builds.add(f"feature:{package}:{kind.removeprefix('features=')}")
        elif rest:
            builds.add(f"long:{package}:{kind}:{rest[0]}")
    return builds


def functions(root, sources, files):
    """Cache per-file test attributes. Reattach them to packages and targets every time."""
    cache = root / "target/device-test-functions.json"
    version = rust_imports.policy_version(__file__, *POLICY)
    records = rust_imports.read_cache(cache, version)
    dirty = False
    for path, package in files:
        digest, raw = sources.get(path)
        entry = records.get(path)
        if not entry or entry[0] != digest:
            tests = list(test_functions(mask(raw.decode(), strings=True))) if b"test" in raw else []
            records[path] = entry = [digest, tests]
            dirty = True
        for function, skipped in entry[1]:
            yield package, function, skipped
    if dirty and cache.parent.is_dir():
        rust_imports.write_cache(cache, version, records)


def standing(root, paths, manifests, rows, sources=None):
    """What the tree holds of these rows' tests: {(package, function): whether each is ignored}, and the
    IDs of the test binaries."""
    if not rows:
        return {}, set()
    wanted = {binary.split("::", 1)[0] for _, binary, *_ in rows}
    folders = {folder.as_posix(): manifest["package"]["name"] for folder, manifest in manifests.items()
               if "package" in manifest}

    def owned_files():
        for path in paths:
            if not path.endswith(".rs"):
                continue
            folder = path.rpartition("/")[0]
            while folder and folder not in folders:
                folder = folder.rpartition("/")[0]
            package = folders.get(folder or ".")
            if package in wanted:
                yield path, package

    sources = sources or rust_imports.Sources(root)
    ignored = {}
    for package, function, skipped in functions(root, sources, owned_files()):
        ignored.setdefault((package, function), set()).add(skipped)
    selected = {folder: manifest for folder, manifest in manifests.items() if folders.get(folder.as_posix()) in wanted}
    targets = {f"{package}::{target}" for package, target, *_ in test_targets(sources, paths, selected)}
    return ignored, targets


def fault(binary, case, marks, targets):
    """Why the row's test is gone, or None."""
    if marks is None:
        return f"{binary} {case} is no longer a test"
    if "::" in binary and "/" not in binary and binary not in targets:
        return f"{binary} {case}: {binary} is no longer a test target"
    return None


def function_of(binary, case):
    return binary.split("::", 1)[0], case.rsplit("::", 1)[-1]


def guard(root, paths, manifests, changed=None, sources=None):
    """Refuse a row whose test is gone, repeated or in no known build: [(path, line, why)].

    `changed` looks only at the rows of the packages that own those paths, which may be deleted ones.
    """
    if INVENTORY not in paths:
        return []
    sources = sources or rust_imports.Sources(root)
    try:
        rows, older = read_rows(sources.text(INVENTORY))
    except ValueError as error:
        return [(INVENTORY, 1, str(error))]
    if changed is not None:
        owners = {package_for(Path(path), manifests) for path in changed if path.endswith((".rs", "Cargo.toml"))}
        owners = {manifests[folder]["package"]["name"] for folder in owners if folder is not None}
        rows = [row for row in rows if row[1].split("::", 1)[0] in owners]
    refused = [(INVENTORY, number, f"a CPU test needs no row, and a device row has three fields: {TIDY}")
               for number in older[:1]]
    ignored, targets = standing(root, paths, manifests, rows, sources)
    builds, seen = known_builds(root, sources), set()
    for number, binary, case, variants in rows:
        label = f"{binary} {case}"
        marks = ignored.get(function_of(binary, case))
        if why := fault(binary, case, marks, targets):
            refused.append((INVENTORY, number, f"{why}: {TIDY}"))
        if (binary, case) in seen:
            refused.append((INVENTORY, number, f"{label} is listed twice: {TIDY}"))
        seen.add((binary, case))
        for variant in variants:
            build = variant.removeprefix("ignored:")
            if build not in builds:
                refused.append((INVENTORY, number, f"{label}: no build is named {variant}"))
            elif marks is not None and (variant != build or build.startswith("long:")) not in marks:
                refused.append((INVENTORY, number, f"{label}: {variant} disagrees with the test, which is "
                                                   f"{'' if True in marks else 'not '}ignored"))
    return refused


def added(text, row):
    """The list with one more row, in its place."""
    if len(row) != 3 or any(not field or re.search(r"\s", field) for field in row):
        raise ValueError("add takes a binary ID, a case and a build")
    return tidied(text.rstrip("\n") + "\n" + "\t".join(row) + "\n")


def still(root, text):
    """For `tidied`: the builds of a row that exist, or none when its test is gone."""
    # shape_rules runs this module's guard, so it imports this module.
    from shape_rules import files_in, manifests_in
    paths = files_in(root)
    sources = rust_imports.Sources(root)
    ignored, targets = standing(root, paths, manifests_in(root, paths, sources), read_rows(text)[0], sources)
    builds = known_builds(root, sources)

    def kept(binary, case, variants):
        marks = ignored.get(function_of(binary, case))
        return [] if fault(binary, case, marks, targets) else agreeing(variants, marks, builds)
    return kept


def agreeing(variants, marks, builds):
    """The builds of a row as its test is marked now, which may have changed since the row was written."""
    left = []
    for variant in variants:
        build = variant.removeprefix("ignored:")
        long = build.startswith("long:")
        if (variant != build or long) not in marks:
            if long:
                continue
            variant = build if variant != build else f"ignored:{build}"
        if build in builds and variant not in left:
            left.append(variant)
    return left


def main():
    command, *row = sys.argv[1:] or [""]
    if command not in ("add", "tidy") or (command == "tidy" and row):
        print(__doc__.strip(), file=sys.stderr)
        return 2
    path = ROOT / INVENTORY
    before = path.read_text()
    after = tidied(before, still(ROOT, before)) if command == "tidy" else added(before, row)
    path.write_text(after)
    count = lambda text: sum(1 for line in text.splitlines() if line and not line.startswith("#"))
    print(f"{INVENTORY}: {count(before)} rows before, {count(after)} after")
    return 0


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (OSError, ValueError) as error:
        print(f"device_tests: {error}", file=sys.stderr)
        sys.exit(1)
