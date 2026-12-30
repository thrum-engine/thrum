"""The Rust declaration and the contributor entry point for each runtime owner."""
import re

from shape_matchers import end_brace, line_of, mask, production, text_of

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
VISIBLE = re.compile(r"\bpub\b(?!\s*\(\s*self\s*\))")


def declarations(code, name):
    """Owner records are named structs. Inspect only their own field lists."""
    start = re.compile(r"\bstruct\s+" + re.escape(name) + r"\b[^;{}]*\{")
    for record in start.finditer(code):
        yield record.end(), end_brace(code, record.end())


def check(root, routes=ROUTES):
    guide = root / GUIDE
    if not guide.is_file():
        return [f"{GUIDE}: missing the contributor entry point for the runtime owners"]
    errors, contents, linked = [], {}, set()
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
        if path not in contents:
            source = root / path
            code = mask(text_of(source), strings=True) if source.is_file() else ""
            skip, _, code = production(code)
            contents[path] = "" if skip else code
        code = contents[path]
        if name == "Game::compile":
            if not any(re.search(r"\bfn\s+compile\s*\(", code[m.end():end_brace(code, m.end())])
                       for m in re.finditer(r"\bimpl\s+Game\s*\{", code)):
                errors.append(f"{path}: missing Game::compile")
            continue
        records = list(declarations(code, name))
        if not records:
            errors.append(f"{path}: missing the {name} owner declaration")
        for start, end in records:
            for field in VISIBLE.finditer(code, start, end):
                errors.append(f"{path}:{line_of(code, field.start())}: keep {name} fields private. "
                              "Expose the operation or the specific read needed by its caller.")
    return errors
