"""Isolated package sets and device exclusions for each shipped Thrum profile."""
from pathlib import Path
import re
import subprocess


# Cargo's default all-targets tree includes CLI test, build and target-specific edges. Engine sets
# below are the normal packages linked into a game. Audio format readers need no audio device.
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
GENERAL_TREES = (
    ("core", "thrum-core", "", {"thrum-core"}),
    ("cli", "thrum-cli", None, TOOL),
    ("headless", "thrum-game", "", HEADLESS),
    ("multiplayer", "thrum-game", "multiplayer", MATCH),
    # Cargo includes dev-only, build and target-specific edges in these two resolutions.
    ("headless-tests", "thrum-game", "", HEADLESS | GAME_TESTS),
    ("multiplayer-tests", "thrum-game", "multiplayer", MATCH | GAME_TESTS),
    ("platform", "thrum-app", "interface,gamepad,browser-capture,pinned-metal", FLAT_SHELL),
    ("flat-shell", "thrum-app", "interface,gamepad,browser-capture,pinned-metal", FLAT_SHELL),
    ("all-indoor", "thrum-game", "play,ui,sound,multiplayer", INDOOR),
    ("all-weather", "thrum-game", "play,ui,sound,multiplayer,weather", INDOOR | WEATHER),
    ("all-water", "thrum-game", "play,ui,sound,multiplayer,water", INDOOR | WATER),
    ("all-weather-water", "thrum-game", "play,ui,sound,multiplayer,weather,water", INDOOR | WEATHER | WATER),
)


PAGE_SPEC = "crates/thrum-cli/tests/fixtures/page-features.tsv"
PAGE_INPUTS = {PAGE_SPEC, "crates/thrum-engine/engine.rs", "crates/thrum-cli/src/engine/set.rs",
               "scripts/cargo_profiles.py"}
PAGE_PACKAGES = {
    "flat": FLAT,
    "indoor": INDOOR,
    "weather": INDOOR | WEATHER,
    "water": INDOOR | WATER,
    "weather-water": INDOOR | WEATHER | WATER,
}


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


def profiles(root):
    """Use exactly the page targets and feature sets verified against Fit::features in Rust."""
    rows = (Path(root) / PAGE_SPEC).read_text(encoding="utf-8").splitlines()
    recipes = [row.split("\t") for row in rows]
    if any(len(row) != 2 for row in recipes) or [row[0] for row in recipes] != list(PAGE_PACKAGES):
        raise ValueError(f"{PAGE_SPEC} must list each page feature set once in shipping order")
    return GENERAL_TREES + tuple(
        (label, "thrum-game", features, PAGE_PACKAGES[label]) for label, features in recipes
    )


def check_feature_trees(root, channel, selected=None, *, metadata, report=False, read=None):
    """Check isolated resolutions. A workspace build would silently join unrelated features."""
    members = set(metadata["workspace_members"])
    local = {p["name"] for p in metadata["packages"] if p["id"] in members}
    errors = []
    if selected is None:
        try:
            selected = profiles(root)
        except (OSError, ValueError) as error:
            return [str(error)]
    for label, package, features, expected in selected:
        args = ["rustup", "run", channel, "cargo", "tree", "--package", package,
                "--locked", "--offline", "--prefix", "none", "--color", "never", "--format", "{p}"]
        if features is None:
            args += ["--all-targets"]
        else:
            target = "wasm32-unknown-unknown" if label in PAGE_PACKAGES or label == "flat-shell" else "all"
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
        # A local example or tool can pull game code into the engine without
        # a thrum- prefix. Keep checking Thrum packages from outside the workspace too.
        actual = {name for name in tree if name in local or name.startswith("thrum-") or name == "thrum"}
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
            print(f"{label} ({len(tree)} packages, {len(actual)} engine or workspace) " + " ".join(sorted(actual)))
    return errors
