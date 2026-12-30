"""Dependency-free checks for the repository's documented conventions.

Markdown scope: inline local links and ATX headings/explicit HTML anchors, outside
fenced code. Remote URLs are not fetched. This is not a general Markdown parser.

    python3 scripts/repo_check.py                 every check, over the repository
    python3 scripts/repo_check.py --only PATH...  what can be judged from those files alone, in seconds
    python3 scripts/repo_check.py --quick PATH...  --only plus the affected isolated feature cases
    python3 scripts/repo_check.py --feature-trees   list and verify the exact engine packages in each build
    python3 scripts/repo_check.py --isolated-tests  prove named feature-off cases outside the unified build
    python3 scripts/repo_check.py --stage-budgets   require the composed WebGPU layouts and buffer ranges
"""
import ast
from functools import cache
from hashlib import sha256
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tomllib
from urllib.parse import unquote, urlsplit

import dev_features
import ledger as maturity_ledger
import ported
import rust_compiler
import rust_imports
import shape_rules
from shape_matchers import mask, text_of
import sim2d_profile

ROOT = Path(__file__).resolve().parents[1]
LINK = re.compile(r"\[[^\]\n]*\]\(([^)\n]+)\)")
AUDIO_SOURCE_PACKAGES = {"hound", "lewton", "ogg", "rubato"}
RUNTIME_FORBIDDEN_AUTHORING_PACKAGES = AUDIO_SOURCE_PACKAGES | {
    "thrum-cook", "thrum-source", "rusqlite", "libsqlite3-sys",
    # G5 authoring closure: importers, encoders and the watcher never ship.
    "meshopt", "intel_tex_2", "astcenc-rs", "gltf", "notify",
}
SHIPPING_RUNTIME_TARGETS = (
    ("v1-game", "aarch64-apple-darwin"),
    ("v1-game", "wasm32-unknown-unknown"),
    ("v1-game-ios", "aarch64-apple-ios"),
    ("v1-game-ios", "aarch64-apple-ios-sim"),
    ("thrum-starter", "aarch64-apple-darwin"),
    ("skylark", "aarch64-apple-darwin"),
)
SDK_HEADLESS_FORBIDDEN_PACKAGES = {
    "metal", "raw-window-handle", "thrum-app", "thrum-asset-gpu", "thrum-matches",
    "thrum-network", "thrum-render", "thrum-transport", "wgpu", "wgpu-core", "wgpu-hal", "winit",
}


# Keep the headless runtime closure distinct from its test programs. The latter
# also include build and dev edges for every target. Neither needs a device.
HEADLESS = frozenset("""
    thrum-animation thrum-asset thrum-audio-format thrum-build-id thrum-controls thrum-core
    thrum-deformables thrum-derive thrum-dynamics3d thrum-game thrum-land thrum-nav thrum-npc
    thrum-scenery thrum-schema thrum-shader-check thrum-sim2d thrum-sim3d
""".split())
MATCH = HEADLESS | {"thrum-network", "thrum-transport"}
GAME_TESTS = {"thrum-named", "thrum-test-support", "thrum-transport"}
TOOL = MATCH | {"thrum-app-web", "thrum-cli", "thrum-cook", "thrum-hearing", "thrum-link",
                "thrum-playtest", "thrum-review", "thrum-test-support"}
INDOOR = MATCH | {"thrum-app", "thrum-asset-gpu", "thrum-audio", "thrum-hearing",
                  "thrum-land-gpu", "thrum-nav-overlay", "thrum-render", "thrum-ui"}
FLAT = INDOOR - set("""
    thrum-animation thrum-asset-gpu thrum-deformables thrum-dynamics3d thrum-land thrum-land-gpu
    thrum-nav thrum-nav-overlay thrum-npc thrum-scenery thrum-sim3d
""".split())
FLAT_SHELL = {"thrum-app", "thrum-asset", "thrum-controls", "thrum-core",
              "thrum-render", "thrum-shader-check", "thrum-ui"}
WEATHER = {"thrum-cloud-model", "thrum-clouds"}
# The spectrum samples rain forcing, which uses the CPU cloud field. The cloud drawer is optional.
WATER = {"thrum-cloud-model", "thrum-rain-model", "thrum-sea", "thrum-sea-model", "thrum-water", "thrum-water-model"}
DEVICE_RUNTIME = {"wgpu", "wgpu-core", "wgpu-hal", "wgpu-types", "winit", "metal", "raw-window-handle",
                  "thrum-app", "thrum-asset-gpu", "thrum-render", "thrum-audio", "cpal", "rodio"}
# label, package, features (None means the CLI including build and dev targets), expected workspace set
FEATURE_TREES = (
    ("core", "thrum-core", "", {"thrum-core"}),
    ("cli", "thrum-cli", None, TOOL),
    ("headless", "thrum-game", "", HEADLESS),
    ("multiplayer", "thrum-game", "multiplayer", MATCH),
    ("headless-tests", "thrum-game", "", HEADLESS | GAME_TESTS),
    ("multiplayer-tests", "thrum-game", "multiplayer", MATCH | GAME_TESTS),
    ("flat", "thrum-game", "multiplayer,interface,sound", FLAT),
    ("platform", "thrum-app", "interface,gamepad,browser-capture,pinned-metal", FLAT_SHELL),
    ("flat-shell", "thrum-app", "interface,gamepad,browser-capture,pinned-metal", FLAT_SHELL),
    ("indoor", "thrum-game", "play,ui,sound,multiplayer", INDOOR),
    ("weather", "thrum-game", "play,ui,sound,multiplayer,weather", INDOOR | WEATHER),
    ("water", "thrum-game", "play,ui,sound,multiplayer,water", INDOOR | WATER),
    ("weather-water", "thrum-game", "play,ui,sound,multiplayer,weather,water", INDOOR | WEATHER | WATER),
)


def check_feature_trees(root, channel, profiles=FEATURE_TREES, *, report=False, read=None):
    """Check isolated resolutions. A workspace build would silently join unrelated features."""
    errors = []
    for label, package, features, expected in profiles:
        args = ["rustup", "run", channel, "cargo", "tree", "--package", package,
                "--locked", "--offline", "--prefix", "none", "--color", "never", "--format", "{p}"]
        if features is None:
            args += ["--all-targets"]
        else:
            target = "wasm32-unknown-unknown" if label in {"flat-shell", "flat"} else "all"
            args += ["--no-default-features", "--target", target]
            if label not in {"headless-tests", "multiplayer-tests"}:
                args += ["--edges", "normal"]
            if features:
                args += ["--features", features]
        result = (read or subprocess.run)(args, cwd=root, text=True, capture_output=True)
        if result.returncode:
            errors.append(f"{label}: {' '.join(args)} failed: {result.stderr.strip()}")
            continue
        tree = set(re.findall(r"^([\w+-]+) v\d", result.stdout, re.M))
        actual = {name for name in tree if name.startswith("thrum-") or name == "thrum"}
        for name in sorted(expected - actual):
            errors.append(f"{label}: missing required package {name}")
        for name in sorted(actual - expected):
            errors.append(f"{label}: unexpected package {name}")
        if package == "thrum-core":
            for name in sorted(tree & {"rayon", "rayon-core"}):
                errors.append(f"{label}: competing worker pool {name}")
        if "thrum-render" not in expected:
            for name in sorted(tree & DEVICE_RUNTIME):
                errors.append(f"{label}: device dependency {name}")
        elif "wgpu" not in tree:
            errors.append(f"{label}: missing renderer backend wgpu")
        if report:
            print(f"{label} ({len(tree)} packages, {len(actual)} engine) " + " ".join(sorted(actual)))
    return errors


def prose(text):
    return re.sub(r"(?ms)^\s*(`{3,}|~{3,}).*?^\s*\1\s*$", "", text)


def anchors(text):
    text = prose(text)
    result = set(re.findall(r'<a\s+id=[\"\x27]([^\"\x27]+)', text))
    counts = {}
    for heading in re.findall(r"(?m)^#{1,6}\s+(.+?)\s*#*\s*$", text):
        name = re.sub(r"[^\w\- ]", "", heading.lower()).replace(" ", "-")
        count = counts.get(name, 0)
        counts[name] = count + 1
        result.add(name if count == 0 else f"{name}-{count}")
    return result


