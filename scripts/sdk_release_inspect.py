"""What must not go out with a release, looked for in the files that would.

Each look takes files as they are packed and answers with what is wrong, a sentence each. `python3
scripts/test_sdk_release.py` plants one of each fault and expects it named."""

from contextlib import contextmanager
import hashlib
import os
from pathlib import Path
import re
import subprocess
import tarfile

from sdk_release_source import ROOT, CALLED, Refused, dead, depends_on, every_file, run

# A folder that belongs to one person. Rust's own build machines and the examples in our texts are nobody's.
HOME = re.compile(rb"/(?:Users|home)/(?!runner/|me[/=]|you/|name/)[A-Za-z0-9._-]+/")
# This Mac's own, also where a word ends with it or an address writes it.
OWN_HOME = re.compile(rb"(?:/|%2[Ff])".join([b"", *(re.escape(os.fsencode(part)) for part in Path.home().parts[1:])]) + rb"(?![A-Za-z0-9._-])")
OWNER_ONLY = b"LicenseRef-"
# What our own designs are called, which a reader of the public repository cannot look up.
INSIDE = [re.compile(r"docs/(?:(?:plans|design|provenance)/|(?<![\w/.-]docs/)(?!sdk\b)[\w-]+)"),
          re.compile(r"\bWP ?\d|\.evidence/|\b(?:ROADMAP|VISION|DESIGN)\.md"),
          re.compile(rf"\b(?:{'|'.join(plan.name for plan in (ROOT / 'docs/plans').iterdir() if plan.name.isupper())}) (?:design|provenance)\b")]
# What a compiled engine is made of.
PARTS = {".rlib", ".dylib", ".wasm", ".mjs", ".txt"}
MOST = 9_000_000
MISSING = "NO LICENCE"


def people():
    """The mail addresses that this repository and this computer know, none of which goes out."""
    said = run(["git", "log", "--all", "--format=%ae%n%ce"], ROOT).split()
    for scope in ("--global", "--local"):
        asked = subprocess.run(["git", "config", scope, "--get-all", "user.email"], cwd=ROOT, text=True, capture_output=True)
        said += asked.stdout.split()
    return {address.lower() for address in said if "noreply" not in address}


def owner_only():
    """The SHA-256 of each file that only the owner may use, with its name here. There may be none."""
    asked = ["git", "grep", "-lE", f"^{OWNER_ONLY.decode()}", "--", "*LICENSE*", "*LICENCE*"]
    texts = subprocess.run(asked, cwd=ROOT, text=True, capture_output=True).stdout.split()
    folders = [str(Path(text).parent) for text in texts]
    if not folders:
        return {}
    listed = run(["git", "ls-files", "-z", "--", *folders], ROOT).split("\0")
    return {hashlib.sha256((ROOT / name).read_bytes()).hexdigest(): name for name in listed if name}


class Look:
    """Reads every file that goes out."""

    def __init__(self, people, owner_only):
        self.people = [address.encode() for address in sorted(people)]
        self.owner_only = owner_only

    def at(self, name, data):
        """What is wrong with one file, whatever it is."""
        wrong = []
        if home := HOME.search(data) or OWN_HOME.search(data):
            around = data[home.start():home.start() + 80].split(b"\0")[0].decode(errors="replace").splitlines()[0]
            wrong.append(f"{name} names a person's home folder: {around}")
        if known := self.owner_only.get(hashlib.sha256(data).hexdigest()):
            wrong.append(f"{name} is {known}, which only the owner may use")
        elif OWNER_ONLY in data:
            wrong.append(f"{name} has terms of its own, {OWNER_ONLY.decode()}, that let nobody else use it")
        small = data.lower()
        if any(address in small for address in self.people):
            wrong.append(f"{name} holds a private mail address of somebody who works on this repository")
        return wrong

    def folder(self, folder):
        return [fault for file in once(folder) for fault in self.at(str(file.relative_to(folder)), file.read_bytes())]


def once(folder):
    """Each file of a folder where it is, and not again where a link leads to it."""
    folder = folder.resolve()
    return [file for file in every_file(folder) if file.resolve() == file]


def the_pages(tree, crate):
    """What a reader of the public repository would stumble over. A registry has the engine under the name `crate`."""
    wrong, tree = [], tree.resolve()
    for file in once(tree):
        name = file.relative_to(tree)
        if name.parts[0] == "vendor" or file.suffix not in {".md", ".rs", ".wgsl", ".toml", ".txt", ".yml", ".js", ".html"}:
            continue
        text = file.read_text()
        if inside := next(filter(None, (what.search(text) for what in INSIDE)), None):
            line = text[:inside.start()].count("\n") + 1
            wrong.append(f"{name}:{line} speaks of {inside[0]}, which nobody outside can read")
        # In a game's code the engine is always called so, and a registry may have somebody else's work under that name.
        if crate != CALLED and (told := depends_on(CALLED).search(text)):
            line = text[:told.start()].count("\n") + 1
            wrong.append(f"{name}:{line} tells a game to depend on `{CALLED}`, and the crate is called `{crate}`")
        if file.suffix == ".md":
            links = re.findall(r"\]\(([^)\s]+)\)", re.sub(r"(?ms)^```.*?^```", "", text))
            wrong += [f"{name} leads to {link}, which is not there" for link in links if dead(link, file, tree)]
    return wrong


