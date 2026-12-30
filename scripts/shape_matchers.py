"""Repository shape checks. rust_imports resolves syntax and aliases for runtime owners.
The remaining text matchers mask comments and literals while preserving source locations.
"""
from bisect import bisect_left
from collections import defaultdict
from functools import lru_cache
import hashlib
import os
from pathlib import Path
import re
import tomllib

import rust_imports


RULES = {
    "module-direction": (1, "runtime-ownership", "assign new module roots a rank and pass shared values up from their owner"),
    "module-reexport": (1, "runtime-ownership", "name the items re-exported across this module boundary"),
    "module-cycle": (1, "runtime-ownership", "break the import cycle at the owner of the decision"),
    "engine-schema": (1, "runtime-ownership", "give every engine declaration one stable thrum_schema and keep its save layout"),
    "feature-forwarding": (1, "runtime-ownership", "implement every feature protocol method on FeatureTable, including defaults"),
    "exhaustive-owner": (1, "runtime-ownership", "name every field of a codec, host or capability record"),
    "live-authority": (1, "runtime-ownership", "pass a published value or BotTurn to this reader"),
    "simulation-import": (1, "runtime-ownership", "pass measured inputs to rules and use ordered collections"),
    "runtime-registry": (1, "runtime-ownership", "keep mutable state with the run, viewer or device that owns it"),
    "flat-shader": (1, "shader-source", "compile sprite and presentation programs through FlatShader"),
    "shader-sniff": (1, "runtime-ownership", "select shader modules from the scene's typed configuration"),
    "lint-suppression": (1, "runtime-ownership", "use a narrow expect with a reason"),
    "test-crate-edges": (1, "tests", "use support only in dev-dependencies and fixtures normally only in the proving ground"),
    "string-errors": (5, "errors", "return a boundary error enum implementing Display and Error"),
    "game-names": (1, "crossing-crate-boundaries", "keep game package names, crate names and control keys at the game boundary"),
    "package-reach": (1, "crossing-crate-boundaries", "use a public package API or registered shared fixture package"),
    "path-attribute": (1, "tests", "use the normal module tree (foo.rs and foo/)"),
    "library-env": (2, "configuration", "parse settings at the process edge and pass typed values to the library"),
    "layering": (1, "renderer-layering", "keep higher-layer dependencies within the existing count"),
    "device-request": (1, "device-setup", "use the shared capabilities device recipe and test-support gate"),
    "whole-file-gpu-gate": (1, "tests", "gate only the individual tests that need a GPU"),
    "history-names": (3, "names", "name the file, variable or Cargo target for what it does"),
    "script-caller": (2, "scripts-and-benches", "name the script from what runs it: ./dev or tools/xtask, a CI workflow, a suite, another script in use, or a tracked document outside docs/plans that says how to run it; or delete it with its last caller"),
    "bench-runner": (1, "scripts-and-benches", "name the bench from what runs it, such as `cargo bench --bench NAME` in a kept script, a ./dev command or a CI workflow; or delete the [[bench]] target in the landing that removed its last runner"),
    "test-readback": (1, "tests", "read back with thrum_test_support::readback::{buffer, texture}, or append a Readback to the encoder under test and wait on its submission"),
    "test-deadline": (1, "tests", "wait with thrum_test_support::wait::until, which fails the test at its deadline"),
    "shader-text-edit": (1, "shader-source", "make the variant a separate entry point or a generated constant prepended to the shader, not a .replace( of WGSL text"),
    "shader-record": (1, "shader-source", "use the canonical GPU record from thrum_render::abi"),
    "shader-brackets": (1, "shader-source", "put brackets round one of the two: Chrome refuses the shader, and naga, which every test uses, takes it"),
    "device-tests": (2, "logic-without-a-device", "list a test that needs a GPU in .config/device-tests.tsv with the command ./dev quick prints when it runs, and remove its line when the test moves or goes; a CPU test is listed nowhere"),
    "limit-exempt": (1, "the-smallest-world", "make the test fast, on the smallest world that shows its behaviour; no landing adds a test to the overrides of .config/nextest.toml that exempt it from the limit on one test, and an override that changes the limit names its tests one by one, as (binary_id(=<package>::<binary>) & test(=<test>))"),
    "test-flags": (1, "an-existing-test-binary", "write `test = false` under [lib] or [[bin]] when the target holds no unit test, `doctest = false` under [lib] when no doc comment holds an example, and take them out when it gets one"),
    "doc-example": (1, "a-doc-example", "write ```standalone_crate over an example that names `crate::`: rustdoc compiles a library's examples as one program, and an example that cannot join it makes it compile every one of them alone"),
    "display-wake": (1, "scripts-and-benches", "leave the display alone: a Chrome with no window needs none, and a run that tests a window takes its lease from scripts/background_launch.py, which wakes the display itself"),
    "test-binary": (4, "an-existing-test-binary", "declare the test file as a module of the package's one test program, `mod <file>;` in tests/it.rs, with `#[cfg(feature = \"<feature>\")]` above it if it needs a Cargo feature; each further target links the whole package again after every edit. A target that cannot share a program says why on the line above its [[test]], as `# Apart: <what a module of `it` could not have>`"),
}
SOURCE_SUFFIXES = {".rs", ".py", ".mjs", ".js", ".sh", ".ps1", ".swift", ".c", ".h", ".cpp", ".mm", ".ts",
                   ".tsx", ".jsx", ".kt", ".wgsl", ".metal", ".html", ".in"}
TEXT_EDIT = re.compile(r'\.\s*(?:replacen?|replace_range|insert_str)\s*\(')
# A body cut at a comment, marker or identifier is just as fragile as a replacement.
# Only inspect a named program here. Diagnostics may split a compiler's messages.
PROGRAM = r'\b(?:[a-zA-Z0-9_]*_)?(?:source|shader|wgsl|hook|program)\b'
PROGRAM_EDIT = re.compile(PROGRAM + r'\s*\.\s*(?:split(?:_once)?|r?find|matches|strip_(?:prefix|suffix))\s*\(')
PROGRAM_QUERY = re.compile(PROGRAM + r'\s*\.\s*contains\s*\(\s*(?:r#*)?"')
CODE = re.compile(r"(?i)(?:^|[^a-z0-9])(?:g[0-9]+[a-z]?|t2|a1|m[0-9]+[a-z]?)(?=$|[^a-z0-9])")
# Raw strings, quoted strings, chars (not lifetimes) and comments. Block comments nest, so only their
# start is matched here.
LEXEME = re.compile(r'r(#*)".*?"\1|"(?:[^"\\]|\\.)*"|\'(?:\\.[^\'\n]*|[^\'\\\n])\'|//[^\n]*|/\*', re.S)
NESTED = re.compile(r'/\*|\*/')


@lru_cache(maxsize=None)
def _read(path, changed, modified, inode, size):
    with open(path, encoding="utf-8") as file:
        return file.read()


