"""Which Cargo dependency names are used by Rust source in this package."""
from pathlib import Path
import os
import re

import rust_imports
import shape_matchers


# Consume whole paths and imports. In 'use parent::{child::T}' only parent is a root.
REFERENCES = re.compile(
    r"\buse\s+(?=[\w:{])(?P<tree>[^;]+);"
    r"|\bextern\s+crate\s+(?:r#)?(?P<external>\w+)"
    r"|\b(?:r#)?(?P<path>\w+)(?:\s*::\s*(?:r#)?\w+)+"
)


def roots(code):
    for site in REFERENCES.finditer(code):
        if site["tree"]:
            for path, _ in rust_imports.tree(site["tree"]):
                yield path[0]
        else:
            yield site["external"] or site["path"]


def rust_under(folder, *, package_only=False):
    for directory, names, files in os.walk(folder):
        if package_only and "Cargo.toml" in files and Path(directory) != folder:
            names.clear()
            continue
        names[:] = [n for n in names if n not in {"target", "target.noindex", "tmp"}
                    and not (n == "fixtures" and Path(directory).name == "tests"
                             and (Path(directory).parent / "Cargo.lock").is_file())]
        yield from (Path(directory) / f for f in files if f.endswith(".rs"))


def sources(package, folder, previous):
    # A cached path affects ordering only. Never open it or cross another
    # manifest without first finding the file in the current package.
    files = list(rust_under(folder, package_only=True))
    targets = {Path(t["src_path"]) for t in package.get("targets", ())}
    return sorted(files, key=lambda p: (str(p) not in previous, p not in targets))


def dependency_uses(package, folder, pending, previous, snapshot):
    """Reuse a source file's import roots only when its bytes and the matcher agree.

    Keep all names from each matching file. A later manifest can add a dependency
    or rename one without changing the source that already uses it.
    """
    if snapshot is None or not folder.is_relative_to(snapshot.root):
        snapshot = rust_imports.Sources(folder)
    found = {}
    for path in sources(package, folder, previous):
        relative = path.relative_to(snapshot.root).as_posix()
        digest, _ = snapshot.get(relative)
        entry = previous.get(str(path))
        if not entry or entry[0] != digest:
            text = snapshot.text(relative)
            if not any(key in text for key in pending):
                continue
            entry = [digest, sorted(set(roots(shape_matchers.mask(text, strings=True))))]
        before = len(pending)
        pending.difference_update(entry[1])
        if len(pending) < before:
            found[str(path)] = entry
        if not pending:
            break
    return found


def members(metadata, root, only):
    """Match the package folder even when the changed path has been deleted."""
    touched = {p for name in only or () for p in (root / name).parents}
    workspace = set(metadata["workspace_members"])
    for package in metadata["packages"]:
        folder = Path(package["manifest_path"]).parent
        if package["id"] in workspace and (only is None or folder in touched):
            yield package, folder


def check_unused_direct_dependencies(metadata, policy, *, root=None, only=None, snapshot=None):
    """Require a Rust reference or an explicit reason for every Cargo dependency."""
    errors = []
    cache = root / "target" / "cargo-sources.json" if root and (root / "target").is_dir() else None
    prior = {}
    if cache:
        version = rust_imports.policy_version(__file__, rust_imports.__file__, *shape_matchers.POLICY)
        prior = rust_imports.read_cache(cache, version)
    current = {} if only is None else dict(prior)
    for package, folder in members(metadata, root, only):
        name = package["name"]
        entry = policy["packages"].get(name)
        if entry is None:
            errors.append(f"{name}: register the package in .config/architecture.toml")
            continue
        if entry.get("features_only"):
            continue
        implicit = entry.get("implicit_dependencies", {})
        declared = {dep.get("rename") or dep["name"] for dep in package["dependencies"]}
        for key, reason in implicit.items():
            if key not in declared or not reason.strip():
                errors.append(f"invalid implicit dependency record: {name} -> {key}")
        pending = {key.replace("-", "_") for key in declared - implicit.keys()}
        if not pending:
            current.pop(name, None)
            continue
        current[name] = dependency_uses(package, folder, pending, prior.get(name, {}), snapshot)
        for key in sorted(pending):
            errors.append(f"unused direct dependency: {name} -> {key}")
    if cache and prior != current:
        rust_imports.write_cache(cache, version, current)
    return errors
