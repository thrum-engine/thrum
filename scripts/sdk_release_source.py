"""The source that a release is made from: a copy with the release's own names, and no more than makers of games need.

`freeze` writes the whole public repository, and `crate` takes out of it the crate that a registry holds, with the engine's
source. Neither has a game, an example, a test or a design of this repository in it."""

from contextlib import contextmanager
import fcntl
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import tomllib

from cargo_profiles import published_closure
from rust_compiler import CHANNEL

ROOT = Path(__file__).resolve().parents[1]
SETTINGS = Path(".config/release.toml")
CHANGELOG = Path("crates/thrum-game/CHANGELOG.md")
# What the engine is called in a game's code, whatever a registry calls its crate.
CALLED = "thrum"
# What the public repository has beside the source. Links in these files lead from where they will be.
PUBLIC = Path("docs/public")
VERSION = re.compile(r"\d+\.\d+\.\d+")
# Folders of a package that nothing a game uses is compiled from.
BESIDE = {"tests", "test-fixtures", "benches", "examples", "named"}
# Tables of a manifest for programs and packages that stay behind.
DROPPED = re.compile(r"\[\[(test|bench|example)\]\]|\[(target\..*\.)?dev-dependencies\]|\[profile\.(dev|test|long-tests)\b.*\]")
# What the book says while there is no version to install.
NOT_YET = re.compile(r"(?m)^No version is in the registry yet\..*\n(?:.+\n)*\n")
# Where the changelog begins to tell games of the time before the first release what to change.
BEFORE_THE_FIRST = re.compile(r"(?ms)^<!-- No release has the rest of this section.*?(?=^## |\Z)")
# What a reader calls a licence.
TERMS = {"MIT": "MIT licence", "Apache-2.0": "Apache licence 2.0"}
# In the public repository, and neither in the crate nor in the download with the tool's source. The tool has the book in
# its own folder.
NOT_COMPILED = ("README.md", "CONTRIBUTING.md", "CHANGELOG.md", ".github", ".gitignore", "crates/thrum-engine", "crates/thrum-start", "docs")
# Files that Cargo packs in no crate.
NOT_PACKED = {".cargo_vcs_info.json", ".gitignore"}
# What only a test read, once the tests are gone.
DATA = {".json", ".tsv", ".csv", ".bin", ".f32le", ".png", ".ron", ".wav", ".ogg", ".glb"}
# Cargo packs no folder that holds a file of its name.
PACKED_MANIFEST = "Cargo.toml.in"


class Refused(Exception):
    """Why there is no release."""