def text_of(path):
    """A file's text, read once for as long as the file stays as it is: several rules read every source."""
    stat = os.stat(path)
    return _read(os.fspath(path), stat.st_ctime_ns, stat.st_mtime_ns, stat.st_ino, stat.st_size)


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


def test_file(relative):
    path = Path(relative)
    # `tests/<package>/` at the root is a package, whose own `tests/` holds its tests.
    parts = path.parts[2:] if path.parts[0] == "tests" and path.parts[1:2] != ("fixtures",) else path.parts
    return (bool({"tests", "benches"} & set(parts))
            or path.stem in {"test", "tests"} or path.stem.endswith("_tests"))


def without_test_modules(code, modules=None):
    if modules is None:
        modules = re.finditer(
            r'#\s*\[\s*cfg\s*\(\s*test\s*\)\s*\]\s*(?:#\[[^\]]*\]\s*)*(?:pub\s+)?mod\s+\w+\s*\{', code
        )
    chars = None
    for match in modules:
        if chars is None:
            chars = list(code)
        end, depth = match.end(), 1
        while end < len(code) and depth:
            depth += (code[end] == "{") - (code[end] == "}")
            end += 1
        chars[match.start():end] = ["\n" if c == "\n" else " " for c in code[match.start():end]]
    return "".join(chars) if chars is not None else code


def package_for(path, packages):
    # The nearest registered ancestor owns this path. Check just its
    # parents, including the root package of an external game.
    if path in packages:
        return path
    return next((parent for parent in path.parents if parent in packages), None)


def device_owner(relative, registry):
    # The host design registers the capabilities module, and the test kit its GPU gate. This
    # does not grant the rest of either engine crate permission to request devices.
    path = Path(relative)
    if relative == "crates/thrum-render/src/capabilities.rs" or path.is_relative_to("crates/thrum-render/src/capabilities"):
        return True
    return any(entry.get("test_role") == "support"
               and path.is_relative_to(Path(entry["manifest"]).parent / "src")
               for entry in registry.get("packages", {}).values())


def support_package(relative, registry):
    """True inside a registered test-support package: the kit holds the shapes its rules refuse elsewhere."""
    return any(entry.get("test_role") == "support"
               and Path(relative).is_relative_to(Path(entry["manifest"]).parent)
               for entry in registry.get("packages", {}).values())


MAP_CALL = re.compile(r'\.\s*(?:map_async|map_buffer_on_submit)\s*\(')
MAP_READ = re.compile(r'\bMapMode\s*::\s*Read\b')
DEADLINE_ASSERT = re.compile(r'\bassert\s*!\s*\(\s*(?:(?:::\s*)?std\s*::\s*time\s*::\s*)?Instant\s*::\s*now\s*\(\s*\)\s*<')


# Test readbacks that do a different job from the kit's, by file and enclosing function, each with its reason.
# Add one only for a site that is not a readback the kit could do; see docs/plans/GATE-TIME/DESIGN.md#the-kit.
TEST_READBACK_EXEMPT = {
    ("tests/mirror/tests/pool_gpu/retire.rs", "copy_buffer"):
        "the wasm view fixture's readback; it yields to a browser timer between polls, which a blocking wait cannot",
}
FUNCTION = re.compile(r'\bfn\s+(\w+)')


def enclosing_function(code, offset):
    """Name of the innermost function whose body holds `offset`, in masked code."""
    name = None
    for function in FUNCTION.finditer(code, 0, offset):
        body = code.find("{", function.end())
        if body < 0 or body > offset:
            continue
        end, depth = body + 1, 1
        while end < len(code) and depth:
            depth += (code[end] == "{") - (code[end] == "}")
            end += 1
        if end > offset:
            name = function.group(1)
    return name


def readback_sites(code, relative=""):
    """Offsets of a buffer mapped for reading: a map call whose arguments name `MapMode::Read`, outside the
    sites `TEST_READBACK_EXEMPT` names."""
    for match in MAP_CALL.finditer(code):
        if (relative, enclosing_function(code, match.start())) in TEST_READBACK_EXEMPT:
            continue
        end, depth = match.end(), 1
        while end < len(code) and depth:
            depth += (code[end] == "(") - (code[end] == ")")
            end += 1
        if MAP_READ.search(code, match.end(), end):
            yield match.start()


def public_function_headers(code):
    modifiers = r'(?:(?:async|unsafe|const|extern)\s+)*'
    function = r'\b' + modifiers + r'fn\s+\w+'
    yield from re.finditer(r'\bpub\s+' + modifiers + r'fn\s+\w+', code)
    # Trait methods inherit the visibility of their public trait. Scan only
    # top-level headers so local helpers in a default body stay private.
    for trait in re.finditer(r'\bpub\s+(?:(?:unsafe|auto)\s+)*trait\s+\w+[^{};]*\{', code):
        depth = 1
        for token in re.compile(r'[{}]|' + function).finditer(code, trait.end()):
            if token[0] == "{":
                depth += 1
            elif token[0] == "}":
                depth -= 1
                if depth == 0:
                    break
            elif depth == 1:
                yield token


def public_returns(code):
    """Find the return arrow outside a public function's parameters/generics.

    Semicolons in arrays and braces in const generics are part of the type,
    while a body or declaration without a return arrow ends the search.
    """
    for function in public_function_headers(code):
        angle = paren = bracket = brace = 0
        index = function.end()
        while index < len(code):
            char = code[index]
            top = angle == paren == bracket == brace == 0
            if top and char == "w" and re.match(r'where\b', code[index:]):
                break
            if code[index:index + 2] == "->":
                if top:
                    yield function.start(), code[index + 2:].lstrip()
                    break
                index += 2
                continue
            if top and char in "{;":
                break
            if not brace:
                angle += (char == "<") - (char == ">")
            paren += (char == "(") - (char == ")")
            bracket += (char == "[") - (char == "]")
            brace += (char == "{") - (char == "}")
            index += 1


def path_attributes(comments, code):
    """Yield real Rust path attributes and their literal targets."""
    literal = r'(?:r(\#*)"(.*?)"\1|"((?:\\.|[^"\\])*)")'
    for match in re.finditer(r'#\s*\[\s*path\s*=\s*' + literal + r'\s*\]', comments, re.S):
        if code[match.start()] == "#":
            yield match.start(), match.group(2) if match.group(2) is not None else match.group(3)


TEST_DECLARATION = re.compile(r'#\s*\[\s*(?:\w+\s*::\s*)*test\s*\]|\bmacos_gpu_test\s*!')
PLATFORM = re.compile(r'\b(?:target_os\s*=|target_family\s*=|target_vendor\s*=|(?:unix|windows)\b)')
# A platform shell's own tests may share its condition when the comment directly
# above the declaration says why, e.g. `// platform-only tests: drive the AppKit shell`.
PLATFORM_ONLY = re.compile(r'//[ \t]*platform-only tests:[ \t]*\S[^\n]*\n\s*$')