def differences(what, wanted, found):
    """How a list of files with their sums is not the one that was wanted."""
    said = [f"{what} has {name}, which is not on the list" for name in sorted(found.keys() - wanted.keys())]
    said += [f"{what} lacks {name}" for name in sorted(wanted.keys() - found.keys())]
    changed = sorted(name for name in wanted.keys() & found.keys() if wanted[name] != found[name])
    return said + [f"{what} has {name} as it was not when it was frozen" for name in changed]


@contextmanager
def opened(archive):
    """The files of a crate or a download, each by its name with its bytes, without unpacking it to the disk. A second name of
    a file comes with the first one in place of the bytes."""
    unpack = {".crate": ["gzip"], ".xz": ["xz"], ".zst": ["zstd"]}[archive.suffix]
    with subprocess.Popen([*unpack, "-dc", archive], stdout=subprocess.PIPE) as data:
        with tarfile.open(fileobj=data.stdout, mode="r|") as tar:
            try:
                yield ((entry.name, entry.linkname if entry.islnk() else tar.extractfile(entry).read()) for entry in tar if not entry.isdir())
            finally:
                # Whoever looks for one file stops before the end.
                data.terminate()


def the_archive(look, archive, wanted, sources=()):
    """One archive: every file is the one it was made from, and is fit to go out. What becomes a part of players' games names none
    of the folders where its `sources` were: on the Mac of a maker who compiles an engine, those are their own."""
    found, wrong = {}, []
    with opened(archive) as files:
        for name, data in files:
            if isinstance(data, str):
                found[name] = found[data]
                continue
            found[name] = hashlib.sha256(data).hexdigest()
            wrong += look.at(f"{archive.name}/{name}", data)
            wrong += [f"{archive.name}/{name} names {folder}, and every game would" for folder in sources
                      if Path(name).suffix in {".rlib", ".wasm"} and str(folder).encode() in data]
    return differences(archive.name, wanted, found) + wrong


def the_crate(look, archive, frozen):
    """A crate holds what was frozen, and beside it what Cargo makes of its manifest. That was frozen under another name."""
    frozen = {**frozen, "Cargo.toml.orig": frozen["Cargo.toml"]}
    with opened(archive) as files:
        made = {name: hashlib.sha256(data).hexdigest() for name, data in files
                if name in {f"{archive.stem}/Cargo.toml", f"{archive.stem}/Cargo.lock"}}
    return the_archive(look, archive, {**{f"{archive.stem}/{name}": value for name, value in frozen.items()}, **made})


def the_parts(name, files):
    """The files of a compiled engine by their kinds."""
    return [f"{name} has {file}, which is no part of a compiled engine" for file in files
            if Path(file).suffix not in PARTS and Path(file).name != "made"]


def the_notices(name, text, needed):
    """A file of notices: everything that is in the program is in it, with a text, on terms that let it go out."""
    lines = text.splitlines()[2:]
    listed = lines[:lines.index("")] if "" in lines else lines
    wrong = [f"{name} has no notice for {line.removeprefix(MISSING + ': ').split(': ')[0]}, whose package says nothing of its terms"
             for line in listed if line.startswith(MISSING)]
    known = {line.removeprefix(MISSING + ": ").split(": ")[0]: line for line in listed}
    wrong += [f"{name} has no notice for {package}, which is in it" for package in sorted(needed - known.keys())]
    for line in listed:
        package, _, terms = line.partition(": ")
        choices = re.split(r" OR |/", terms.split(", ")[0].strip("()"))
        if all(re.search(r"\b[AL]?GPL", choice) for choice in choices):
            wrong.append(f"{name} has {package} on terms that ask for the game's source: {terms}")
    return wrong


def the_size(archive):
    size = archive.stat().st_size
    return [f"{archive.name} is {size / 1e6:.1f} MB, and a registry takes 10 MB. The engine's source has to become a download, as the tool's is"] \
        if size > MOST else []


def the_commits(folder, look, author):
    """Whose names and addresses the public repository shows."""
    said = run(["git", "-C", folder, "log", "--all", "--format=%an <%ae>%n%cn <%ce>"], ROOT).splitlines()
    wrong = [f"a commit of {folder} is by {person}, and {author} makes them all" for person in sorted(set(said) - {author})]
    return wrong + look.at("the messages of the public repository",
                           run(["git", "-C", folder, "log", "--all", "--format=%B"], ROOT).encode())
