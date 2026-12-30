"""The Rust declaration and the contributor entry point for each runtime owner."""
import re

import rust_imports
from shape_matchers import text_of

GAME = "crates/thrum-game/src/"
RENDER = "crates/thrum-render/src/"
GUIDE = ".agents/skills/thrum-engineering/SKILL.md"
ROUTES = {
    "Game::compile": GAME + "game/host/compile.rs",
    "GameDefinition": GAME + "game/definition.rs",
    "WorldRun": GAME + "run.rs",
    "RunSession": GAME + "game/session.rs",
    "Presentation": GAME + "presentation.rs",
    "LiveHost": GAME + "game/play/hosted/live.rs",
    "DeviceContext": RENDER + "capabilities/context.rs",
    "RenderWorld": RENDER + "runtime.rs",
    "RenderView": RENDER + "runtime.rs",
}
LINK = re.compile(r"\[([^\]\n]+)\]\(([^)#\n]+\.rs)\)")


def declarations(paths, sources):
    """Keep the few owner facts needed even on an unrelated edit.

    A cached dependency graph can answer without materialising syntax for
    these files. Reuse the parser stamp and each file's content digest.
    """
    cache = sources.root / "target/owner-declarations.json"
    version = rust_imports.parser_version()
    previous = rust_imports.read_cache(cache, version) if sources.caching else {}
    current = {}
    pending = []
    for path in paths:
        digest, _ = sources.get(path)
        entry = previous.get(path)
        if entry and entry[0] == digest:
            current[path] = entry
        else:
            pending.append(path)
    rust_imports.parse_files(pending, sources)
    for path in pending:
        current[path] = [sources.get(path)[0], sources.parsed[path][0]["declarations"]]
    if sources.caching and current != previous:
        rust_imports.write_cache(cache, version, current)
    return {path: facts for path, (_, facts) in current.items()}


def check(root, routes=ROUTES, *, sources=None):
    guide = root / GUIDE
    if not guide.is_file():
        return [f"{GUIDE}: missing the contributor entry point for the runtime owners"]
    errors, linked = [], set()
    sources = sources or rust_imports.Sources(root)
    paths = sorted({path for path in routes.values()
                    if path not in sources.test_only and (root / path).is_file()})
    try:
        by_path = declarations(paths, sources)
    except ValueError as error:
        return [str(error)]
    for number, line in enumerate(text_of(guide).splitlines(), 1):
        for label, destination in LINK.findall(line):
            name = label.strip("`")
            if name in routes:
                linked.add(name)
                if (guide.parent / destination).resolve() != (root / routes[name]).resolve():
                    errors.append(f"{GUIDE}:{number}: link {name} to its declaration in {routes[name]}")
    for name, path in routes.items():
        if name not in linked:
            errors.append(f"{GUIDE}: link {name} to its declaration in {path}")
        facts = by_path.get(path)
        if name == "Game::compile":
            if not facts or not {"Game::compile", "crate::Game::compile",
                                 "crate::game::Game::compile", "self::Game::compile"}.intersection(facts["methods"]):
                errors.append(f"{path}: missing Game::compile")
            continue
        if not facts or name not in facts["records"]:
            errors.append(f"{path}: missing the {name} owner declaration")
            continue
        for line in facts["records"][name]:
            errors.append(f"{path}:{line}: keep {name} fields private. "
                          "Expose the operation or the specific read needed by its caller.")
    return errors