def alternatives(cfg, operator="any"):
    """Top-level arguments of the named cfg operator, or the whole condition."""
    outer = re.fullmatch(rf'\s*{operator}\s*\((.*)\)\s*', cfg, re.S)
    if not outer:
        return [cfg.strip()]
    parts, depth, start = [], 0, 0
    for index, char in enumerate(outer[1]):
        depth += (char == "(") - (char == ")")
        if char == "," and depth == 0:
            parts.append(outer[1][start:index].strip())
            start = index + 1
    return parts + [outer[1][start:].strip()]


def platform_condition(cfg):
    """True when `cfg(...)` removes the item on some OS even in a test build."""
    # A `test` alternative with no OS term, such as `all(test, not(target_arch = "wasm32"))`,
    # keeps the module in every operating system's test harness.
    if any(re.search(r'(?<![\w"])test(?![\w"])', part) and not PLATFORM.search(part) for part in alternatives(cfg)):
        return False
    return bool(PLATFORM.search(cfg))


DECLARED_MODULE = re.compile(r'\bmod\s+(\w+)\s*;')


def child_dir(path):
    return path.parent if path.stem in {"lib", "main", "mod"} else path.with_suffix("")


def module_files(path, name):
    """Files of `mod name;` declared in `path`, then their declared children."""
    found, pending = {}, []
    # Crate roots under tests/, benches/ and src/bin/ resolve beside themselves; look there second,
    # so a module isn't taken for its parent's namesake.
    for base in dict.fromkeys((child_dir(path), path.parent)):
        pending = [child for child in (base / f"{name}.rs", base / name / "mod.rs") if child.is_file()]
        if pending:
            break
    while pending:
        child = pending.pop()
        if child in found:
            continue
        found[child] = mask(text_of(child), strings=True)
        for declared in DECLARED_MODULE.finditer(found[child]):
            base = child_dir(child)
            pending += [c for c in (base / f"{declared[1]}.rs", base / declared[1] / "mod.rs") if c.is_file()]
    return found


RENDER_SOURCE = "crates/thrum-render/src/"
MODULE_ATTRIBUTES = re.compile(
    r'(?P<attrs>(?:\#\s*\[[^\]]*\]\s*)+)(?:pub(?:\s*\([^)]*\))?\s+)?'
    r'mod\s+(?P<name>\w+)\s*(?P<end>[;{])'
)
CFG = r'\[\s*cfg\s*\(([^\]]*)\)\s*\]'


def requires_test(cfg):
    """Recognize conditions that require a positive test term."""
    cfg = cfg.strip()
    if cfg == "test":
        return True
    if re.match(r"all\s*\(", cfg):
        return any(requires_test(part) for part in alternatives(cfg, "all"))
    if re.match(r"any\s*\(", cfg):
        return all(requires_test(part) for part in alternatives(cfg) if part)
    return False


def production(code):
    """Recognize test-only files, inline modules and out-of-line children using the same cfg semantics."""
    header = re.match(r'(?:\s*#\s*!\s*\[[^\]]*\])+', code)
    skip = bool(header and any(requires_test(cfg) for cfg in re.findall(CFG, header[0])))
    if "cfg" not in code:
        return skip, [], code
    modules = [m for m in MODULE_ATTRIBUTES.finditer(code) if any(requires_test(c) for c in re.findall(CFG, m["attrs"]))]
    if not modules:
        return skip, [], code
    stripped = without_test_modules(code, (m for m in modules if m["end"] == "{"))
    children = [m["name"] for m in modules if m["end"] == ";" and stripped[m.start():m.end()].strip()]
    return skip, children, stripped


def architecture_sites(root, paths, only, test_only=None, sources=None):
    yield from rust_imports.scan(root, paths, only, test_only, sources)


BRACES = re.compile(r"[{}]")
CONTAINS_FN = re.compile(r'\.\s*contains\s*\(\s*(?:r#*)?"\s*fn\s+')
# Crate source and build scripts, including inline tests. SDK templates
# and standalone harnesses have their own lint policies.
LINT_SOURCE = re.compile(r"crates/[^/]+/(?:src/|build\.rs$)")
ATTRIBUTE = re.compile(r"#\s*!?\s*\[\s*(?=(?:r#)?(?:cfg_attr|allow|expect)\b)")
LINT_KIND = re.compile(r"\s*(?:r#)?(cfg_attr|allow|expect)\s*\(")
REASON = re.compile(r'\s*(?:r#)?reason\s*=\s*(?:r#*)?"(.*)"#*\s*', re.S)
PUNCTUATION = re.compile(r"[][(){},]")


def attribute_parts(code, start):
    """Argument spans after '('. Comments and strings have been blanked in code."""
    depth = 0
    for hit in PUNCTUATION.finditer(code, start):
        char = hit[0]
        if char in "([{":
            depth += 1
        elif depth and char in ")]}":
            depth -= 1
        elif not depth:
            yield start, hit.start()
            if char != ",":
                return
            start = hit.end()


def lint_controls(code, comments, start):
    """Every control in a cfg_attr is separate. A reason belongs to one expect."""
    site = LINT_KIND.match(code, start)
    if not site:
        return
    parts = attribute_parts(code, site.end())
    if site[1] == "cfg_attr":
        next(parts, None)  # predicate
        for first, _ in parts:
            yield from lint_controls(code, comments, first)
        return
    if site[1] == "expect":
        for first, stop in parts:
            reason = REASON.fullmatch(comments, first, stop)
            if reason and reason[1].strip():
                return
    yield "lint-suppression", site.start(1)


def lint_sites(code, comments):
    if "allow" in code or "expect" in code:
        for site in ATTRIBUTE.finditer(code):
            yield from lint_controls(code, comments, site.end())


def end_brace(code, start):
    depth = 1
    for brace in BRACES.finditer(code, start):
        depth += 1 if brace[0] == "{" else -1
        if not depth:
            return brace.end()
    return len(code)


