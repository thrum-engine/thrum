"""Does `tools/dev-features` turn on every feature that this repository's own builds need?

Cargo gives a crate the features that the selected packages ask for, and compiles it once for each set. Every
command of `./dev` selects `dev-features` too, so the set is the same whichever packages it is about. That holds
while the package alone turns on what the whole workspace does. `scripts/repo_check.py` asks here.
"""

from hashlib import sha256
import json
import os
from pathlib import Path
import subprocess
import tempfile

from shape_matchers import LONG_TESTS, main_tier_lines

PACKAGE = "dev-features"
MANIFEST = "tools/dev-features/Cargo.toml"
# What decides the answer.
INPUTS = ("Cargo.toml", "Cargo.lock", LONG_TESTS)


def tree_reader(root, metadata, known, *, quick):
    """Cache Cargo's answers for a changed-file run. Always recompute the comparisons.

    Include manifest bytes (including workspace patches and vendor features), the lock,
    target discovery, Cargo configuration and toolchain. The full gate always calls Cargo.
    """
    folder = root / "target"
    if not folder.is_dir():
        return subprocess.run
    files = {root / name for name in known if name.endswith(("Cargo.toml", "Cargo.lock"))}
    files.update(Path(package["manifest_path"]) for package in metadata["packages"])
    files.add(root / "rust-toolchain.toml")
    home = Path(os.environ.get("CARGO_HOME", Path.home() / ".cargo"))
    for directory in (home, *(base / ".cargo" for base in (root, *root.parents))):
        files.update(directory / name for name in ("config", "config.toml"))
    environment = {k: v for k, v in os.environ.items()
                   if k.startswith(("CARGO_", "RUST", "HOST", "TARGET")) or k == "PATH"}
    inputs = sha256(json.dumps([metadata, environment], sort_keys=True).encode())
    for path in sorted(files):
        if path.is_file():
            inputs.update(os.fsencode(path))
            inputs.update(b"\0")
            inputs.update(sha256(path.read_bytes()).digest())
    stamp = inputs.hexdigest()

    def read(command, **options):
        request = sha256(json.dumps(command).encode()).hexdigest()
        path = folder / f"tree-{request}.json"
        if quick and path.is_file():
            try:
                entry = json.loads(path.read_bytes())
                if (isinstance(entry, dict) and entry.get("inputs") == stamp
                        and isinstance(entry.get("stdout"), str)
                        and entry.get("checksum") == sha256(entry["stdout"].encode()).hexdigest()):
                    return subprocess.CompletedProcess(command, 0, entry["stdout"], "")
            except (OSError, ValueError):
                pass
        result = subprocess.run(command, **options)
        if not result.returncode:
            # Both guards use sets. The same row can occur under hundreds of parents.
            rows = "\n".join(sorted(set(result.stdout.splitlines())))
            entry = {"inputs": stamp, "stdout": rows, "checksum": sha256(rows.encode()).hexdigest()}
            with tempfile.NamedTemporaryFile(dir=folder, delete=False, mode="w", encoding="utf-8") as file:
                json.dump(entry, file)
            Path(file.name).replace(path)
        return result

    return read


def features_of(tree):
    """Each crate of `cargo tree --format '{p}<tab>{f}'` with its sets of features. It has two when a build
    script or a macro uses it as well."""
    found = {}
    for row in tree.splitlines():
        crate, tab, features = row.partition("\t")
        if tab:
            name = " ".join(crate.split()[:2])
            found.setdefault(name, set()).add(frozenset(features.removesuffix(" (*)").split(",")) - {""})
    return found


def lines_features(root):
    """The features of the lines of `.config/long-tests.txt`, as a command that builds the workspace names them."""
    named = []
    for _, (package, *rest) in main_tier_lines(root, [LONG_TESTS]):
        if rest[0].startswith("features="):
            features = rest[0].removeprefix("features=").split(",")
            named += [feature if "/" in feature else f"{package}/{feature}" for feature in features]
    return named


def disagreements(wanted, given, depended_on, packages, with_lines=None):
    """What to change in the manifest, so that a build with it alone has `wanted`'s features.

    A package of the workspace that no other names is only built when it is selected, always one way, so the
    manifest may leave it out. One whose features a feature line names is built two ways: `with_lines` holds
    those, when the build is the one with the lines.
    """
    place = "[dependencies]" if with_lines is None else "`lines`"
    faults = []
    for crate, sets in sorted(wanted.items()):
        name = crate.split()[0]
        here = given.get(crate, set())
        one_way = name in packages and name not in (with_lines or ()) and (
            name not in depended_on or not any(sets))
        if here == sets or one_way and not here:
            continue
        missing = sorted(frozenset().union(*sets) - frozenset().union(*here))
        extra = sorted(frozenset().union(*here) - frozenset().union(*sets))
        if not here:
            change = f"add {crate} to [dependencies]"
            if missing:
                change += f", with {', '.join(missing)} in {place}"
        elif missing:
            change = f"turn on {', '.join(missing)} of {name} in {place}"
        elif extra:
            change = f"leave out {', '.join(extra)} of {name}, which nothing else turns on"
            change += ". A feature of a feature line goes in `lines`" if with_lines is None else ""
        else:
            change = f"name {name} so that it has the feature sets {sorted(map(sorted, sets))}"
        faults.append(f"{MANIFEST}: {change}. Then ./dev builds each crate with the features that its users and "
                      "the feature lines ask for, and with no others")
    return faults


def crates_of(root, channel, *selection, read=None):
    """Each crate that `selection` builds, with its sets of features."""
    asked = (read or subprocess.run)(["rustup", "run", channel, "cargo", "tree", "--locked", "--offline", "--color=never",
                            "--edges", "normal,build,dev", "--prefix", "none", "--format", "{p}\t{f}", *selection],
                           cwd=root, encoding="utf-8", capture_output=True)
    if asked.returncode:
        raise ChildProcessError(asked.stderr)
    return {crate: sets for crate, sets in features_of(asked.stdout).items() if crate.split()[0] != PACKAGE}


def check(root, metadata, channel, *, read=None):
    """The faults of the manifest, for the workspace's own features and for those of the feature lines."""
    packages = {package["name"] for package in metadata["packages"]}
    if PACKAGE not in packages:
        return [f"{MANIFEST} is missing: every command of ./dev selects it"]
    depended_on = {dependency["name"] for package in metadata["packages"] if package["name"] != PACKAGE
                   for dependency in package["dependencies"]}
    # With the package itself among them, a feature that it alone turns on would be on both sides.
    others = ["--workspace", "--exclude", PACKAGE]
    lines = lines_features(root)
    try:
        faults = disagreements(crates_of(root, channel, *others, read=read),
                               crates_of(root, channel, "-p", PACKAGE, read=read),
                               depended_on, packages)
        # The build with the lines has what the other has, so it would tell each of those faults again.
        if not faults:
            faults = disagreements(crates_of(root, channel, *others, "--features", ",".join(lines), read=read),
                                   crates_of(root, channel, "-p", PACKAGE, "--features", f"{PACKAGE}/lines", read=read),
                                   depended_on, packages, {feature.split("/")[0] for feature in lines})
    except ChildProcessError as failed:
        return [f"{MANIFEST}: cargo tree failed:\n{failed}"]
    return faults