def check_links(root, files, known=None):
    """The dead links in `files`. A link leads to one of `known`, or by default to a tracked file."""
    errors = []
    count = 0
    if known is None and shape_rules.owns_history(root):
        known = shape_rules.git(root, "ls-files", "-z").stdout.split("\0")
    if known is not None:
        known = {path for path in known if path}
        known |= {parent.as_posix() for path in known for parent in Path(path).parents}

    # Several thousand links share a few hundred destinations. Keep this cache
    # local to the scan so a later check sees edits to a destination.
    @cache
    def headings(dest):
        return anchors(dest.read_text(encoding="utf-8"))

    for path in files:
        if path.is_relative_to(root / "vendor"):
            continue  # the page of somebody's release, whose links lead into their own repository
        for match in LINK.finditer(prose(path.read_text(encoding="utf-8"))):
            value = match[1].strip()
            if value.startswith("<"):
                value = value[1:value.index(">")]
            else:
                value = value.split(' "', 1)[0]
            url = urlsplit(value)
            if url.scheme or url.netloc:
                continue
            if url.path and Path(os.path.normpath(path.parent / unquote(url.path))).is_relative_to(root / ".evidence"):
                continue  # the working folder: records kept on this computer, outside git
            dest = (path.parent / unquote(url.path)).resolve() if url.path else path
            count += 1
            label = f"{path.relative_to(root)}: {value}"
            relative = dest.relative_to(root).as_posix() if dest.is_relative_to(root) else None
            if relative is None or not dest.exists() or (known is not None and relative not in known):
                errors.append(f"missing/outside local link: {label}")
            elif url.fragment and dest.suffix == ".md" and unquote(url.fragment) not in headings(dest):
                errors.append(f"missing anchor: {label}")
    return errors, count


def published_closure(packages, roots):
    """The union of all normal/build/optional/target workspace edges, never dev edges."""
    pending = list(roots)
    found = set()
    while pending:
        name = pending.pop()
        if name in found or name not in packages:
            continue
        found.add(name)
        pending.extend(dep["name"] for dep in packages[name]["dependencies"]
                       if dep.get("path") and dep.get("kind") != "dev")
    return found


def check_published_manifests(root, metadata, policy):
    release = policy.get("published_manifests")
    if release is None:
        return []
    members = set(metadata["workspace_members"])
    packages = {p["name"]: p for p in metadata["packages"] if p["id"] in members}
    published = published_closure(packages, release["roots"])
    version = tomllib.loads((root / "Cargo.toml").read_text())["workspace"]["package"]["version"]
    errors = []
    if not set(release["roots"]) <= published:
        errors.append("published manifest roots must be registered workspace crates")
    for name in sorted(published):
        package = packages[name]
        for dep in package["dependencies"]:
            if not (dep.get("path") or dep["name"] in packages) or not ships_engine_edge(package, dep, root):
                continue
            if dep["req"] != f"={version}":
                errors.append(f"{name}: published engine dependency {dep['name']} must use ={version}")
            if dep["name"] not in published:
                errors.append(f"{name}: packaged dependency {dep['name']} is outside the release closure")
    return errors


def ships_engine_edge(package, dep, root):
    """Cargo strips path-only dev edges but retains even an explicit '*' version."""
    if not dep.get("path") or dep.get("kind") != "dev" or dep["req"] != "*":
        return True
    manifest_path = Path(package["manifest_path"])
    manifest = tomllib.loads(manifest_path.read_text())
    alias = dep.get("rename") or dep["name"]
    # Cargo normalizes cfg() in metadata. Compare the path in each scope
    # rather than assuming an exact spelling of the target expression.
    for scope in [manifest, *manifest.get("target", {}).values()]:
        spec = scope.get("dev-dependencies", {}).get(alias, {})
        base = manifest_path.parent
        if isinstance(spec, dict) and spec.get("workspace"):
            workspace = tomllib.loads((root / "Cargo.toml").read_text())["workspace"]
            spec = workspace.get("dependencies", {}).get(alias, {})
            base = root
        if (isinstance(spec, dict) and "version" in spec and "path" in spec
                and (base / spec["path"]).resolve() == Path(dep["path"]).resolve()):
            return True
    return False


def published_external_error(name, dep, declared, exceptions, resolved):
    dependency = dep["name"]
    pin = declared["requirement"]
    if exceptions.get(dependency, "").strip():
        if dep["req"] != pin:
            return f"{name}: published external dependency must keep exact pin {pin}: {dependency}"
    elif dep["req"].startswith("="):
        return f"{name}: published external dependency must use a range: {dependency}"
    elif dep["req"] != "^" + pin.removeprefix("="):
        return f"{name}: published external dependency must start at {pin}: {dependency}"
    # Cargo matches a version without its build metadata, as in 0.25.17+spec-1.1.0.
    if pin.removeprefix("=") not in {version.partition("+")[0] for version in resolved}:
        return f"{name}: published external dependency must resolve to {pin}: {dependency}"
    return None


def check_packages(root, metadata, policy):
    errors = []
    members = set(metadata["workspace_members"])
    packages = {p["name"]: p for p in metadata["packages"] if p["id"] in members}
    configured = policy["packages"]
    if len(packages) != len(members):
        errors.append("workspace package names must be unique")
    if packages.keys() != configured.keys():
        errors.append(f"package registry mismatch: actual={sorted(packages)}, policy={sorted(configured)}")
    manifests = {str(Path(p["manifest_path"]).resolve().parent): name for name, p in packages.items()}
    boundary = policy.get("boundaries", {})
    if "external_game" in boundary or "game_manifest" in boundary:
        errors.append("games live outside this workspace; remove external_game and game_manifest from .config/architecture.toml")
    for name, entry in configured.items():
        if entry.get("role") == "game" or entry.get("game") is True or "external_game" in entry:
            errors.append(f"games live outside this workspace; workspace package cannot declare itself a game: {name}")
    external = policy.get("external_dependencies", {})
    used_external = set()
    release = policy.get("published_manifests", {})
    published = published_closure(packages, release.get("roots", []))
    exceptions = release.get("exact_exceptions", {})
    locked = tomllib.loads((root / "Cargo.lock").read_text())["package"] if published else []
    versions = {}
    locked_edges = {}
    for entry in locked:
        versions.setdefault(entry["name"], set()).add(entry["version"])
        if entry.get("source") is None:
            locked_edges[entry["name"]] = [item.split() for item in entry.get("dependencies", [])]
    for name, package in packages.items():
        if name not in configured:
            continue
        entry = configured[name]
        manifest_path = Path(package["manifest_path"]).resolve()
        if not manifest_path.is_relative_to(root.resolve()):
            errors.append(f"workspace manifest outside repository: {name}")
        if manifest_path != (root / entry["manifest"]).resolve():
            errors.append(f"unexpected manifest path: {name}")
        manifest = tomllib.loads(manifest_path.read_text(encoding="utf-8"))
        if manifest.get("lints") != {"workspace": True}:
            errors.append(f"{name} must inherit workspace lints")
        for key in ("version", "edition", "rust-version", "publish"):
            if manifest["package"].get(key) != {"workspace": True}:
                errors.append(f"{name} must inherit package.{key}")
        normal = set(entry["allowed_workspace_dependencies"])
        build = set(entry.get("build_workspace_dependencies", []))
        dev_only = set(entry.get("dev_only_workspace_dependencies", []))
        overlap = dev_only & (normal | build)
        if overlap:
            errors.append(f"{name}: workspace dependencies in both lists: {sorted(overlap)}")
        allowed = normal | build | dev_only
        if allowed - packages.keys():
            errors.append(f"unknown dependency in policy for {name}: {sorted(allowed - packages.keys())}")
        actual_edges = {"normal": set(), "dev": set(), "build": set()}
        # Cargo metadata preserves every declared dependency, including dev/build/target/rename.
        for dep in package["dependencies"]:
            dep_path = dep.get("path")
            if dep_path:
                dependency = manifests.get(str(Path(dep_path).resolve()))
                if dependency is None:
                    errors.append(f"{name}: path dependency outside registered workspace: {dep_path}")
                else:
                    kind = dep.get("kind") or "normal"
                    if kind not in actual_edges:
                        errors.append(f"unknown workspace edge kind {kind}: {name} -> {dependency}")
                        continue
                    actual_edges[kind].add(dependency)
                    target = dep.get("target") or "all targets"
                    if dependency in dev_only and kind != "dev":
                        errors.append(f"test-only workspace dependency: {name} -> {dependency} ({kind} on {target})")
                    elif dependency not in allowed or (kind != "build" and dependency not in normal | dev_only):
                        errors.append(f"forbidden workspace dependency: {name} -> {dependency}")
                    elif kind == "build" and dependency not in build:
                        errors.append(f"unregistered build dependency: {name} -> {dependency} on {target}")
            else:
                dependency = dep["name"]
                used_external.add(dependency)
                if dependency in AUDIO_SOURCE_PACKAGES and name != "thrum-cook":
                    errors.append(f"authoring-only audio dependency: {name} -> {dependency}")
                declared = external.get(dependency)
                if declared is None:
                    errors.append(f"unregistered external dependency: {name} -> {dependency}")
                    continue
                required = {"requirement", "license", "purpose", "target_cost"}
                missing = required - declared.keys()
                if missing or any(not str(declared.get(key, "")).strip() for key in required):
                    errors.append(f"incomplete external dependency policy: {dependency}: {sorted(missing)}")
                if dep.get("source") is None or not str(dep["source"]).startswith("registry+"):
                    errors.append(f"external dependency must use a pinned registry release: {dependency}")
                if name in published and not missing:
                    resolved = set()
                    for edge in locked_edges.get(name, []):
                        if edge[0] == dependency:
                            resolved.update(edge[1:2] or versions[dependency])
                    if problem := published_external_error(name, dep, declared, exceptions, resolved):
                        errors.append(problem)
                elif dep.get("req") != declared.get("requirement") or not str(dep.get("req", "")).startswith("="):
                    errors.append(f"external dependency must use declared exact version: {dependency}")
        for kind, permitted in (("normal", normal), ("build", build), ("dev", dev_only)):
            if stale := permitted - actual_edges[kind]:
                errors.append(f"unused {kind} workspace dependency policy for {name}: {sorted(stale)}")
    if external.keys() - used_external:
        errors.append(f"unused external dependency policy: {sorted(external.keys() - used_external)}")
    return errors