@contextmanager
def alone(work):
    """Hold the folder that releases are made and tried in. One that starts there deletes what it finds."""
    with work.with_name(f"{work.name}.lock").open("w") as file:
        try:
            fcntl.flock(file, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            raise Refused(f"another release is being made or tried in {work}. Start this one when it has ended") from None
        yield


def run(command, folder, env=None, **options):
    done = subprocess.run([str(word) for word in command], cwd=folder, env=env, text=True, capture_output=True, **options)
    if done.returncode:
        raise Refused(f"{' '.join(map(str, command))}\n{done.stdout[-4000:]}{done.stderr[-8000:]}")
    return done.stdout


def cargo(folder, *arguments):
    return run(["rustup", "run", CHANNEL, "cargo", *arguments], folder)


def depends_on(crate):
    """Finds a crate's name where a text tells a game to depend on it: a line of `Cargo.toml` or a command for Cargo."""
    name = re.escape(crate)
    # The name comes first, because Python looks for a plain word many times as fast.
    before = "|".join(rf"(?<={words}{name})" for words in (r"dependencies\.", "cargo add ", "cargo update -p ", "crate `", "`Compiling "))
    return re.compile(rf'{name}(?:(?<![\w.-]{name})(?= = (?:"[=^~*\d]|\{{ (?:version|git|path|registry) = "))|(?<=`{name})(?=` crate)'
                      rf'|(?:{before})(?![\w-]))')


class Names:
    """What the release calls itself."""

    def __init__(self, root=ROOT):
        said = tomllib.loads((root / SETTINGS).read_text())
        self.undecided = said.pop("undecided")
        for name in ("engine", "starter", "licence", "holder", "home", "author"):
            setattr(self, name, said.pop(name))
        if said or not set(self.undecided) <= vars(self).keys():
            raise Refused(f"{SETTINGS} has something that means nothing: {[*said, *self.undecided]}")
        # What stands in this repository where a release says its own.
        manifest = tomllib.loads((root / "crates/thrum-engine/Cargo.toml").read_text())["package"]
        self.here, self.version_here, self.engine_here = manifest["repository"], manifest["version"], manifest["name"]

    @property
    def issues(self):
        return f"{self.home}/issues"

    def downloads(self, version):
        return f"{self.home}/releases/download/v{version}"

    def address(self):
        """The mail address in the commits, if it is one that nobody can write to."""
        said = re.fullmatch(r"[^<>]+ <([^<>\s]+@([^<>\s]+))>", self.author)
        if not said:
            raise Refused(f"author in {SETTINGS} is no `Name <address>`: {self.author}")
        if said[2] != "users.noreply.github.com":
            raise Refused(f"author in {SETTINGS} has the address {said[1]}, which every commit of the public repository "
                          "would show for ever. Use the one that ends in @users.noreply.github.com, which GitHub has for "
                          "each account under Settings, Emails")
        return said[1]

    def write(self, text, version):
        """A text of this repository with the release's names in it."""
        text = text.replace(self.here, self.home)
        text = re.sub(rf'(?m)^(#? ?{re.escape(self.engine_here)}) = "=[\d.]+"', rf'\g<1> = "={version}"', text)
        # In a sentence the number is the author's: it may be of a version that is long out.
        text = depends_on(self.engine_here).sub(self.engine, text)
        return text.replace("cargo install thrum-cli", f"cargo install {self.starter}")


def tables(text):
    """A manifest's tables, each with the comment above it."""
    parts, comment, open_list = [[]], [], False
    for line in text.splitlines(keepends=True):
        if not open_list and (line.startswith("#") or not line.strip()):
            comment.append(line)
            continue
        if not open_list and line.startswith("["):
            parts.append([])
        parts[-1] += [*comment, line]
        comment = []
        # A list that goes over several lines has comments and brackets of its own.
        open_list = line.strip() != "]" if open_list else bool(re.match(r"[\w-]+ = \[\s*(#.*)?$", line))
    return ["".join(part) for part in parts if part]


def heading(table):
    return next((line.split("#")[0].strip() for line in table.splitlines() if line.startswith("[")), "")


def package_manifest(text, folder):
    """A package's manifest without its tests, and without programs whose source stays behind."""
    kept = []
    for table in tables(text):
        if DROPPED.fullmatch(heading(table)):
            continue
        if heading(table) == "[[bin]]" and not (folder / tomllib.loads(table)["bin"][0]["path"]).is_file():
            continue
        kept.append(table)
    return "".join(kept)


def workspace_manifest(text, members):
    kept = []
    for table in tables(text):
        if DROPPED.fullmatch(heading(table)):
            continue
        if heading(table) == "[workspace]":
            listed = "".join(f'    "{member}",\n' for member in sorted(members))
            table = re.sub(r"(?ms)^members = \[.*?^\]$|^members = \[[^\n]*\]$", f"members = [\n{listed}]", table)
            table = re.sub(r"(?m)^default-members = .*\n", "", table)
        kept.append(table)
    return "".join(kept)


def renumbered(text, names, version):
    """A manifest with the release's number, terms and address."""
    here = re.escape(names.version_here)
    text = re.sub(rf'(?m)^version = "{here}"', f'version = "{version}"', text)
    text = re.sub(rf'(?m)^(?=.*\bpath = )(.*?\bversion = "=){here}"', rf'\g<1>{version}"', text)
    text = re.sub(r'(?m)^license = "MIT"', f'license = "{names.licence}"', text)
    # crates/thrum-engine and crates/thrum-start say there what they wait for.
    return text


def is_a_test(name, owner):
    """Whether a file of a package is there for its tests alone."""
    inside = name.relative_to(owner).parts
    return inside[0] in BESIDE or any(part == "tests" or part.endswith("_tests") for part in inside) \
        or name.parts[-2:-1] == ("bin",) or name.name == "tests.rs" or name.name.endswith(("_tests.rs", "_test.rs"))


def freeze(tree, version, names, trial=False):
    """Write the public repository of a version into a new folder."""
    metadata = json.loads(cargo(ROOT, "metadata", "--offline", "--locked", "--no-deps", "--format-version", "1"))
    packages = {package["name"]: package for package in metadata["packages"]}
    closure = published_closure(packages, ["thrum-game", "thrum-cli"])
    folders = {Path(packages[name]["manifest_path"]).parent.relative_to(ROOT) for name in closure}
    apart = {Path("crates/thrum-engine"), Path("crates/thrum-start")}
    vendored = {Path(patch["path"]) for patch in
                tomllib.loads((ROOT / "Cargo.toml").read_text())["patch"]["crates-io"].values()}
    patches = [*(ROOT / "vendor").glob("*-patches"), ROOT / "vendor/README.md"]
    listed = run(["git", "ls-files", "-z", "--cached", "--others", "--exclude-standard", "--", *folders, *apart, *vendored,
                  *(path.relative_to(ROOT) for path in patches), PUBLIC, "book"], ROOT)
    for name in map(Path, filter(None, listed.split("\0"))):
        owners = [folder for folder in folders | apart if name.is_relative_to(folder)]
        owner = max(owners, key=lambda folder: len(folder.parts), default=None)
        if not (ROOT / name).exists() or owner and is_a_test(name, owner):
            continue
        to = tree / (name.relative_to(PUBLIC) if name.is_relative_to(PUBLIC) else name)
        to.parent.mkdir(parents=True, exist_ok=True)
        if (ROOT / name).is_symlink():
            to.symlink_to((ROOT / name).readlink())
        else:
            shutil.copyfile(ROOT / name, to)
    for name in ("rust-toolchain.toml", "Cargo.lock"):
        shutil.copyfile(ROOT / name, tree / name)
    # A link to what stays behind becomes what it leads to.
    for link in [link for link in tree.rglob("*") if link.is_symlink() and not link.exists()]:
        wanted = ROOT / link.relative_to(tree)
        link.unlink()
        copy(wanted, link)
    # A few of the engine's own files are compiled out of a folder that stays behind.
    for file in tree.rglob("*.rs"):
        for name in re.findall(r'include_(?:bytes|str)!\(\s*"([^"]+)"', file.read_text()):
            wanted = Path(os.path.normpath(file.parent / name))
            if not wanted.exists() and wanted.is_relative_to(tree) and (ROOT / wanted.relative_to(tree)).is_file():
                copy(ROOT / wanted.relative_to(tree), wanted)
    texts = "".join(file.read_text() for file in (tree / "crates").rglob("*.rs"))
    for file in (tree / "crates").glob("*/src/**/*"):
        if file.suffix in DATA and file.name not in texts:
            file.unlink()
    (tree / "Cargo.toml").write_text(workspace_manifest((ROOT / "Cargo.toml").read_text(), map(str, folders)))
    for folder in folders:
        manifest = tree / folder / "Cargo.toml"
        manifest.write_text(package_manifest(manifest.read_text(), tree / folder))
    say_its_names(tree, version, names, trial)
    # Cargo drops what the copy does not use and changes no version.
    cargo(tree, "metadata", "--offline", "--format-version", "1")
    # The tool says which revision it is. The same source always is the same one, and this names no other repository.
    (tree / "revision.txt").write_text(hashlib.sha256(json.dumps(sums(tree)).encode()).hexdigest()[:40] + "\n")


def say_its_names(tree, version, names, trial=False):
    """Put the version, the names, the licence and the changelog of a release into a copy of the source."""
    tree = tree.resolve()
    for file in every_file(tree):
        if file.relative_to(tree).parts[0] == "vendor" or file.resolve() != file:
            continue
        if file.name == "Cargo.toml":
            text = renumbered(file.read_text(), names, version)
        elif file.suffix in {".md", ".rs", ".txt", ".toml", ".yml", ".html", ".json"}:
            text = file.read_text()
        else:
            continue
        if (ROOT / PUBLIC / file.relative_to(tree)).is_file():
            text = text.replace("](../../crates/thrum-game/CHANGELOG.md", "](CHANGELOG.md").replace("](../../", "](").replace("](../sdk/", "](book/")
        file.write_text(names.write(NOT_YET.sub("", text) if file.suffix == ".md" else text, version))
    # The pages of the engine's own crates are written for this repository.
    for file in [*(tree / "crates").glob("*/README.md"), *(tree / "tools").glob("*/README.md")]:
        file.write_text(without_dead_links(file, tree))
    changes = tree / CHANGELOG
    changes.write_text(BEFORE_THE_FIRST.sub("", changes.read_text()).rstrip() + "\n")
    if trial and not section(changes.read_text(), version):
        changes.write_text(re.sub(r"(?m)^## Unreleased$", f"## {version}", changes.read_text(), count=1))
    (tree / "CHANGELOG.md").write_text(changes.read_text().replace("../../book/", "book/"))
    for manifest, name in [("crates/thrum-engine/Cargo.toml", names.engine), ("crates/thrum-start/Cargo.toml", names.starter)]:
        file = tree / manifest
        text, named = re.subn(r'(?m)^(\[package\]\n(?:#.*\n)*name = )"[\w-]+"$', rf'\g<1>"{name}"', file.read_text(), count=1)
        if not named:
            raise Refused(f"{manifest} does not begin with the name of its package")
        # A trial can be sent to the registry that plays the real one here, and to no other.
        allowed = 'publish = ["loopback"]\n' if trial else ""
        file.write_text(re.sub(r"(?m)^publish = false\n", allowed, text, count=1))
    release = tree / "crates/thrum-engine/release.rs"
    called = lambda name: f'ENGINE: &str = "{name}";'
    if called(names.engine_here) not in release.read_text():
        raise Refused(f"crates/thrum-engine/release.rs does not say that the crate is called {names.engine_here}")
    release.write_text(release.read_text().replace(called(names.engine_here), called(names.engine)))
    files, said = [], []
    for licence in re.split(r" OR | AND ", names.licence):
        text = tree / "crates/thrum-engine/licences" / f"{licence}.txt"
        if not text.is_file():
            raise Refused(f"{licence} has no text in crates/thrum-engine/licences")
        files.append("LICENSE" if licence == names.licence else f"LICENSE-{licence.split('-')[0].upper()}")
        (tree / files[-1]).write_text(f"Copyright (c) {names.holder}\n\n{text.read_text()}")
        said.append(f"[{TERMS.get(licence, licence)}]({files[-1]})")
    front = tree / "README.md"
    choice = " or the ".join(said) + ", as you choose" if " OR " in names.licence else " and the ".join(said)
    front.write_text(front.read_text().replace("[LICENSE](LICENSE)", choice))


def section(changelog, version):
    """What a changelog says of one version."""
    found = re.search(rf"(?ms)^## {re.escape(version)}(?:\s[^\n]*)?\n(.*?)(?=^## |\Z)", changelog)
    return found[1].strip() if found else None


def follows(version, before):
    """Whether a version is one of the three that can come after another."""
    major, minor, patch = before
    return version in [(major, minor, patch + 1), (major, minor + 1, 0), (major + 1, 0, 0)]


def compiled(tree):
    """The files of the public repository that something is compiled from, by their names there."""
    names = {str(file.relative_to(tree)): file for file in every_file(tree)}
    return {name: file for name, file in names.items()
            if not any(Path(name).is_relative_to(apart) for apart in NOT_COMPILED) and file.name not in NOT_PACKED}


def crate(tree, package, says):
    """Take the crate that a game names out of the public repository: the engine's source, and none of the tool's, because a
    registry takes 10 MB and no more. Its workspace and lock file are for that much."""
    shutil.rmtree(package, ignore_errors=True)
    shutil.copytree(tree / "crates/thrum-engine", package)
    metadata = json.loads(cargo(tree, "metadata", "--offline", "--locked", "--no-deps", "--format-version", "1"))
    packages = {package["name"]: package for package in metadata["packages"]}
    folders = {name: Path(says["manifest_path"]).parent.relative_to(tree.resolve()) for name, says in packages.items()}
    engine = {folders[name] for name in published_closure(packages, ["thrum-game"])}
    others = set(folders.values()) - engine
    for name, file in compiled(tree).items():
        if not any(Path(name).is_relative_to(other) for other in others):
            copy(file, package / packed(name))
    source = package / "source"
    (source / PACKED_MANIFEST).write_text(workspace_manifest((tree / "Cargo.toml").read_text(), map(str, engine)))
    # Cargo drops what this much of it does not use and changes no version.
    whole = package.with_name("lock")
    unpacked_source(package, whole)
    cargo(whole, "metadata", "--offline", "--format-version", "1")
    shutil.copyfile(whole / "Cargo.lock", source / "Cargo.lock")
    shutil.rmtree(whole)
    (package / "release.txt").write_text(says)


def unpacked_source(package, to):
    """The source as a person's computer has it."""
    shutil.rmtree(to, ignore_errors=True)
    for file in every_file(package / "source"):
        name = file.relative_to(package / "source")
        copy(file, to / (name.with_name("Cargo.toml") if name.name == PACKED_MANIFEST else name))


def every_file(folder):
    """The files of a folder that are not Git's own, and those of a folder that a link in it leads to."""
    found = []
    for where, folders, names in os.walk(folder, followlinks=True):
        folders[:] = [name for name in folders if name != ".git"]
        found += [Path(where) / name for name in names]
    return sorted(found)


def sums(folder):
    """Each file of a folder by its name, with its SHA-256."""
    return {str(file.relative_to(folder)): hashlib.sha256(file.read_bytes()).hexdigest() for file in every_file(folder)}


def below(sums, folder):
    """Those of the files that lie in one folder, by their names there."""
    return {name.removeprefix(f"{folder}/"): value for name, value in sums.items() if name.startswith(f"{folder}/")}


def packed(name):
    """What a file of the engine's source is called in the crate."""
    path = Path("source", name)
    return str(path.with_name(PACKED_MANIFEST) if path.name == "Cargo.toml" else path)


def not_as_frozen(crate, frozen):
    """The files of the crate that are not in the public repository, or are others there. Two say how much of it this is."""
    own = {f"source/{PACKED_MANIFEST}", "source/Cargo.lock", "release.txt"}
    known = {packed(name): value for name, value in frozen.items()} | below(frozen, "crates/thrum-engine")
    return [name for name, value in crate.items() if name not in own and known.get(name) != value]


def dead(link, file, tree):
    """Whether a link in a page leads to a file that is not in the copy."""
    path = link.split("#")[0].split("?")[0]
    if re.match(r"[a-z]+:", path) or not path:
        return False
    return not Path(os.path.normpath(file.parent / path)).exists() or not (file.parent / path).resolve().is_relative_to(tree.resolve())


def without_dead_links(file, tree):
    """The words of a link to what stays behind, without the link."""
    def said(found):
        return found[1] if dead(found[2], file, tree) else found[0]
    return re.sub(r"\[([^\]\n]+(?:\n[^\]\n]+)?)\]\(([^)\s]+)\)", said, file.read_text())


def copy(file, to):
    """Copy a file, and what a link leads to in place of the link."""
    to.parent.mkdir(parents=True, exist_ok=True)
    if file.is_dir():
        for inner in file.resolve().rglob("*"):
            if inner.is_file():
                copy(inner, to / inner.relative_to(file.resolve()))
    else:
        shutil.copyfile(file, to)