def feature_forwarding(root, only, known, sources, test_only):
    """Match protocols and their table in the renderer's production modules."""
    def source(path):
        return path.startswith(RENDER_SOURCE) and path.endswith(".rs")

    # Losing a forwarder to a deletion or a new test gate matters to the live protocol.
    if only is not None and not any(map(source, only)):
        return

    trait = re.compile(r"\btrait\s+(RenderFeature|Feature\w+)\b[^{;]*\{")
    member = re.compile(r"\bimpl\s+(?:[\w:]+::)?(RenderFeature|Feature\w+)\s+for\s+(?:[\w:]+::)?FeatureTable\s*\{")
    erased = re.compile(r"\bimpl\s*<\s*F\s*:\s*RenderFeature\s*>\s*(FeatureViews)\s+for\s+F\s*\{")
    declared, provided = {}, set()
    roles, bodies = set(), {}

    def methods(code, group):
        end = end_brace(code, group.end())
        # A helper inside a default method cannot stand in for a protocol hook.
        depth = 0
        for part in re.finditer(r"[{}]|\bfn\s+(\w+)\b", code[group.end():end]):
            if part[1] and not depth:
                yield (group[1], part[1]), line_of(code, group.end() + part.start())
            elif not part[1]:
                depth += 1 if part[0] == "{" else -1

    for path in filter(source, known):
        if path in test_only:
            continue
        text = sources.text(path)
        if "Feature" not in text or not ("trait" in text or "FeatureTable" in text or "FeatureViews" in text):
            continue
        skip, _, code = production(mask(text, strings=True))
        if skip:
            continue
        for group in trait.finditer(code):
            roles.add(group[1])
            for key, line in methods(code, group):
                declared[key] = path, line
        # The erased protocol is implemented once on every typed feature.
        for pattern in (member, erased):
            for group in pattern.finditer(code):
                bodies[group[1]] = path, line_of(code, group.start())
                provided.update(key for key, _ in methods(code, group))

    for key, site in declared.items():
        if key not in provided:
            yield site
    # An implementation without a visible protocol can mean that the guard
    # lost a declaration during a move. Report the surviving implementation.
    for role, site in bodies.items():
        if role not in roles:
            yield site


def below_test_module(root, relative):
    """Only invoked for a potential finding. Follow module declarations up to the crate root."""
    path = Path(relative)
    child = path.parent if path.name == "mod.rs" else path.with_suffix("")
    while child.parent.name != "src" and "src" in child.parent.parts:
        for parent in (child.parent.with_suffix(".rs"), child.parent / "mod.rs"):
            if (root / parent).is_file():
                skip, children, _ = production(mask(text_of(root / parent), strings=True))
                if skip or child.name in children:
                    return True
        child = child.parent
    if child.parent.name == "src":
        for name in ("lib.rs", "main.rs"):
            parent = root / child.parent / name
            if parent.is_file() and child.name in production(mask(text_of(parent), strings=True))[1]:
                return True
    return False


def owner_rules(relative, code, comments, test_only):
    if not rust_imports.RUNTIME.match(relative):
        return
    if "Shader" not in code and "contains" not in code:
        return
    skip, _, code = production(code)
    if skip:
        return
    if not test_only and relative.startswith(RENDER_SOURCE) and re.match(
            r"(?:sprite(?:/|\.rs$)|present\.rs$|synthetic/readback/copy_timing\.rs$)",
            relative.removeprefix(RENDER_SOURCE)):
        # Ban direct names, qualified calls and grouped imports including renames.
        for item in re.finditer(r"\bShader\b", code):
            yield "flat-shader", item.start()
    if not test_only and "contains" in code:
        seen = set()
        for pattern in (CONTAINS_FN, PROGRAM_QUERY):
            for hit in pattern.finditer(comments):
                at = comments.index(".", hit.start(), hit.end())
                if code[at] != "." or at in seen:
                    continue
                # A non-shader 'source' may be an input binding or a file name.
                if (pattern is PROGRAM_QUERY and hit[0].startswith("source.")
                        and "wgsl" not in comments.lower() and not re.match(r'[^"\n]*[(:@]', comments[hit.end():])):
                    continue
                seen.add(at)
                yield "shader-sniff", at


def has_tests(files):
    return any(TEST_DECLARATION.search(code) for code in files.values())


def os_test_module_sites(relative, code, text):
    """Find OS conditions that remove tests: on a test module, or on any module or file holding tests."""
    if "cfg" not in code or not any(word in code for word in PLATFORM_WORDS) or not PLATFORM.search(code):
        return
    test_only = re.compile(r'^\s*(?:test\s*$|all\s*\([^\]]*\btest\b)')
    for match in MODULE_ATTRIBUTES.finditer(code):
        conditions = list(re.finditer(r'\#\s*\[\s*cfg\s*\(([^\]]*)\)\s*\]', match["attrs"]))
        platform = [condition for condition in conditions if platform_condition(condition[1])]
        if not platform:
            continue
        site = match.start() + platform[0].start()
        name = match["name"]
        if any(test_only.search(attribute[1]) for attribute in conditions) or name in {"test", "tests"}:
            yield "whole-file-gpu-gate", site
            continue
        if PLATFORM_ONLY.search(text, 0, match.start()):
            continue
        if match["end"] == "{":
            end, depth = match.end(), 1
            while end < len(code) and depth:
                depth += (code[end] == "{") - (code[end] == "}")
                end += 1
            if TEST_DECLARATION.search(code, match.end(), end):
                yield "whole-file-gpu-gate", site
        else:
            yield "check-children", site, name
    # A file-level condition hides the file's tests and its child modules'.
    if not test_file(relative):
        for match in re.finditer(r'#!\s*\[\s*cfg\s*\(([^\]]*)\)\s*\]', code):
            if platform_condition(match[1]) and not PLATFORM_ONLY.search(text, 0, match.start()):
                if TEST_DECLARATION.search(code):
                    yield "whole-file-gpu-gate", match.start()
                else:
                    yield "check-children", match.start(), *DECLARED_MODULE.findall(code)


INCLUDE = re.compile(r'\binclude(?:_str|_bytes)?\s*!\s*\(\s*(?:r(\#*)"(.*?)"\1|"((?:\\.|[^"\\])*)")', re.S)
ENV_READ = re.compile(r'\bstd\s*::\s*env\s*::\s*(?:var|var_os|vars)\b')
# These begin with a plain word where they can, or are asked only of a text that holds one: Python finds a
# word in the whole of the Rust ten times sooner than a pattern that begins with a choice or a `\b`.
STRING_ARGUMENT = re.compile(r'String\s*,?\s*>')
PLATFORM_WORDS = ("target_os", "target_family", "target_vendor", "unix", "windows")
DEVICE_REQUEST = re.compile(r'(?:\.|::)\s*(?:request_adapter|request_device)\s*\(')


SHADER_RECORDS = {
    "ViewRecord": "records/view.wgsl", "ViewAuxRecord": "records/view_aux.wgsl",
    "InstanceRecord": "records/instance.wgsl", "MaterialRecord": "records/material.wgsl",
    "EnvironmentLight": "environment_light.wgsl", "WeatherFrame": "environment_light.wgsl",
    "Falling": "rain/falling.wgsl",
}
SHARED_STRUCT = re.compile(r"\bstruct\s+(" + "|".join(SHADER_RECORDS) + r")\s*\{")


def shader_redeclarations(relative, source, code=None, test_only=None):
    """Cover inline WGSL too. A host type with the same name is a separate declaration."""
    if "struct" not in source or not any(name in source for name in SHADER_RECORDS):
        return
    is_test = test_file(relative) if test_only is None else test_only
    if is_test:
        return
    for hit in SHARED_STRUCT.finditer(source):
        if code is not None and code[hit.start()] == "s":
            continue
        if relative != "crates/thrum-render/src/" + SHADER_RECORDS[hit[1]]:
            yield hit.start()