def check_unused_direct_dependencies(metadata, policy):
    """Reject a direct dependency whose crate name is never referenced in package Rust source."""
    errors = []
    members = set(metadata["workspace_members"])
    for package in metadata["packages"]:
        if package["id"] not in members:
            continue
        directory = Path(package["manifest_path"]).parent
        if policy["packages"][package["name"]].get("features_only"):
            continue  # It has no code: its dependencies only turn features on.
        implicit = policy["packages"][package["name"]].get("implicit_dependencies", {})
        declared = {
            (dependency.get("rename") or dependency["name"])
            for dependency in package["dependencies"]
        }
        for name, reason in implicit.items():
            if name not in declared or not reason.strip():
                errors.append(f"invalid implicit dependency record: {package['name']} -> {name}")
        texts = [text_of(path) for path in rust_under(directory)]
        for dependency in package["dependencies"]:
            name = (dependency.get("rename") or dependency["name"]).replace("-", "_")
            if dependency["name"] in implicit:
                continue
            path_head = re.compile(rf"\b{re.escape(name)}\s*::")
            # Nearly every name is in one of the first files read, spelled plainly.
            if not any(name in text and path_head.search(text) for text in texts):
                errors.append(f"unused direct dependency: {package['name']} -> {name}")
    return errors


# The two crates a release has in a registry: the one a game names, and the one a person installs. A person's own
# Cargo compiles them, so each is in no workspace but its own.
APART = ("crates/thrum-engine/Cargo.toml", "crates/thrum-start/Cargo.toml")


def check_crates_apart(root):
    """They say which engine they belong to, and bring no other crate."""
    errors = []
    for name in APART:
        path = root / name
        if not path.is_file():
            continue
        manifest = tomllib.loads(path.read_text())
        engine = tomllib.loads((root / "Cargo.toml").read_text())["workspace"]["package"]["version"]
        if manifest["package"]["version"] != engine:
            errors.append(f"{name}: version must be the engine's, {engine}")
        if manifest.get("workspace") != {} or manifest.keys() & {"dependencies", "build-dependencies", "features"}:
            errors.append(f"{name}: a workspace of its own, no dependencies and no features")
    return errors


def check_manifest_inventory(root, metadata):
    """Every package manifest under owned crate/tool roots joins the workspace."""
    members = set(metadata["workspace_members"])
    registered = {Path(p["manifest_path"]).resolve() for p in metadata["packages"] if p["id"] in members}
    discovered = set()
    for owned in (root / "crates", root / "tools", root / "examples", root / "tests"):
        if not owned.exists():
            continue
        for directory, names, files in os.walk(owned):
            names[:] = [n for n in names if n not in {"target", "target.noindex", "tmp", ".git"}
                        and not (n == "fixtures" and Path(directory) == root / "tests")]
            if "Cargo.toml" in files:
                discovered.add((Path(directory) / "Cargo.toml").resolve())
    errors = check_crates_apart(root)
    for path in sorted(discovered - registered - {(root / name).resolve() for name in APART}):
        display = path.relative_to(root.resolve()).as_posix() if path.is_relative_to(root.resolve()) else str(path)
        errors.append(f"unregistered package manifest: {display}")
    return errors


def normal_runtime_packages(root, channel, package, target, *, default_features=True):
    """Read the normal dependency closure of a package for the requested target scope."""
    label = f"{package} on {target}"
    command = [
        "rustup", "run", channel, "cargo", "tree", "--package", package,
        "--target", target, "--edges", "normal", "--prefix", "none",
        "--color", "never", "--locked", "--offline",
    ]
    if not default_features:
        command.append("--no-default-features")
    result = subprocess.run(command, cwd=root, capture_output=True, text=True, check=False)
    if result.returncode:
        raise ValueError(f"{label} runtime dependency tree failed: {result.stderr.strip()}")
    present = {line.split()[0] for line in result.stdout.splitlines() if line.strip()}
    if package not in present:
        raise ValueError(f"{label} is missing from its runtime dependency tree")
    return present


def check_shipping_runtime_closures(root, channel):
    """Keep authoring and SQLite out of each shipping game's normal dependency graph."""
    errors = []
    for package, target in SHIPPING_RUNTIME_TARGETS:
        try:
            present = normal_runtime_packages(root, channel, package, target)
        except ValueError as error:
            errors.append(str(error))
            continue
        errors.extend(
            f"{package} on {target} includes authoring package: {name}"
            for name in sorted(present & RUNTIME_FORBIDDEN_AUTHORING_PACKAGES)
        )
    return errors


def check_sdk_headless_closure(root, channel):
    """Resolve the real headless game alone, including target-specific normal edges."""
    try:
        present = normal_runtime_packages(root, channel, "skylark", "all", default_features=False)
    except ValueError as error:
        return [str(error)]
    return [f"skylark with default features off includes headless-forbidden package: {name}"
            for name in sorted(present & SDK_HEADLESS_FORBIDDEN_PACKAGES)]


def check_platform_sources(root):
    """The simulator and CLI carry one bridge. Only the app shell fetches a web store."""
    def source(name):
        path = root / "crates" / name
        return path.read_text(encoding="utf-8") if path.is_file() else ""

    errors = []
    common = "thrum-app/web/ios/main.swift"
    swift = source(common)
    entry = source("thrum-cli/support/ios-main.swift")
    if swift.count("MobileApplication.start()") != 1 or "protocol ThrumMobileApplication" not in swift:
        errors.append(f"{common}: expected the shared mobile bootstrap")
    if "protocol ThrumMobileApplication" in entry or "MobileApplication.start()" in entry or "struct MobileApplication:" not in entry:
        errors.append("ios-main.swift must supply just the game entry and orientation hook")
    if f"crates/{common}" not in source("thrum-app/ios/build-simulator.sh"):
        errors.append("the simulator must compile the shared Swift source")
    if 'include_str!("ios/main.swift")' not in source("thrum-app/web/lib.rs"):
        errors.append("the platform source package must embed the simulator bootstrap")
    if "thrum_app_web::IOS_BOOTSTRAP" not in source("thrum-cli/src/launch/ios.rs"):
        errors.append("the CLI must use the shared Swift bootstrap")
    if "main_swift()" not in source("thrum-cli/src/export/ios.rs"):
        errors.append("an Xcode export must use the same Swift source as a simulator launch")
    adapter = source("thrum-app/src/web/store.rs")
    if adapter.count('"http://exported.store"') != 1 or adapter.count("DevClient::new(BrowserFetch") != 1:
        errors.append("thrum-app/src/web/store.rs must own both store transports")
    for path in ("crates/thrum-game/src/game/play/web.rs", "tests/scene-kit/src/sky/browser.rs"):
        if not (root / path).is_file():
            errors.append(f"{path}: missing web store consumer")
            continue
        text = (root / path).read_text(encoding="utf-8")
        if any(needle in text for needle in ('"http://exported.store"', "struct ExportedStore", "DevClient::new(BrowserFetch")):
            errors.append(f"{path}: use the app shell's store adapter")
    return errors


