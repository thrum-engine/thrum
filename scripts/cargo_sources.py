"""Which Cargo dependency names are used by Rust source in this package."""
from pathlib import Path
import json
import os
import re
import tempfile

import rust_imports
from shape_matchers import mask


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


def read_hints(file):
    if file is not None and file.is_file():
        try:
            values = json.loads(file.read_text())
            if isinstance(values, dict):
                return values
        except (OSError, ValueError):
            pass
    return {}


def sources(package, folder, hints):
    # A hint affects order only. Enumerate the current package, so we never
    # read a name supplied by an old cache or cross another manifest.
    files = list(rust_under(folder, package_only=True))
    targets = {Path(t["src_path"]) for t in package.get("targets", ())}
    priority = {name for name in hints if isinstance(name, str)} if isinstance(hints, list) else set()
    return sorted(files, key=lambda p: (str(p) not in priority, p not in targets))


def members(metadata, root, only):
    """Match the package folder even when the changed path has been deleted."""
    touched = {p for name in only or () for p in (root / name).parents}
    workspace = set(metadata["workspace_members"])
    for package in metadata["packages"]:
        folder = Path(package["manifest_path"]).parent
        if package["id"] in workspace and (only is None or folder in touched):
            yield package, folder


def check_unused_direct_dependencies(metadata, policy, *, root=None, only=None):
    """Require a Rust reference or an explicit reason for every Cargo dependency."""
    errors = []
    cache = root / "target" / "cargo-sources.json" if root and (root / "target").is_dir() else None
    prior = read_hints(cache)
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
            continue
        found = current[name] = []
        for path in sources(package, folder, prior.get(name)):
            text = path.read_text(encoding="utf-8")
            if not any(key in text for key in pending):
                continue
            before = len(pending)
            pending.difference_update(roots(mask(text, strings=True)))
            if len(pending) < before:
                found.append(str(path))
            if not pending:
                break
        for key in sorted(pending):
            errors.append(f"unused direct dependency: {name} -> {key}")
    if cache and prior != current:
        with tempfile.NamedTemporaryFile(dir=cache.parent, mode="w", delete=False) as file:
            json.dump(current, file)
        Path(file.name).replace(cache)
    return errors