class TextSites:
    """File-local facts for full scans. Recheck owners, module links and include targets every time."""

    def __init__(self, root):
        self.cache = root / "target/source-shapes.json"
        self.version = hashlib.sha256(Path(__file__).read_bytes() + Path(rust_imports.__file__).read_bytes()).hexdigest()
        self.previous = rust_imports.read_cache(self.cache, self.version)
        self.current = {}
        self.changed = False

    def facts(self, relative, text, is_test):
        digest = hashlib.sha256(text.encode()).hexdigest()
        entry = self.previous.get(relative)
        if not entry or entry[0] != digest or entry[1] != is_test:
            entry = [digest, is_test, list(local_sites(relative, text, is_test))]
            self.changed = True
        self.current[relative] = entry
        return entry[2]

    def save(self):
        if self.cache.parent.is_dir() and (self.changed or self.previous.keys() != self.current.keys()):
            rust_imports.write_cache(self.cache, self.version, self.current)


def history_names(content):
    for match in re.finditer(r'["\x27]([A-Z][A-Z0-9_]*)["\x27]', content):
        if "_" in match.group(1) and CODE.search(match.group(1)):
            yield "history-names", match.start()


def local_sites(relative, text, is_test):
    """Syntactic candidates only, with no reads of manifests, other sources or the filesystem."""
    comments = mask(text)
    if relative.endswith(".wgsl"):
        yield from history_names(text)
        for offset in shader_redeclarations(relative, comments):
            yield "shader-record", offset
        for offset in mixed_shader_operators(text):
            yield "shader-brackets", offset
        return
    code = mask(text, strings=True)
    yield from history_names(comments)
    yield from owner_rules(relative, code, comments, is_test)
    if LINT_SOURCE.match(relative):
        yield from lint_sites(code, comments)
    for offset in shader_redeclarations(relative, comments, code, is_test):
        yield "shader-record", offset
    # Reading every signature is slow, and few files name the type at all.
    if relative.startswith(("crates/", "examples/", "tests/")) \
            and not relative.startswith("crates/thrum-cli/") and "String" in code and STRING_ARGUMENT.search(code):
        for offset, returned in public_returns(code):
            result = re.match(r'(?:::)?\s*(?:(?:std|core)\s*::\s*result\s*::\s*)?Result\s*<', returned)
            if not result:
                continue
            tail = returned[result.end():]
            depth, parens, brackets, braces, comma = 1, 0, 0, 0, None
            for index, char in enumerate(tail):
                if not braces:
                    depth += (char == "<") - (char == ">" and (index == 0 or tail[index - 1] != "-"))
                parens += (char == "(") - (char == ")")
                brackets += (char == "[") - (char == "]")
                braces += (char == "{") - (char == "}")
                if char == "," and depth == 1 and parens == brackets == braces == 0 and comma is None:
                    comma = index
                if depth == 0:
                    error = tail[comma + 1:index] if comma is not None else ""
                    if re.fullmatch(r'\s*(?:::)?\s*(?:(?:std|alloc)\s*::\s*string\s*::\s*)?String\s*,?\s*', error):
                        yield "string-errors", offset
                    break
    if "path" in code:
        for offset, target in path_attributes(comments, code):
            yield "path-attribute", offset
            yield "package-reach", offset, target
    for match in INCLUDE.finditer(comments) if "include" in code else ():
        if code[match.start():match.start() + 7] == "include":
            target = match.group(2) if match.group(2) is not None else match.group(3)
            yield "package-reach", match.start(), target
    if not is_test and "env" in code and ENV_READ.search(code):
        for match in ENV_READ.finditer(without_test_modules(code)):
            yield "library-env", match.start()
    if "request_" in code:
        for match in DEVICE_REQUEST.finditer(code):
            yield "device-request", match.start()
    if test_file(relative):
        for match in re.finditer(r'\binclude\s*!\s*[(\[{]', code) if "include" in code else ():
            yield "path-attribute", match.start()
        for match in re.finditer(r'#!\s*\[\s*cfg\s*\([^\]]*\b(?:target_(?:os|family)\s*=|(?:unix|windows)\b)', code):
            yield "whole-file-gpu-gate", match.start()
        for offset in readback_sites(code, relative):
            yield "test-readback", offset
        for match in DEADLINE_ASSERT.finditer(code) if "Instant" in code else ():
            yield "test-deadline", match.start()
    yield from os_test_module_sites(relative, code, text)
    if "```" in text and not test_file(relative):
        for offset in examples_apart(text):
            yield "doc-example", offset
    # Coarse on purpose: any text edit in a non-test file that mentions WGSL anywhere.
    if not is_test and "wgsl" in text.lower():
        for pattern in (TEXT_EDIT, PROGRAM_EDIT):
            if pattern.search(code):
                for match in pattern.finditer(without_test_modules(code)):
                    yield "shader-text-edit", match.start()


def rust_sites(root, relative, text, package, manifest, registry, test_only=None, cache=None):
    """Resolve the current package, registry and other files for each syntactic candidate."""
    is_test = test_file(relative) if test_only is None else test_only
    facts = cache.facts(relative, text, is_test) if cache else local_sites(relative, text, is_test)
    for rule, offset, *rest in facts:
        if rule == "check-children":
            if any(has_tests(module_files(root / relative, name)) for name in rest):
                yield "whole-file-gpu-gate", offset
            continue
        if rule == "package-reach":
            if not package or (root / Path(relative).parent / rest[0]).resolve().is_relative_to((root / package).resolve()):
                continue
        elif rule == "library-env":
            if not manifest or ("lib" not in manifest and not (root / package / "src/lib.rs").exists()):
                continue
            name = manifest.get("package", {}).get("name")
            if registry.get("packages", {}).get(name, {}).get("test_role") == "support":
                continue
            local = Path(relative).relative_to(package).as_posix()
            if Path(relative).name == "build.rs" or local == "src/main.rs" or local.startswith("src/bin/"):
                continue
        elif rule == "device-request" and device_owner(relative, registry):
            continue
        elif rule in {"test-readback", "test-deadline"} and support_package(relative, registry):
            continue
        elif rule == "shader-text-edit" and test_only is None and below_test_module(root, relative):
            continue
        yield rule, offset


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


TOKEN = re.compile(r'[A-Za-z0-9_.\-]+')
IMPORT = re.compile(r'(?m)^[ \t]*(?:from[ \t]+\.*([\w.]+)[ \t]+import|import[ \t]+([\w., \t]+))'
                    r'|import_module\(\s*["\x27]([\w.]+)')