RETIRED_ENGINE_TYPES = re.compile(r"\b(?:SkyGame|SceneContributions|DeviceSite|FrameHost)\b")
ENGINE_EXAMPLE = re.compile(r"\b(?:crates|tools|scripts|examples)/[\w/.-]+\.(?:rs|wgsl|py|toml)\b")


def check_contributor_examples(root):
    """Check current guidance even when a code move leaves all Markdown unchanged.

    Normal links miss backticked filenames and the examples inside code fences.
    Restrict the retired names to this skill so historical documents can quote them.
    """
    folder = root / ".agents/skills/thrum-engineering"
    errors = []
    for path in sorted(folder.rglob("*.md")):
        for line, text in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
            for name in RETIRED_ENGINE_TYPES.findall(text):
                errors.append(f"{path.relative_to(root)}:{line}: example uses retired engine type {name}")
            for name in ENGINE_EXAMPLE.findall(text):
                if not (root / name).is_file():
                    errors.append(f"{path.relative_to(root)}:{line}: missing example source {name}")
    return errors


def check_skills(root):
    errors = check_contributor_examples(root)
    for path in (root / ".agents/skills").glob("*/SKILL.md"):
        match = re.match(r"---\n(.*?)\n---", path.read_text(encoding="utf-8"), re.S)
        if not match:
            errors.append(f"missing skill metadata: {path.name}")
            continue
        fields = dict(re.findall(r"^(name|description): (.+)$", match[1], re.M))
        if fields.get("name") != path.parent.name or not fields.get("description"):
            errors.append(f"invalid skill name/description: {path.parent.name}")
    return errors


RUST_ROOTS = ("crates", "examples", "tests", "tools")
TEST_MOD = re.compile(r"(pub(\([^)]*\))?\s+)?mod\s+\w+\s*[;{]")
BARE_IGNORE = re.compile(r"#\[ignore\]")
# Size backstops count code lines: no blanks, comments or inline test modules. A note is a
# prompt to check cohesion, not an instruction to split; the limit stops unbounded growth.
# Small limits fragment coherent code, so these stay deliberately generous.
FILE_LINES = {"production": (1_000, 2_500), "test": (2_000, 4_000)}


def is_test_file(relative):
    name = relative.rsplit("/", 1)[-1]
    return (
        not f"/{relative}".count("/src/")
        or "/src/tests/" in f"/{relative}"
        or name == "tests.rs"
        or name.endswith(("_test.rs", "_tests.rs"))
    )


def code_lines(lines):
    count, skip_to_close, pending_test = 0, False, False
    for line in lines:
        stripped = line.strip()
        if skip_to_close:
            skip_to_close = line != "}"
            continue
        if stripped == "#[cfg(test)]":
            pending_test = True
            continue
        if pending_test and TEST_MOD.match(stripped) and stripped.endswith("{"):
            skip_to_close, pending_test = True, False
            continue
        if not stripped.startswith(("#[", "//")):
            pending_test = False
        if stripped and not stripped.startswith("//"):
            count += 1
    return count


def rust_under(folder):
    for directory, names, files in os.walk(folder):
        names[:] = [n for n in names if n not in {"target", "target.noindex", "tmp"}
                    and not (n == "fixtures" and Path(directory).name == "tests"
                             and (Path(directory).parent / "Cargo.lock").is_file())]
        yield from (Path(directory) / f for f in files if f.endswith(".rs"))


COMPILERS_NAME = re.compile(r"\bany::(\{[^}]*\b)?type_name\b")


def check_engine_names(root):
    """A save, a recording and a digest hold the names of types, and the compiler gives the engine's
    items another crate's name than a game does."""
    source = root / "crates/thrum-game/src"
    names = source / "names.rs"
    return [f"{path.relative_to(root).as_posix()}: use crate::names::type_name, not the compiler's"
            for path in sorted(rust_under(source))
            if path != names and COMPILERS_NAME.search(path.read_text(encoding="utf-8"))]


def rust_files(root):
    return sorted(path for base in RUST_ROOTS for path in rust_under(root / base))


def check_rust_layout(root, files):
    """Keep test code out of production items, explain skipped tests and bound file growth.

    Returns blocking errors and advisory notes.
    """
    errors, notes = [], []
    for path in files:
        relative = path.relative_to(root).as_posix()
        lines = text_of(path).splitlines()
        production = not is_test_file(relative)
        note_at, limit = FILE_LINES["production" if production else "test"]
        size = code_lines(lines)
        if size > limit:
            errors.append(f"{relative}: {size} code lines exceeds {limit}; split by responsibility")
        elif size > note_at:
            notes.append(f"{relative}: {size} code lines; check it still holds one responsibility")
        for index, line in enumerate(lines):
            stripped = line.strip()
            if BARE_IGNORE.search(stripped):
                errors.append(f"{relative}:{index + 1}: #[ignore] needs a reason; timing belongs in benches/")
            if not production or stripped != "#[cfg(test)]":
                continue
            following = next(
                (l.strip() for l in lines[index + 1:] if l.strip() and not l.strip().startswith(("#[", "//"))),
                "",
            )
            if not TEST_MOD.match(following):
                errors.append(f"{relative}:{index + 1}: #[cfg(test)] may gate only a test module, not production items")
    return errors, notes


LONG_TESTS = ".config/long-tests.txt"
REASONED_IGNORE = re.compile(r'#\[ignore\s*=\s*"((?:[^"\\]|\\.)*)"\s*\]')


def parse_main_tier_list(text):
    """Parse the long-test list into its binaries, its feature entries and its errors.

    A long-test line is `<package> <test binary>[::<module>] release|debug`. A feature line is
    `<package> features=<feature>[,<feature>...] [cpu-later] [<test binary>...]`: with no binary it covers
    every test binary of the package. Returns
    ({(package, binary)}, [(package, {feature}, {binary} or None, line)], errors).
    """
    listed, features, errors = set(), [], []
    for number, line in enumerate(text.splitlines(), 1):
        fields = line.split("#", 1)[0].split()
        if not fields:
            continue
        if len(fields) >= 2 and fields[1].startswith("features="):
            names = frozenset(name for name in fields[1].removeprefix("features=").split(",") if name)
            if not names:
                errors.append(f"{LONG_TESTS}:{number}: `features=` names no feature")
                continue
            binaries = fields[3:] if fields[2:3] == ["cpu-later"] else fields[2:]
            features.append((fields[0], names, frozenset(binaries) or None, number))
            continue
        if len(fields) != 3 or fields[2] not in {"release", "debug"}:
            errors.append(f"{LONG_TESTS}:{number}: expected `<package> <test binary>[::<module>] release|debug` "
                          "or `<package> features=<feature>[,...] [cpu-later] [<test binary>...]`")
            continue
        listed.add((fields[0], fields[1]))
    return listed, features, errors


def long_test_list(text):
    """Parse the long-test list's binaries into ({(package, binary)}, errors)."""
    listed, _, errors = parse_main_tier_list(text)
    return listed, errors


def module_files(root_file, module=None, sources=None):
    """Literal Rust files reachable from this Cargo target across all cfg alternatives.

    A test filter selects the root declaration by name, even if its file has an explicit
    path. As in rustc, a named path or include resolves children alongside that file.
    """
    sources = sources or rust_imports.Sources(root_file.parent)
    seen, visited, pending = {}, set(), [(root_file, root_file.parent)]
    while pending:
        path, own = pending.pop()
        if (path, own) in visited:
            continue
        visited.add((path, own))
        links = sources.links_from(path)
        if links is None:
            continue
        seen[path] = None
        for outer, kind, value in links:
            if module and path == root_file and outer != module:
                continue
            if kind == "module":
                child = own / value
                pending += [(child.with_suffix(".rs"), child), (child / "mod.rs", child)]
            else:
                parent = own if kind == "inline" else path.parent
                child = (parent / value).resolve()
                pending.append((child, child.parent))
    return list(seen)[1:] if module else list(seen)


