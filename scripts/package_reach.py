"""The checks shared by the engine's package inventory and a game built outside this checkout."""
from functools import lru_cache
from pathlib import Path
import re
import tomllib


RULES = {
    "test-crate-edges": (1, "tests", "use support only in dev-dependencies and fixtures normally only in the proving ground"),
    "package-reach": (1, "crossing-crate-boundaries", "use a public package API or registered shared fixture package"),
}
PATTERNS = ".agents/skills/thrum-engineering/references/patterns.md"


def advice(entry):
    _, section, remedy = entry
    return f"{remedy}; read {PATTERNS}#{section}"


# Raw strings, quoted strings, chars (not lifetimes) and comments. Block comments nest, so only their
# start is matched here.
LEXEME = re.compile(r'r(#*)".*?"\1|"(?:[^"\\]|\\.)*"|\'(?:\\.[^\'\n]*|[^\'\\\n])\'|//[^\n]*|/\*', re.S)
NESTED = re.compile(r'/\*|\*/')


def mask(text, strings=False):
    """The text with comments, and with `strings` its literals too, turned to spaces, newlines kept."""
    return _masks(text)[strings]


@lru_cache(maxsize=None)
def _masks(text):
    """Both forms at once: finding the comments and literals is the slow part, and most files need both."""
    comments, both, kept, kept_both, at = [], [], 0, 0, 0
    while match := LEXEME.search(text, at):
        start, at = match.span()
        if match.group() == "/*":
            depth = 1
            while depth and at < len(text):
                nested = NESTED.search(text, at)
                if not nested:
                    at = len(text)
                    break
                depth += 1 if nested.group() == "/*" else -1
                at = nested.end()
        lexeme = text[start:at]
        blank = "\n".join([" " * len(line) for line in lexeme.split("\n")]) if "\n" in lexeme else " " * (at - start)
        both += [text[kept_both:start], blank]
        kept_both = at
        if text[start] == "/":
            comments += [text[kept:start], blank]
            kept = at
    return "".join(comments) + text[kept:], "".join(both) + text[kept_both:]


def package_for(path, packages):
    # The nearest registered ancestor owns this path. Check just its
    # parents, including the root package of an external game.
    if path in packages:
        return path
    return next((parent for parent in path.parents if parent in packages), None)


def path_attributes(comments, code):
    """Yield real Rust path attributes and their literal targets."""
    literal = r'(?:r(\#*)"(.*?)"\1|"((?:\\.|[^"\\])*)")'
    for match in re.finditer(r'#\s*\[\s*path\s*=\s*' + literal + r'\s*\]', comments, re.S):
        if code[match.start()] == "#":
            yield match.start(), match.group(2) if match.group(2) is not None else match.group(3)


INCLUDE = re.compile(r'\binclude(?:_str|_bytes)?\s*!\s*\(\s*(?:r(\#*)"(.*?)"\1|"((?:\\.|[^"\\])*)")', re.S)


def path_sites(comments, code):
    """Literal paths in Rust module attributes and includes, in source-rule order."""
    if "path" in code:
        for offset, target in path_attributes(comments, code):
            yield "path-attribute", offset
            yield "package-reach", offset, target
    for match in INCLUDE.finditer(comments) if "include" in code else ():
        if code[match.start():match.start() + 7] == "include":
            target = match.group(2) if match.group(2) is not None else match.group(3)
            yield "package-reach", match.start(), target


class PackageRoots:
    """Resolve each package once per inventory, including symlinks to other folders."""

    def __init__(self, root):
        self.root = root
        self.roots = {}

    def outside(self, relative, package, target):
        if not package:
            return False
        if package not in self.roots:
            self.roots[package] = (self.root / package).resolve()
        return not (self.root / Path(relative).parent / target).resolve().is_relative_to(self.roots[package])


def dependency_sites(manifest, package):
    """All kinds, including target-specific, renamed and workspace dependencies."""
    def visit(table):
        for key, value in table.items():
            if key in {"dependencies", "dev-dependencies", "build-dependencies"}:
                yield from value.items()
            elif isinstance(value, dict):
                yield from visit(value)
    yield from visit(manifest)


def test_edge_sites(manifest, workspace, registry):
    """Resolve dependency identities across renamed, inherited and target tables."""
    roles = {name: entry.get("test_role") for name, entry in registry.get("packages", {}).items()}
    consumer = manifest.get("package", {}).get("name")
    proving_ground = registry.get("boundaries", {}).get("proving_ground")
    if registry.get("packages", {}).get(consumer, {}).get("features_only"):
        return  # It holds no code, so nothing it names reaches a program.

    def visit(table):
        for kind, value in table.items():
            if kind in {"dependencies", "dev-dependencies", "build-dependencies"}:
                for alias, dependency in value.items():
                    if isinstance(dependency, dict) and dependency.get("workspace"):
                        dependency = workspace.get(alias, {})
                    name = dependency.get("package", alias) if isinstance(dependency, dict) else alias
                    role = roles.get(name)
                    if ((role == "support" and kind != "dev-dependencies")
                            or (role == "fixtures" and (kind == "build-dependencies"
                                or (kind == "dependencies" and consumer != proving_ground)))):
                        yield alias
            elif isinstance(value, dict):
                yield from visit(value)
    yield from visit(manifest)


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
            errors.append(f"{folder.relative_to(game)}/Cargo.toml: test-crate-edges: {alias}: {advice(RULES['test-crate-edges'])}")
    packages = {folder.relative_to(game): manifest for folder, manifest in manifests.items() if "package" in manifest}
    roots = PackageRoots(game)
    for path in game.rglob("*.rs"):
        relative = path.relative_to(game).as_posix()
        text = path.read_text(encoding="utf-8")
        for rule, offset, *rest in path_sites(mask(text), mask(text, strings=True)):
            if rule == "package-reach" and roots.outside(relative, package_for(Path(relative), packages), rest[0]):
                errors.append(f"{relative}:{line_of(text, offset)}: {rule}: {advice(RULES[rule])}")
    return errors


def line_of(text, offset):
    return text.count("\n", 0, max(offset, 0)) + 1