def named_scripts(text, ending, filenames, modules):
    """Look up only lines with a possible script suffix and modules from Python imports."""
    end = 0
    for match in ending.finditer(text):
        if match.start() < end:
            continue
        start = text.rfind("\n", 0, match.start()) + 1
        end = text.find("\n", match.end())
        if end == -1:
            end = len(text)
        for word in TOKEN.findall(text, start, end):
            yield from filenames.get(word.rstrip("."), ())
    if "import" in text:
        for match in IMPORT.finditer(text):
            for group in match.groups():
                if group:
                    for part in re.split(r'[,\s]+', group):
                        if part:
                            yield from modules.get(part.partition(".")[0], ())
                            yield from modules.get(part.rpartition(".")[2], ())


def caller_document(relative):
    """A tracked document a reader acts on: outside the plans folder."""
    return relative.endswith(".md") and not relative.startswith(("docs/plans/", "scripts/"))


def runner_file(relative):
    return (relative == "dev" or relative.startswith(("tools/xtask/", ".github/workflows/"))
            or caller_document(relative))


def read(root, relative):
    try:
        return text_of(root / relative)
    except UnicodeDecodeError:
        return (root / relative).read_text(errors="ignore")
    except OSError:
        return ""


def game_names(root, registry, manifests):
    """A search for the names in the registered game's or proving ground's manifest and its literal control
    declarations, or None without a game."""
    boundary = registry.get("boundaries", {})
    folder = Path(boundary.get("game_manifest", "")).parent
    manifest = manifests.get(folder, {})
    package = manifest.get("package", {}).get("name", boundary.get("external_game"))
    if not package:
        proving = boundary.get("proving_ground")
        entry = registry.get("packages", {}).get(proving, {}) if proving else {}
        if entry.get("manifest"):
            folder = Path(entry["manifest"]).parent
            manifest = manifests.get(folder, {})
            package = manifest.get("package", {}).get("name", proving)
    if not package:
        return None
    names = {package, manifest.get("lib", {}).get("name", package.replace("-", "_"))}
    controls = mask(read(root, folder / "src/controls.rs"))
    keys = set(re.findall(r'\.\s*(?:slider|toggle|readout|text|table)\s*\(\s*"([\w.]+)"', controls))
    def either(names):
        return "|".join(re.escape(name) for name in sorted(names, key=lambda name: (-len(name), name)))
    # A control's key is a string. The same words in code can be a field, such as a camera's `camera.pitch`.
    quoted = rf'|(?<=["\x27`])(?:{either(keys)})(?=["\x27`])' if keys else ""
    pattern = re.compile(rf"(?<![\w-])(?:{either(names)})(?![\w-]){quoted}")
    # Searching for the plain words first passes over the files that hold none of them.
    words = sorted(names | keys)
    return lambda text: pattern.finditer(text) if any(word in text for word in words) else iter(())


def uncalled_scripts(root, paths):
    """Files under scripts/ that nothing names, as the rule `script-caller` defines it.

    A name is a file name spelled out as a whole token, or a Python module imported. Callers: ./dev,
    tools/xtask, CI workflows, Rust source, tracked documents outside the plans folder, each suite
    directly under scripts/ (`./dev check` runs them all), and a script that is itself named. A suite
    `test_X` with a script `X` beside it does not keep that script, and is counted with it.
    """
    scripts = {p: Path(p) for p in paths if p.startswith("scripts/") and not p.endswith(".md")}
    if not scripts:
        return []
    filenames, modules, siblings = defaultdict(list), defaultdict(list), {}
    for script, path in scripts.items():
        filenames[path.name].append(script)
        if path.suffix == ".py":
            modules[path.stem].append(script)
        siblings.setdefault((path.parent, path.stem), script)
    suites, lone = defaultdict(list), set()
    for script, path in scripts.items():
        if path.stem.startswith("test_"):
            target = siblings.get((path.parent, path.stem[5:]))
            if target:
                suites[target].append(script)
            else:
                lone.add(script)
    endings = "|".join(sorted({re.escape(path.suffix or path.name) for path in scripts.values()}))
    ending = re.compile(rf"(?:{endings})(?![A-Za-z0-9_-])")
    live = {s for s in lone if scripts[s].parent == Path("scripts")}
    for path in paths:
        if not path.startswith("scripts/") and (runner_file(path) or path.endswith(".rs")):
            live.update(named_scripts(read(root, path), ending, filenames, modules))
    # A caller or suite can make another script reachable. Visit each once.
    pending = list(live)
    while pending:
        script = pending.pop()
        calls = set(named_scripts(read(root, script), ending, filenames, modules))
        calls.update(suites.get(script, ()))
        pending.extend(calls - live)
        live.update(calls)
    return sorted(scripts.keys() - live - lone)


BENCH_WORD = re.compile(r'(?i)(?<![\w])bench(?:es)?(?![\w])')


def bench_names_in(text):
    """Names a runner gives benches: a compound token such as `valley_culling` anywhere; a plain word such
    as `frame` only on a line that says bench or the two lines after it, since plain words are everywhere."""
    lines = text.splitlines()
    names = {m.group(1) for m in re.finditer(r'benches/([\w-]+)\.rs', text)}
    names |= {token for token in (t.rstrip(".") for t in set(TOKEN.findall(text))) if re.search(r'[\w][_-][\w]', token)}
    for index, line in enumerate(lines):
        if BENCH_WORD.search(line):
            for near in lines[index:index + 3]:
                names |= {token.rstrip(".") for token in TOKEN.findall(near)}
    return names


def unrun_benches(root, paths, manifests):
    """[[bench]] targets that no script, ./dev command, CI workflow or document names.

    Yields (manifest path, line) for each, as the rule `bench-runner` defines it.
    """
    wanted = {bench.get("name") for manifest in manifests.values() for bench in manifest.get("bench", [])} - {None, ""}
    for relative in paths:
        if not wanted:
            break
        if relative.startswith("scripts/") or runner_file(relative):
            text = read(root, relative)
            if any(name in text for name in wanted):
                wanted.difference_update(bench_names_in(text))
    for folder, manifest in sorted(manifests.items()):
        relative = (folder / "Cargo.toml").as_posix()
        text = read(root, relative)
        for bench in manifest.get("bench", []):
            name = bench.get("name", "")
            if name in wanted:
                match = re.search(r'(?m)^\s*name\s*=\s*["\x27]' + re.escape(name) + r'["\x27]', text)
                yield relative, (text.count("\n", 0, match.start()) + 1 if match else 1)


NEXTEST = ".config/nextest.toml"
LONG_TESTS = ".config/long-tests.txt"
# The longest one test may run in `./dev check`, which runs a stopped one once more, alone.
TEST_LIMIT_SECONDS = 30
EXEMPT_TERM = re.compile(r'\(\s*binary_id\(=([\w-]+)::([\w-]+)\)\s*&\s*test\(=(\w+(?:::\w+)*)\)\s*\)')
EXEMPT_FILTER = re.compile(r'\s*' + EXEMPT_TERM.pattern + r'(?:\s*\|\s*' + EXEMPT_TERM.pattern + r')*\s*')
DURATION = re.compile(r'(\d+(?:\.\d+)?)\s*(ms|s|m|h)')