def ordinary_modules(root, path, sources):
    """Walk both ordinary file spellings using the same inventory as the syntax guard.

    Explicit paths, includes and files outside that inventory use the full resolver.
    """
    if not path.is_relative_to(root):
        return None
    name = path.relative_to(root).as_posix()
    pending = [(name, name.rpartition("/")[0])]
    seen = {}
    while pending:
        file, own = pending.pop()
        if file in seen:
            continue
        links = sources.links.get(file)
        if not isinstance(links, list):
            return None
        seen[file] = None
        for _, kind, part in links:
            if kind != "module":
                return None
            child = own + "/" + part
            for source in (child + ".rs", child + "/mod.rs"):
                if source in sources.links:
                    pending.append((source, child))
    return [root / name for name in seen]


def module_reader(root, metadata, sources, known, only=None):
    """Share syntax and traversals across source, test, long-test and feature guards."""
    affected = {parent for name in only or () for parent in (root / name).parents}
    members = set(metadata["workspace_members"])
    folders = [Path(p["manifest_path"]).parent for p in metadata["packages"] if p["id"] in members]
    selected = tuple(f.relative_to(root).as_posix() + "/" for f in folders
                     if (only is None or f in affected) and f.is_relative_to(root))
    sources.declarations(p for p in known if p.endswith(".rs") and p.startswith(selected)
                         and not p.startswith("tests/fixtures/"))

    @cache
    def read(path, module=None):
        if only is not None and module is None:
            ordinary = ordinary_modules(root, path, sources)
            if ordinary is not None:
                return ordinary
        return module_files(path, module, sources)
    return read


def check_source_modules(root, metadata, modules_of=module_files, only=None):
    """Reject abandoned Rust under src/ even when just the declaring parent changed.

    This checks declarations across cfg alternatives. Cargo still decides which
    target compiles a file and named test verdicts prove that its cases ran.
    """
    touched = {parent for name in only or () for parent in (root / name).parents}
    members, errors = set(metadata["workspace_members"]), []
    for package in metadata["packages"]:
        folder = Path(package["manifest_path"]).parent
        if package["id"] not in members or (only is not None and folder not in touched):
            continue
        src = folder / "src"
        if not src.is_dir():
            continue
        missing = set(rust_under(src))
        targets = [Path(target["src_path"]) for target in package["targets"]]
        for target in sorted(targets, key=lambda path: not path.is_relative_to(src)):
            if not missing:
                break
            missing.difference_update(modules_of(target))
        if missing and only is not None:
            # Generated and ignored Rust can be reached through an otherwise ordinary parent.
            for target in targets:
                missing.difference_update(module_files(target))
        for path in sorted(missing):
            errors.append(f"{path.relative_to(root).as_posix()}: no Cargo target of {package['name']} "
                          f"reaches this source file. Declare it in its owning module or remove the abandoned file.")
    return errors


def check_test_files_compiled(root, metadata, modules_of=module_files):
    """Every Rust file under a package's `tests/` folder is compiled by one of its test targets, or by a
    bench or example whose files sit there.

    Cargo builds no file in `tests/` that no target declares, and says nothing, so a test file left out of
    the package's `it` target would never run.
    """
    errors = []
    members = set(metadata["workspace_members"])
    for package in metadata["packages"]:
        folder = Path(package["manifest_path"]).parent / "tests"
        if package["id"] not in members or not folder.is_dir():
            continue
        reached = set()
        for target in package["targets"]:
            if {"test", "bench", "example"} & set(target["kind"]):
                reached.update(path.resolve() for path in modules_of(Path(target["src_path"]).resolve()))
        manifest = Path(package["manifest_path"]).relative_to(root).as_posix()
        it = (folder / "it.rs").relative_to(root).as_posix()
        for path in sorted(folder.rglob("*.rs")):
            if path.resolve() in reached:
                continue
            errors.append(
                f"{path.relative_to(root).as_posix()}: no test target of {package['name']} compiles this file, so "
                f"its tests never run; declare it as `mod {path.stem};` in {it}, or in the module whose folder "
                f"holds it, or as a [[test]] in {manifest} if it has to run apart")
    return errors


def check_long_tests(root, metadata, list_text, modules_of=module_files):
    """A long test runs in a binary, or a module of one, that the long-test list names, and what it names
    holds only long tests.

    `./dev long-tests` runs every ignored test a line reaches, so a long test outside the list runs in no
    tier, and another ignored test inside it would run there unnoticed.
    """
    listed, errors = long_test_list(list_text)
    members = set(metadata["workspace_members"])
    binaries = {}  # file -> {(package, binary)}
    targets, reached = set(), set()
    for package in metadata["packages"]:
        if package["id"] not in members:
            continue
        for target in package["targets"]:
            if "test" not in target["kind"]:
                continue
            targets.add((package["name"], target["name"]))
            source = Path(target["src_path"]).resolve()
            for path in modules_of(source):
                binaries.setdefault(path, set()).add((package["name"], target["name"]))
            for name, entry in listed:
                binary, _, module = entry.partition("::")
                if module and (name, binary) == (package["name"], target["name"]):
                    for path in modules_of(source, module):
                        reached.add((name, entry))
                        binaries.setdefault(path, set()).add((name, entry))
    for package, entry in sorted(listed - targets - reached):
        binary, _, module = entry.partition("::")
        errors.append(f"{LONG_TESTS}: {package} has no module {module} in its test binary {binary}"
                      if (package, binary) in targets else f"{LONG_TESTS}: {package} has no test binary {binary}")
    for path in rust_files(root):
        text = text_of(path)
        if "#[ignore" not in text:
            continue
        relative = path.relative_to(root).as_posix()
        holders = binaries.get(path.resolve(), set())
        for match in REASONED_IGNORE.finditer(text):
            line = text.count("\n", 0, match.start()) + 1
            name = re.search(r"fn\s+(\w+)", text[match.end():])
            name = name.group(1) if name else "?"
            if match.group(1).startswith("long:"):
                if len(match.group(1).removeprefix("long:").split()) < 3:
                    errors.append(f"{relative}:{line}: long test {name} says why it is long after `long:`, as the "
                                  "fault that only this length shows")
                if not holders & listed:
                    errors.append(
                        f"{relative}:{line}: long test {name} is in no test binary or module {LONG_TESTS} names, so it "
                        "runs in no command; add `<package> it::<module> release` there, or make the test fast")
            elif holders & listed:
                found = ", ".join(" ".join(pair) for pair in sorted(holders & listed))
                errors.append(
                    f"{relative}:{line}: ignored test {name} is in {found}, which {LONG_TESTS} names, so "
                    "`./dev long-tests` would run it; only a test whose reason starts `long:` may sit there")
    return errors


CFG_START = re.compile(r"\bcfg(?:_attr)?!?\s*\(")
CFG_FEATURE = re.compile(r'\bfeature\s*=\s*"([^"]+)"')
NOT_START = re.compile(r"\bnot\s*\(")


def balanced(text, start):
    """The index just past the `)` that closes the `(` before `start`."""
    depth, end = 1, start
    while end < len(text) and depth:
        depth += {"(": 1, ")": -1}.get(text[end], 0)
        end += 1
    return end


def cfg_spans(text):
    """Each `cfg`, `cfg_attr` or `cfg!` in the text as (start, end of its arguments, start of arguments)."""
    return [(m.start(), balanced(text, m.end()), m.end()) for m in CFG_START.finditer(text)]


def every_test_build(arguments):
    """Whether a `cfg` holds in every test build whatever its features: `any(..)` with a plain `test` in it."""
    start = re.match(r"\s*any\s*\(", arguments)
    if not start:
        return False
    depth, members = 0, [""]
    for letter in arguments[start.end():balanced(arguments, start.end()) - 1]:
        depth += {"(": 1, ")": -1}.get(letter, 0)
        if letter == "," and not depth:
            members.append("")
        else:
            members[-1] += letter
    return "test" in (member.strip() for member in members)


def gating_features(arguments):
    """The features a `cfg`'s arguments need on. A feature under `not(...)` only turns code off, and code
    that runs with a feature off already runs in `./dev check`, so it is left out."""
    if every_test_build(arguments):
        return []
    kept, last = [], 0
    for m in NOT_START.finditer(arguments):
        if m.start() < last:
            continue
        kept.append(arguments[last:m.start()])
        last = balanced(arguments, m.end())
    kept.append(arguments[last:])
    return CFG_FEATURE.findall("".join(kept))


def cfg_features(text, spans=None):
    """Every Cargo feature a `cfg`, `cfg_attr` or `cfg!` in the text gates on, with its line. With `spans`,
    only cfgs that start inside one of those (start, end) ranges."""
    found = []
    for start, end, arguments in cfg_spans(text):
        if spans is not None and not any(a <= start < b for a, b in spans):
            continue
        line = text.count("\n", 0, start) + 1
        found += [(line, name) for name in gating_features(text[arguments:end - 1])]
    return found


ATTRIBUTE = re.compile(r"#!?\[")
TEST_TOKEN = re.compile(r"\btest\b")
TEST_MOD = re.compile(r"\s*(?:pub(?:\([^)]*\))?\s+)?mod\s+(\w+)\s*([;{])")


def test_code(text):
    """Where test code sits in a source file that is not itself a test file, and the modules it declares
    test-only. Returns ([(start, end)], [(module name, `#[path]` or None)]).

    Test code is a `#[cfg(...)]`-gated module whose cfg names `test` (its body, or its file), any item whose
    attributes hold `#[test]` or a cfg naming `test` (its attributes), and those attributes' cfgs.
    """
    plain = mask(text, strings=True)
    spans, files = [], []
    position = 0
    while (m := ATTRIBUTE.search(plain, position)):
        # One run of attributes, then the item they belong to.
        run_start, end = m.start(), m.start()
        attributes = []
        while (a := ATTRIBUTE.match(plain, end)) or (attributes and plain[end:end + 1].isspace()):
            if a:
                close = end + plain[end:].find("[") + 1
                depth, j = 1, close
                while j < len(plain) and depth:
                    depth += {"[": 1, "]": -1}.get(plain[j], 0)
                    j += 1
                attributes.append(plain[a.end():j - 1])
                end = j
            else:
                end += 1
        position = max(end, m.end())
        testing = any(attr.strip() == "test" or attr.strip().endswith("::test")
                      or (attr.lstrip().startswith("cfg") and TEST_TOKEN.search(attr)) for attr in attributes)
        if not testing:
            continue
        spans.append((run_start, end))
        module = TEST_MOD.match(plain, end)
        if module and any(attr.lstrip().startswith("cfg") and TEST_TOKEN.search(attr) for attr in attributes):
            if module.group(2) == "{":
                body = balanced(plain.replace("{", "(").replace("}", ")"), module.end())
                spans.append((module.end(), body))
                position = body
            else:
                path = next((re.search(r'"([^"]+)"', text[run_start:end]) for attr in attributes
                             if attr.lstrip().startswith("path")), None)
                files.append((module.group(1), path.group(1) if path else None))
    return spans, files


def workspace_features(packages):
    """The features `cargo test --workspace` turns on for each package on this Mac.

    A package's default features, and those another member turns on through a dependency that is not
    optional and not only for wasm32, with what each of them turns on in turn. A test those gate runs in
    every build already.
    """
    names = {package["name"]: package for package in packages}
    enabled = {name: set(package["features"].get("default", [])) for name, package in names.items()}
    for package in packages:
        for dependency in package["dependencies"]:
            target = dependency.get("target") or ""
            if dependency["name"] not in names or dependency["optional"] or (
                    "wasm32" in target and not target.startswith("cfg(not(")):
                continue
            enabled[dependency["name"]].update(dependency["features"])
    for name, features in enabled.items():
        pending = list(features)
        while pending:
            for implied in names[name]["features"].get(pending.pop(), []):
                if implied not in features and implied in names[name]["features"]:
                    features.add(implied)
                    pending.append(implied)
    return enabled


LIBRARY_KINDS = {"lib", "rlib", "dylib", "cdylib", "staticlib", "proc-macro"}


def check_feature_tests(root, metadata, list_text, modules_of=module_files):
    """No Cargo feature takes a test out of every tier unnoticed, however the test is gated.

    A test target's `required-features`, and every feature a `cfg` gates test code on, must be covered by a
    feature line of the long-test list for that file's package: whole, or by the test binary the code builds
    into, where `lib` names the library's own tests. Test code is every file a test target reaches, every
    file of a test-only module, and in any other source file the test modules, `#[test]` items and cfgs that
    name `test`. A file several binaries share, or test code outside the library's tree and the test
    targets, is covered only by a whole entry. `./dev check` lints the listed packages with those features
    and `./dev long-tests` runs them.
    """
    _, entries, _ = parse_main_tier_list(list_text)
    members = set(metadata["workspace_members"])
    packages = [p for p in metadata["packages"] if p["id"] in members]
    names = {p["name"]: p for p in packages}
    errors = []
    for package, features, binaries, number in entries:
        if package not in names:
            errors.append(f"{LONG_TESTS}:{number}: no workspace package {package}")
            continue
        targets = {t["name"] for t in names[package]["targets"] if "test" in t["kind"]}
        if any(set(t["kind"]) & LIBRARY_KINDS for t in names[package]["targets"]):
            targets.add("lib")
        for binary in sorted((binaries or set()) - targets):
            errors.append(f"{LONG_TESTS}:{number}: {package} has no test binary {binary}")
        known = set(names[package].get("features", {}))
        for feature in sorted(f for f in features if "/" not in f and f not in known):
            errors.append(f"{LONG_TESTS}:{number}: {package} has no feature {feature}")

    always = workspace_features(packages)

    def covered(package, feature, holders):
        """One line turns on `feature` (a name or a set that must all be on together) for these holders."""
        wanted = ({feature} if isinstance(feature, str) else set(feature)) - always.get(package, set())
        if not wanted:
            return True
        for listed, features, binaries, _ in entries:
            if listed != package or not wanted <= features:
                continue
            if binaries is None or (len(holders) == 1 and holders <= binaries):
                return True
        return False

    def missing(where, package, feature, how):
        return (f"{where}: {how} feature {feature}, and no line of {LONG_TESTS} covers {package} with it, so "
                f"its tests run in no tier; add `{package} features={feature}` there, whole or with the test "
                "binary (`lib` for the library's own tests)")

    binaries, owners, library = {}, [], set()  # file -> {binary}; (package directory, name); library files
    for package in packages:
        directory = Path(package["manifest_path"]).resolve().parent
        owners.append((f"{directory}/", package["name"]))
        for target in package["targets"]:
            source = Path(target["src_path"]).resolve()
            if set(target["kind"]) & LIBRARY_KINDS:
                library.update(modules_of(source))
            if "test" not in target["kind"]:
                continue
            required = target.get("required-features", [])
            if required and not covered(package["name"], required, {target["name"]}):
                # Cargo builds the target only when every one is on, so one line must give them all.
                where = Path(package["manifest_path"]).resolve().relative_to(root).as_posix()
                errors.append(missing(f"{where} [[test]] {target['name']}", package["name"], ",".join(required),
                                      "requires"))
            for path in modules_of(source):
                binaries.setdefault(path, set()).add(target["name"])
    owners.sort(key=lambda owner: len(owner[0]), reverse=True)

    # Source files: test-only module files, then the test code inside every other file.
    sources = {path.resolve(): path for path in rust_files(root)}
    test_files, scanned = set(), {}
    for resolved, path in sources.items():
        if resolved in binaries:
            continue
        relative = path.relative_to(root).as_posix()
        if is_test_file(relative) or "/tests/" in relative:
            test_files.add(resolved)
            continue
        text = text_of(path)
        if "test" not in text:
            continue
        spans, modules = test_code(text)
        scanned[resolved] = (text, spans)
        own = resolved.parent if resolved.name in {"lib.rs", "main.rs", "mod.rs"} else resolved.parent / resolved.stem
        for name, explicit in modules:
            roots = [(resolved.parent / explicit).resolve()] if explicit else [own / f"{name}.rs", own / name / "mod.rs"]
            for module_root in roots:
                if module_root.is_file():
                    test_files.update(modules_of(module_root))
    for resolved, path in sorted(sources.items(), key=lambda item: item[1]):
        if resolved in binaries or resolved in test_files:
            text, spans = text_of(path), None
        elif resolved in scanned and scanned[resolved][1]:
            text, spans = scanned[resolved]
        else:
            continue
        if "feature" not in text:
            continue
        package = next((name for directory, name in owners if str(resolved).startswith(directory)), None)
        if package is None:
            continue
        holders = binaries.get(resolved) or ({"lib"} if resolved in library else set())
        reported = set()
        relative = path.relative_to(root).as_posix()
        for line, feature in cfg_features(text, spans):
            if feature not in reported and not covered(package, feature, holders):
                reported.add(feature)
                errors.append(missing(f"{relative}:{line}", package, feature, "a `cfg` gates a test on"))
    return errors