SHADER_COMMENT = re.compile(r"//[^\n]*|/\*.*?\*/", re.S)
SHADER_GROUP = re.compile(r"\([^()\[\]]*\)|\[[^()\[\]]*\]")
# What looks like an operator and is none: a type's parameters, the arrow of a function, an exponent.
SHADER_TYPE = re.compile(r"\b(?:vec[234]|mat[234]x[234]|array|atomic|ptr|var|bitcast|binding_array|texture_\w+)\s*<[^<>;(){}]*>")
SHADER_NO_OPERATOR = re.compile(r"->|(?<![\w.])(?:\d+\.?\d*|\.\d+)[eE][+-]\d+")
SHADER_END = re.compile(r"<<=|>>=|[-+*/%&|^]=|(?<![=!<>])=(?!=)|[,;{}:]|\breturn\b")
SHADER_MIX = re.compile(r"<<|>>|[&|^]")
SHADER_LOGIC = re.compile(r"&&|\|\|")
SHADER_RELATION = re.compile(r"[=!<>]=|(?<!<)<(?!<)|(?<!>)>(?!>)")
# A sign with nothing before it belongs to what follows.
SHADER_OPERATOR = re.compile(r"(?<=[\w)\]])\s*(<<|>>|[&|^*/%+-])")


def mixed_shader_operators(text):
    """The places in WGSL where a shift, `&`, `|` or `^` stands beside another operator with no brackets
    round either, or `&&` beside `||`, which the language forbids. Of the comparisons only a shift may stand
    beside one."""
    if not SHADER_MIX.search(text):
        return []

    def blank(match):
        value = match[0]
        return re.sub(r"[^\n]", "_", value) if "\n" in value else "_" * len(value)

    kind = {"<<": "shift", ">>": "shift", "&": "&", "|": "|", "^": "^"}

    def mixed(part, start):
        if not SHADER_MIX.search(part):
            return
        at = 0
        for piece in SHADER_END.split(part):
            at = part.index(piece, at)
            if not SHADER_MIX.search(piece):
                at += len(piece)
                continue
            sides = [[{kind.get(operator, "+") for operator in SHADER_OPERATOR.findall(side)}
                      for side in SHADER_RELATION.split(term)] for term in SHADER_LOGIC.split(piece)]
            if len(set(SHADER_LOGIC.findall(piece))) > 1 or any(
                    len(side) > 1 or len(term) > 1 and side & {"&", "|", "^"} for term in sides for side in term):
                yield start + at + len(piece) - len(piece.lstrip())
            at += len(piece)

    text = SHADER_COMMENT.sub(lambda match: re.sub(r"[^\n]", " ", match[0]), text)
    text = SHADER_NO_OPERATOR.sub(blank, text)
    while SHADER_TYPE.search(text):
        text = SHADER_TYPE.sub(blank, text)
    found = []

    def inspect(group):
        found.extend(mixed(group[0][1:-1], group.start() + 1))
        return blank(group)

    # Replace every innermost group in one pass. Blanks keep parent offsets stable.
    while True:
        text, count = SHADER_GROUP.subn(inspect, text)
        if not count:
            break
    return sorted(found + list(mixed(text, 0)))


def line_of(text, offset):
    return text.count("\n", 0, max(offset, 0)) + 1


def seconds(duration):
    """A cargo-nextest duration such as `10s` or `1m 30s`, in seconds; None if it reads otherwise."""
    if not isinstance(duration, str) or not re.fullmatch(r'(?:\s*' + DURATION.pattern + r')+\s*', duration):
        return None
    scale = {"ms": 0.001, "s": 1, "m": 60, "h": 3600}
    return sum(float(value) * scale[unit] for value, unit in DURATION.findall(duration))


def default_limit_line(text):
    """The line of the default profile's `slow-timeout`, as a key or a sub-table, else of the profile's header."""
    table = re.search(r'(?m)^[ \t]*\[\s*profile\.default\.slow-timeout\s*\]', text)
    if table:
        return line_of(text, table.start())
    header = re.search(r'(?m)^[ \t]*\[\s*profile\.default\s*\][ \t]*$', text)
    if not header:
        return 1
    following = re.search(r'(?m)^[ \t]*\[', text[header.end():])
    body = text[header.end():header.end() + following.start()] if following else text[header.end():]
    key = re.search(r'(?m)^[ \t]*slow-timeout\s*=', body)
    return line_of(text, header.end() + key.start()) if key else line_of(text, header.start())


def limit_exempt(root, paths):
    """The tests exempt from the limit on one test, and the overrides that cannot be counted.

    Returns ([(path, line)] for each test an override names, [(path, line, why)] refused outright).
    An override that changes the limit is one with a `slow-timeout`; it names its tests one by one, exactly.
    """
    if NEXTEST not in paths:
        return [], []
    text = read(root, NEXTEST)
    try:
        config = tomllib.loads(text)
    except tomllib.TOMLDecodeError as error:
        return [], [(NEXTEST, 1, f"cannot read the runner's configuration: {error}")]
    profile = config.get("profile", {}).get("default", {})
    sites, refused = [], []
    # A missing default is cargo-nextest's own, a 60 s period that stops no test, so it is refused too.
    timeout = profile.get("slow-timeout")
    if isinstance(timeout, str):
        timeout = {"period": timeout}
    period = seconds(timeout.get("period")) if isinstance(timeout, dict) else None
    after = timeout.get("terminate-after") if isinstance(timeout, dict) else None
    if period is None or not isinstance(after, int) or period * after > TEST_LIMIT_SECONDS:
        refused.append((NEXTEST, default_limit_line(text), f"the default limit on one test is missing, later than "
                        f"the test tiers' {TEST_LIMIT_SECONDS} s, or never stops a test: give [profile.default] a "
                        f"slow-timeout whose period times terminate-after is {TEST_LIMIT_SECONDS} s or less"))
    # The n-th table header in the text is the n-th override, so each site has its own line.
    headers = [match.start() for match in re.finditer(r'(?m)^[ \t]*\[\[\s*profile\.default\.overrides\s*\]\]', text)]
    for index, override in enumerate(profile.get("overrides", [])):
        if "slow-timeout" not in override:
            continue
        start = headers[index] if index < len(headers) else 0
        filter_text = override.get("filter")
        if not isinstance(filter_text, str) or not EXEMPT_FILTER.fullmatch(filter_text):
            refused.append((NEXTEST, line_of(text, start), "an override that changes the limit on one test names "
                            "something wider than single tests, so its tests cannot be counted"))
            continue
        found = text.find(filter_text, start)
        for term in EXEMPT_TERM.finditer(filter_text):
            sites.append((NEXTEST, line_of(text, found + term.start()) if found >= 0 else line_of(text, start)))
    return sites, refused


def main_tier_lines(root, paths):
    """Each entry of the long-test list, as (line, fields)."""
    if LONG_TESTS not in paths:
        return []
    entries = []
    for number, line in enumerate(read(root, LONG_TESTS).splitlines(), 1):
        fields = line.split("#", 1)[0].split()
        if fields:
            entries.append((number, fields))
    return entries


def under(ordered, prefix):
    """Scan just one directory of a sorted path inventory, including descendants."""
    i = bisect_left(ordered, prefix)
    while i < len(ordered) and ordered[i].startswith(prefix):
        yield ordered[i]
        i += 1


def test_targets(root, paths, manifests):
    """Each integration test target as Cargo finds it: (package, name, source path, manifest line).

    A `[[test]]` table is a target; with `autotests` on (Cargo's default), so is each `tests/<name>.rs`
    and `tests/<name>/main.rs` that no table already builds. A helper module in a folder under `tests/`
    is not a target.
    """
    files = set(paths)
    ordered = sorted(files)
    targets = []
    for folder, manifest in sorted(manifests.items()):
        package = manifest.get("package", {})
        name = package.get("name")
        if not name:
            continue
        relative = (folder / "Cargo.toml").as_posix()
        text = read(root, relative)
        explicit_names, explicit_paths = set(), set()
        for table in manifest.get("test", []):
            target = table.get("name")
            if not target:
                continue
            source = table.get("path")
            if source is None:
                single = (folder / "tests" / f"{target}.rs").as_posix()
                source = single if single in files else (folder / "tests" / target / "main.rs").as_posix()
            else:
                source = (folder / source).as_posix()
            match = re.search(r'(?m)^\s*name\s*=\s*["\x27]' + re.escape(target) + r'["\x27]', text)
            targets.append((name, target, source, relative, line_of(text, match.start()) if match else 1))
            explicit_names.add(target)
            explicit_paths.add(Path(source).as_posix())
        if package.get("autotests", True) is False:
            continue
        prefix = (folder / "tests").as_posix() + "/"
        for path in under(ordered, prefix):
            rest = path[len(prefix):].split("/")
            if len(rest) == 1 and rest[0].endswith(".rs"):
                target = rest[0][:-3]
            elif len(rest) == 2 and rest[1] == "main.rs":
                target = rest[0]
            else:
                continue
            if target in explicit_names or path in explicit_paths:
                continue
            targets.append((name, target, path, path, 1))
    return targets


APART = re.compile(r"(?m)^# Apart: \S+(?: \S+){4}.*\n(?:#.*\n)*\[\[test\]\]\n(?:(?!\[).*\n)*?name\s*=\s*[\"']([^\"']+)")


def extra_test_binaries(root, paths, manifests):
    """[(path, line)] of the test targets beside their package's `it` that give no reason in Cargo.toml."""
    apart = {(manifest["package"]["name"], target) for folder, manifest in manifests.items()
             for target in APART.findall(read(root, (folder / "Cargo.toml").as_posix()))}
    return [(path, line) for package, name, _, path, line in test_targets(root, paths, manifests)
            if name != "it" and (package, name) not in apart]

UNIT_TEST = re.compile(r"(?m)^\s*(?:#\[test\]|macos_gpu_test!)|_test!\s*[({]")
DOC_LINE = re.compile(r"(?m)^\s*//[/!] ?(.*)$")
# What rustdoc may write after an opening fence and still run the block.
DOC_RUNS = re.compile(r"(?:rust|should_panic|no_run|compile_fail|standalone_crate|edition\d+|E\d+|[,\s])*")


OWN_CRATE = re.compile(r"(?<![\w$])crate::")
QUOTED = re.compile(r'"(?:[^"\\]|\\.)*"')


def holds_doc_example(text):
    """Whether a source file's documentation has a block that `cargo test --doc` compiles."""
    if "```" not in text:
        return False
    fences = [line[1].strip()[3:] for line in DOC_LINE.finditer(text) if line[1].strip().startswith("```")]
    return any(DOC_RUNS.fullmatch(words) for words in fences[::2])


def examples_apart(text):
    """The offset of each line of a doc example that names the example's own crate, `crate::`, in a block that rustdoc
    is not told to compile alone. Rustdoc says nothing when it gives up on compiling a library's examples together.
    """
    fence = None
    for line in DOC_LINE.finditer(text):
        words = line[1].strip()
        if words.startswith("```"):
            fence = words[3:] if fence is None else None
        elif fence is not None and DOC_RUNS.fullmatch(fence) and "standalone_crate" not in fence \
                and OWN_CRATE.search(QUOTED.sub("", words)):
            yield line.start(1)


def holds_unit_test(text):
    return ("#[test]" in text or "_test!" in text) and UNIT_TEST.search(mask(text)) is not None


def test_flags(paths, manifests, sources):
    """[(manifest, line, why)] of each library and program whose test flags are not what its source holds.

    `cargo test` builds a program from each library and binary that does not say `test = false`, and macOS
    scans every new program once, one at a time, before it starts. It runs rustdoc on each library that does
    not say `doctest = false`.
    """
    refused = []
    ordered = sorted(path for path in paths if path.endswith(".rs"))
    for folder, manifest in sorted(manifests.items()):
        if "package" not in manifest or not folder.parts or folder.parts[0] not in {"crates", "examples", "tests", "tools"}:
            continue
        relative = (folder / "Cargo.toml").as_posix()
        source = f"{(folder / 'src').as_posix()}/"
        files = set(under(ordered, source))
        library = manifest.get("lib", {})
        root_file = (folder / library.get("path", "src/lib.rs")).as_posix()
        main = f"{source}main.rs"
        apart = {path for path in files if path.startswith(f"{source}bin/")}
        targets = []
        if root_file in files:
            own = files - apart - {main}
            targets.append((root_file, library, own))
            if any(holds_doc_example(sources.text(file)) for file in own) != library.get("doctest", True):
                holds = "holds a doc example that `doctest = false` keeps from running" \
                    if "doctest" in library else "holds no doc example, so its [lib] says `doctest = false`"
                refused.append((relative, 1, f"{root_file} {holds}"))
        tables = {(folder / table["path"]).as_posix(): table for table in manifest.get("bin", []) if "path" in table}
        binaries = {path for path in apart if path.count("/") == source.count("/") + 1}
        for path in sorted((binaries | tables.keys() | {main}) & files):
            own = {path} | {file for file in files if file.startswith(f"{path[:-3]}/")}
            if path == main and root_file not in files:
                own = files - apart
            targets.append((path, tables.get(path, {}), own))
        for path, table, own in targets:
            holds = any(holds_unit_test(sources.text(file)) for file in own)
            if holds != table.get("test", True):
                why = "holds unit tests that `test = false` keeps from running" if holds \
                    else "holds no unit test, so its target says `test = false`"
                refused.append((relative, 1, f"{path} {why}"))
    return refused