# What a script may import from outside the repository.
SCRIPT_PACKAGES = {"numpy"}
IMPORT_LINE = re.compile(r"\bfrom\s+([\w.]+)\s+import\b|\bimport\s+([\w.](?:[\w., \t]|\\\n)*)")


def check_script_imports(root, files):
    """A script that imports a deleted neighbour fails only when somebody runs it, so name it here."""
    errors = []
    beside = cache(lambda folder: {other.stem for other in folder.glob("*.py")})
    for path in files:
        known = beside(path.parent) | beside(root / "scripts") | SCRIPT_PACKAGES | sys.stdlib_module_names
        text = path.read_text(encoding="utf-8")
        # Parsing them all takes a second. A line that seems to import is parsed only when it names something
        # unknown, which it may do in a string.
        names = [name for match in IMPORT_LINE.finditer(text) for name in (match[1] or match[2].replace("\\\n", "")).split(",")]
        if all(name.split()[0].split(".")[0] in known for name in names if name.strip()):
            continue
        for node in ast.walk(ast.parse(text)):
            if isinstance(node, ast.Import):
                names = [alias.name for alias in node.names]
            elif isinstance(node, ast.ImportFrom) and node.level == 0:
                names = [node.module]
            else:
                continue
            errors += [f"{path.relative_to(root)}:{node.lineno}: imports {name}, which does not exist"
                       for name in names
                       if name.split(".")[0] not in known]
    return errors


def markdown_files(root):
    result = []
    for directory, names, files in os.walk(root):
        # A nested checkout owns its own checks, including in-progress docs.
        # Worktrees use a .git file; ordinary clones use a directory.
        names[:] = [n for n in names
                    if n not in {".git", "target", "target.noindex", "tmp", "__pycache__"}
                    # What ./dev release made.
                    and not (n == "release" and Path(directory) == root)
                    and not (Path(directory) / n / ".git").exists()]
        result.extend(Path(directory) / f for f in files if f.endswith(".md"))
    return sorted(result)


def tracked_scripts(known=None):
    return [ROOT / path for path in (shape_rules.files_in(ROOT) if known is None else known)
            if path.startswith("scripts/") and path.endswith(".py") and (ROOT / path).is_file()]


def workspace_metadata(root):
    """Cargo's description of the workspace's packages, and the toolchain channel that gave it."""
    # Explicit rustup avoids silently using an unrelated standalone Cargo installation.
    channel = tomllib.loads((root / "rust-toolchain.toml").read_text(encoding="utf-8"))["toolchain"]["channel"]
    output = subprocess.check_output(["rustup", "run", channel, "cargo", "metadata", "--no-deps", "--format-version", "1", "--locked", "--offline"], cwd=root, encoding="utf-8")
    return json.loads(output), channel


def check_crate_policy(root):
    """The faults of the workspace's crates: their edges, versions, releases and what the games ship."""
    policy = tomllib.loads((root / ".config/architecture.toml").read_text(encoding="utf-8"))
    errors = []
    errors += sim2d_profile.coverage_errors(policy["packages"])
    profile_packages = sim2d_profile.profile_packages(policy["packages"])
    allowed = {"thrum-core", *profile_packages}
    for name, entry in profile_packages.items():
        errors += [f"{name}: {error}" for error in sim2d_profile.package_configuration_errors(entry, allowed)]
    metadata, channel = workspace_metadata(root)
    errors += check_packages(root, metadata, policy)
    errors += check_published_manifests(root, metadata, policy)
    errors += check_unused_direct_dependencies(metadata, policy)
    errors += check_manifest_inventory(root, metadata)
    return errors, metadata, channel


def source_targets(root, known):
    """Reuse Cargo's source roots for body edits. Full checks still ask Cargo.

    A target can appear or disappear without touching a manifest. Include the
    complete workspace inventory, including untracked paths, and manifest bytes.
    """
    folder = root / "target"
    if not folder.is_dir():
        return workspace_metadata(root)[0]
    manifests = {root / path for path in known if path.endswith(("Cargo.toml", "Cargo.lock"))}
    inputs = manifests | {root / "rust-toolchain.toml"}
    home = Path(os.environ.get("CARGO_HOME", Path.home() / ".cargo"))
    for directory in (home, *(base / ".cargo" for base in (root, *root.parents))):
        inputs.update(directory / name for name in ("config", "config.toml"))
    environment = {k: v for k, v in os.environ.items()
                   if k.startswith(("CARGO_", "RUST", "HOST", "TARGET")) or k == "PATH"}
    stamp = sha256(Path(__file__).read_bytes())
    stamp.update(os.fsencode(root))
    stamp.update(json.dumps(environment, sort_keys=True).encode())
    stamp.update(os.fsencode("\0".join(known)))
    for path in sorted(inputs):
        if path.is_file():
            stamp.update(os.fsencode(path) + b"\0" + sha256(path.read_bytes()).digest())
    version = stamp.hexdigest()
    path = folder / "source-targets.json"
    previous = rust_imports.read_cache(path, version)
    if previous:
        return previous
    metadata, _ = workspace_metadata(root)
    if all(Path(pkg["manifest_path"]) in manifests for pkg in metadata["packages"]):
        packages = [{key: pkg[key] for key in ("id", "name", "manifest_path", "targets")}
                    for pkg in metadata["packages"]]
        rust_imports.write_cache(path, version, {"workspace_members": metadata["workspace_members"],
                                                 "packages": packages})
    return metadata


def only(paths):
    """The checks that need nothing but the named files, and the crate policy when one of them decides it.
    A path may be of a file the change deleted."""
    files = [path for path in paths if (ROOT / path).is_file()]
    markdown = [ROOT / path for path in files if path.endswith(".md")]
    known = shape_rules.files_in(ROOT)
    errors = check_links(ROOT, markdown, known)[0] if markdown else []
    sources = rust_imports.Sources(ROOT)
    errors += shape_rules.check_files(ROOT, paths, known, sources)
    errors += sim2d_profile.simulation_source_errors(ROOT, files)
    errors += check_skills(ROOT)
    errors += check_platform_sources(ROOT)
    errors += rust_compiler.disagreements(ROOT, files)
    if any(path.startswith("scripts/") and path.endswith(".py") for path in paths):
        errors += check_script_imports(ROOT, tracked_scripts(known))
    errors += ported.check(ROOT, known)
    rust = [ROOT / path for path in files if path.endswith(".rs") and path.startswith(RUST_ROOTS)]
    errors += check_rust_layout(ROOT, rust)[0]
    if maturity_ledger.LEDGER in files:
        errors += maturity_ledger.check(ROOT)
    if any(path.endswith(("Cargo.toml", "Cargo.lock", "architecture.toml")) for path in paths):
        problems, metadata, channel = check_crate_policy(ROOT)
        errors += problems
        read = dev_features.tree_reader(ROOT, metadata, known, quick=True)
        errors += check_feature_trees(ROOT, channel, read=read)
    else:
        metadata = None
    if any(path.endswith(dev_features.INPUTS) for path in files):
        if metadata is None:
            metadata, channel = workspace_metadata(ROOT)
            read = dev_features.tree_reader(ROOT, metadata, known, quick=True)
        errors += dev_features.check(ROOT, metadata, channel, read=read)
    folders = {ROOT / path[:path.index("/tests/")] for path in paths if "/tests/" in path and path.endswith(".rs")}
    if folders or any(path.startswith(RUST_ROOTS) and path.endswith((".rs", "Cargo.toml")) for path in paths):
        if metadata is None:
            metadata = source_targets(ROOT, known)
        modules_of = module_reader(ROOT, metadata, sources, known, paths)
        errors += check_source_modules(ROOT, metadata, modules_of, paths)
        if folders:
            packages = [package for package in metadata["packages"] if Path(package["manifest_path"]).parent in folders]
            errors += check_test_files_compiled(ROOT, dict(metadata, packages=packages), modules_of)
    return errors


# Cargo unifies dependencies of selected packages. A --workspace pass can silently compile a case out.
ISOLATED_TESTS = (
    ("thrum-game", "", "game::assets::tests::a_picture_shader_name_in_a_comment_does_not_change_a_surface_file"),
    ("thrum-game", "", "game::recording::sent::tests::a_packed_recording_names_the_missing_feature"),
    ("thrum-cli", "", "sound_catalog::a_store_cooked_with_other_layers_refuses_startup"),
    ("thrum-cli", "", "figures::a_person_turns_hard_and_never_skates"),
    ("thrum-cli", "", "cloth::the_cloak_stays_out_of_the_legs"),
    ("thrum-cli", "", "effect_files_cli::the_cooker_and_the_headless_loader_refuse_the_same_effect_at_the_same_field"),
    ("thrum-game", "play,ui,sound", "game::play::hosted::outdoors::tests::drawing_a_wood_needs_only_play"),
    ("thrum-game", "water", "game::play::hosted::outdoors::tests::a_game_with_weather_says_which_feature_draws_it"),
    ("thrum-game", "weather", "game::play::hosted::outdoors::tests::a_game_with_water_says_which_feature_draws_it"),
)


LIGHT_TESTS = "synthetic::preparation::light_group_binding::"
WATER_TESTS = "prepare::portable::tests::"
STAGE_BUDGETS = (
    ("thrum-render", "", "binding::tests::the_four_webgpu_ceilings_apply_per_stage_across_groups_and_arrays"),
    ("thrum-render", "", "abi::light::tests::the_sky_and_weather_have_disjoint_lanes_in_one_binding"),
    ("thrum-render", "", "graph::tests::environment_reads_require_every_byte_and_only_the_producers_they_use"),
    ("thrum-render", "", "hook::tests::the_checker_reserves_the_display_and_sprite_globals"),
    ("thrum-render", "", "hook::tests::the_native_checker_and_the_composed_fragment_use_the_same_interface"),
    ("thrum-render", "", LIGHT_TESTS + "view_volume_with_all_providers_stays_within_webgpu_texture_limit"),
    ("thrum-render", "", LIGHT_TESTS + "connected_front_fits_the_same_layout_on_wet_dry_and_mirror_draws"),
    ("thrum-render", "", LIGHT_TESTS + "layout_and_shaders_match_table"),
    ("thrum-render", "", LIGHT_TESTS + "a_page_has_room_for_its_ground_whatever_the_weather"),
    ("thrum-water", "", WATER_TESTS + "cloud_lit_shore_fits_the_fragment_budget_even_without_a_mirror"),
    ("thrum-water", "", WATER_TESTS + "wet_front_surface_and_film_share_the_portable_limits"),
)


def isolated_for(paths, cases=ISOLATED_TESTS):
    """Select from the same package and case names as CI, even for deleted source files."""
    changed = set(paths)
    if changed.intersection({
        "Cargo.toml", "Cargo.lock", "scripts/repo_check.py", "tools/dev-features/Cargo.toml",
        "crates/thrum-test-support/Cargo.toml", "crates/thrum-game/build.rs",
        "crates/thrum-game/Cargo.toml", "crates/thrum-cli/Cargo.toml",
    }):
        return cases

    def touches(package, case):
        # The CLI cases are in the it integration binary. A Rust module
        # can live inline in any ancestor, in name.rs or in name/mod.rs.
        base = f"crates/{package}/"
        directory, entry = ("tests/", "it.rs") if package == "thrum-cli" else ("src/", "lib.rs")
        folder = base + directory
        if folder + entry in changed:
            return True
        for part in case.split("::")[:-1]:
            folder += part
            if folder + ".rs" in changed or folder + "/mod.rs" in changed:
                return True
            folder += "/"
        return False

    return tuple(row for row in cases if touches(row[0], row[2]))


def isolated_tests(root, cases=ISOLATED_TESTS):
    """Run one library with only the requested features and verify the exact libtest verdict."""
    errors = []
    for package, features, case in cases:
        target = ["--test", "it"] if package == "thrum-cli" else ["--lib"]
        args = ["./dev", "cargo", "test", "--offline", "--locked", "--color", "never",
                "--package", package, *target, "--no-default-features"]
        if features:
            args += ["--features", features]
        args += [case, "--", "--exact", "--format", "pretty"]
        result = subprocess.run(args, cwd=root, text=True, capture_output=True)
        passed = result.stdout.splitlines().count(f"test {case} ... ok")
        if result.returncode or passed != 1:
            errors.append(f"{' '.join(args)}: expected one passing {case}, found {passed}\n"
                          f"{result.stderr}{result.stdout}")
        else:
            print(f"{package} ({features or 'no features'}): {case} passed once")
    return errors


def report(errors):
    if errors:
        print("\n".join(sorted(set(errors))), file=sys.stderr)
    return bool(errors)


def main():
    if sys.argv[1:] == ["--feature-trees"]:
        return int(report(check_feature_trees(ROOT, rust_compiler.CHANNEL, report=True)))
    if sys.argv[1:] == ["--stage-budgets"]:
        return int(report(isolated_tests(ROOT, STAGE_BUDGETS)))
    if sys.argv[1:] == ["--isolated-tests"]:
        return int(report(isolated_tests(ROOT)))
    if sys.argv[1:2] in (["--only"], ["--quick"]):
        paths = sys.argv[2:]
        if report(only(paths)):
            return 1
        if sys.argv[1] == "--quick" and (cases := isolated_for(paths)):
            if report(isolated_tests(ROOT, cases)):
                return 1
        print(f"Repository checks passed for {len(paths)} files.")
        return 0
    files = markdown_files(ROOT)
    errors, links = check_links(ROOT, files)
    known = shape_rules.files_in(ROOT)
    sources = rust_imports.Sources(ROOT)
    errors += shape_rules.check(ROOT, known=known, sources=sources)
    errors += check_skills(ROOT)
    errors += check_platform_sources(ROOT)
    errors += rust_compiler.disagreements(ROOT, known)
    errors += check_script_imports(ROOT, tracked_scripts(known))
    errors += check_engine_names(ROOT)
    layout_errors, notes = check_rust_layout(ROOT, rust_files(ROOT))
    errors += layout_errors
    for note in notes:
        print(f"note: {note}", file=sys.stderr)
    errors += maturity_ledger.check(ROOT)
    errors += ported.check(ROOT, known)
    crate_errors, metadata, channel = check_crate_policy(ROOT)
    errors += crate_errors
    cli_profile = (ROOT / "crates/thrum-cli/support/portable-profile.toml").read_bytes()
    derive_profile = sim2d_profile.SDK_FINGERPRINT_PROFILE.read_bytes()
    if cli_profile != derive_profile or derive_profile != sim2d_profile.PROFILE.read_bytes():
        errors.append("the packaged portable profiles must match each other and the workspace profile")
    errors += check_shipping_runtime_closures(ROOT, channel)
    errors += check_sdk_headless_closure(ROOT, channel)
    read = dev_features.tree_reader(ROOT, metadata, known, quick=False)
    errors += check_feature_trees(ROOT, channel, read=read)
    errors += dev_features.check(ROOT, metadata, channel, read=read)
    long_tests = (ROOT / LONG_TESTS).read_text(encoding="utf-8")
    # These guards inspect the same test and library roots. Share
    # their Rust module walks for this invocation only.
    modules_of = module_reader(ROOT, metadata, sources, known)
    errors += check_source_modules(ROOT, metadata, modules_of)
    errors += check_test_files_compiled(ROOT, metadata, modules_of)
    errors += check_long_tests(ROOT, metadata, long_tests, modules_of)
    errors += check_feature_tests(ROOT, metadata, long_tests, modules_of)
    if report(errors):
        return 1
    print(f"Repository checks passed: {len(files)} Markdown files, {links} local links, the maturity ledger's shape and crate policy.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
