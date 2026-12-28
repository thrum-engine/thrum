#!/usr/bin/env python3
"""Make a release of Thrum, try it as a stranger would, and stop before anything leaves this Mac.

    ./dev release 0.2.0             # from main, when the names are settled in .config/release.toml
    ./dev release 0.2.0 --trial     # from any checkout, to see that it works; it can never be published

It ends with `release/0.2.0/`, which has the files, and `index.html`, which says what was tried, what is still to be decided and
the commands to run. `release/public/` is the public repository, with one more commit. A trial has both in `release/trial/`, so
that nothing of it gets into the real one.

It refuses what is not ready, freezes the source, compiles it, packs it once, looks through what it packed, and tries those very
files from an empty account. `--again` leaves out what did not change since the last run. The parts are in
`sdk_release_source.py` (what goes out), `sdk_release_inspect.py` (what must not) and `sdk_arrival.py` (the stranger)."""

import argparse
import contextlib
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tarfile
import time
import tomllib

import ported
from rust_compiler import CHANNEL
import sdk_release_inspect as inspect
import sdk_release_page as page
from sdk_release_source import (alone, CHANGELOG, ROOT, SETTINGS, VERSION, Names, Refused, below, compiled, crate, every_file, follows, freeze,
                                not_as_frozen, run, section, sums, unpacked_source)
import sdk_surface

# Where it is compiled, so that no file can name a person's folder.
WORK = Path("/private/tmp/thrum-release")
COMPUTER = "aarch64-apple-darwin"
TARGETS = [COMPUTER, "wasm32-unknown-unknown", "aarch64-apple-ios", "aarch64-apple-ios-sim"]


class Record:
    """What was done, how long it took and how busy the Mac was."""

    def __init__(self):
        self.steps = []

    @contextlib.contextmanager
    def step(self, name):
        started, load = time.time(), os.getloadavg()[0]
        print(f"{time.strftime('%H:%M:%S')}  load {load:3.0f}  {name}", flush=True)
        yield
        self.steps.append({"name": name, "seconds": round(time.time() - started, 1),
                           "load": f"{min(load, os.getloadavg()[0]):.0f} to {max(load, os.getloadavg()[0]):.0f}"})


def last_release(version, public):
    """The last release before this one, as the public repository on this Mac has it."""
    tags = run(["git", "-C", public, "tag"], ROOT).split() if (public / ".git").is_dir() else []
    known = {tuple(map(int, tag[1:].split("."))) for tag in tags} - {tuple(map(int, version.split(".")))}
    return ".".join(map(str, max(known))) if known else None


def out_already(names):
    """The last release that the public repository has where it is published. Only a release asks there, and never a trial."""
    asked = subprocess.run(["git", "ls-remote", "--tags", names.home], cwd=ROOT, text=True, capture_output=True,
                           env={**os.environ, "GIT_TERMINAL_PROMPT": "0"})
    known = re.findall(r"(?m)refs/tags/v(\d+)\.(\d+)\.(\d+)$", asked.stdout)
    return ".".join(map(str, max(tuple(map(int, numbers)) for numbers in known))) if known else None


def not_ready(version, names, trial, public):
    """Every reason not to make this release, so that they can be mended in one go."""
    wrong = []
    if not VERSION.fullmatch(version):
        return [f"{version} is no version. Write three numbers, as in 0.2.0"]
    try:
        address = names.address()
        if address.lower() in inspect.people():
            wrong.append(f"{address} is the address of somebody who works on this repository")
    except Refused as why:
        wrong.append(str(why))
    changelog = (ROOT / CHANGELOG).read_text()
    if twice := headings_twice(changelog):
        wrong.append(f"{CHANGELOG} has the heading {' and '.join(f'`{line}`' for line in twice)} twice, and a game would be told "
                     "the first of the two. A merge does that: put them together")
    last = last_release(version, public)
    if last and not follows(tuple(map(int, version.split("."))), tuple(map(int, last.split(".")))):
        wrong.append(f"{version} does not come after {last}, the last one there was")
    if not trial:
        if names.undecided:
            wrong.append(f"{SETTINGS} says that nobody has decided {', '.join(names.undecided)} yet")
        if not section(changelog, version):
            wrong.append(f"{CHANGELOG} has no section `## {version}`. Give it one, and first a sentence on what matters most")
        git = lambda *words: run(["git", *words], ROOT).strip()
        if git("rev-parse", "--abbrev-ref", "HEAD") != "main":
            wrong.append("this checkout is not on main")
        if git("status", "--porcelain"):
            wrong.append("this checkout has changes that are in no commit")
        if not wrong and (out := out_already(names)) not in (None, last):
            wrong.append(f"{names.home} has {out} last, and {public} has not. Bring it with: git clone {names.home} {public}")
    for program, why in [("zstd", "packs the downloads"), ("xz", "packs the tool"), ("cargo-deny", "knows the advisories")]:
        if not shutil.which(program):
            wrong.append(f"{program} is not here, which {why}. Install it with: brew install {program}")
    here = run(["rustup", "target", "list", "--installed", "--toolchain", CHANNEL], ROOT).split()
    if lacks := [target for target in TARGETS if target not in here]:
        wrong.append(f"Rust {CHANNEL} lacks {', '.join(lacks)}. Add them with: rustup target add --toolchain {CHANNEL} {' '.join(lacks)}")
    return wrong


def headings_twice(changelog):
    lines = re.findall(r"(?m)^## .*$", changelog)
    return sorted({line for line in lines if lines.count(line) > 1})


def lost_since(tree, public, tag):
    """What a patch version takes from the games that use the version before it."""
    book = "book/llms-full.txt"
    before = run(["git", "-C", public, "show", f"{tag}:{book}"], ROOT)
    return sdk_surface.lost(sdk_surface.surface(before), sdk_surface.surface((tree / book).read_text()))


def advisories(tree, trial):
    """What the Rust community knows against a crate in the lock file. A trial asks what this Mac knows already."""
    done = subprocess.run(["cargo-deny", *(["--offline"] if trial else []), "--config", ROOT / ".config/deny.toml", "check",
                           "--hide-inclusion-graph", "advisories"], cwd=tree, text=True, capture_output=True)
    if not done.returncode:
        return []
    found = re.findall(r"(?m)^error\[[\w-]+\]: (.*)\n.*\n.*\n\s*\d+ .(\S+ \S+)", done.stderr)
    said = [f"{crate}: {why}" for why, crate in found] or [done.stderr.strip()[-600:]]
    return [f"an advisory speaks against what is in it: {line}. `cargo update` it, or say in .config/deny.toml why it cannot harm a "
            "game" for line in said]


def clone(folder, to):
    """Copy a folder without using the disk for it twice, where the volume allows that."""
    if not to.is_dir():
        to.parent.mkdir(parents=True, exist_ok=True)
        run(["cp", "-Rc", folder, to], ROOT)


def account(work):
    """An environment with a home beside the source, the right Rust and this Mac's downloaded crates."""
    home = work / "account"
    own = Path(os.environ.get("CARGO_HOME", Path.home() / ".cargo"))
    for name in ("cache", "index"):
        clone(own / "registry" / name, home / ".cargo/registry" / name)
    (home / ".cargo/config.toml").write_text("[net]\noffline = true\n")
    rust = Path(run(["rustup", "which", "--toolchain", CHANNEL, "rustc"], ROOT).strip()).parents[1]
    toolchain = home / ".rustup/toolchains" / rust.name
    clone(rust, toolchain)
    # With Rust's own source beside it, a compiler names that source by its path here.
    shutil.rmtree(toolchain / "lib/rustlib/src", ignore_errors=True)
    env = {"HOME": home, "CARGO_HOME": home / ".cargo", "RUSTUP_HOME": home / ".rustup", "THRUM_HOME": work / "engines",
           "TMPDIR": work / "scratch", "PATH": f"{toolchain}/bin:/usr/bin:/bin:/usr/sbin:/sbin",
           "RUSTC": toolchain / "bin/rustc", "THRUM_BUILD": "source"}
    env["TMPDIR"].mkdir(exist_ok=True)
    for name in ("RUSTC_WRAPPER", "CARGO_BUILD_JOBS", "SCCACHE_DIR"):
        if os.environ.get(name):
            env[name] = os.environ[name]
    return {name: str(value) for name, value in env.items()}


def engine_source(package, source):
    """Stands for what the engines are compiled from, and by. No compiler reads the changelog or which commit it was."""
    kept = {name: value for name, value in sums(source).items() if Path(name).name not in ("revision.txt", "CHANGELOG.md")}
    kept["by"] = hashlib.sha256((package / "engine.rs").read_bytes()).hexdigest()
    return hashlib.sha256(json.dumps(kept).encode()).hexdigest()


def compile_all(tree, package, version, wanted, env, record):
    """Compile the tool and the engines, by the code that does it on a person's Mac when they ask."""
    source = WORK / "engines" / version / "source"
    unpacked_source(package, source)
    # An engine is a whole to that code, which compiles no version twice.
    same, kept = engine_source(package, source), WORK / "engines" / version / "same.sha256"
    if not kept.is_file() or kept.read_text() != same:
        shutil.rmtree(WORK / "engines" / version / "built", ignore_errors=True)
    kept.write_text(same)
    with record.step("compile the tool"):
        run(["cargo", "build", "--release", "--locked", "--package", "thrum-cli", "--target-dir", WORK / "tool"], tree, env)
    tool = WORK / "tool/release/thrum"
    game = WORK / "game"
    shutil.rmtree(game, ignore_errors=True)
    (game / "src").mkdir(parents=True)
    (game / "src/lib.rs").write_text("use thrum::prelude::*;\n\npub fn game() -> Game {\n    Game::new(\"Release\").scene(play)\n}\n\nfn play(_: &mut Scene) {}\n")
    name = tomllib.loads((package / "Cargo.toml").read_text())["package"]["name"]
    (game / "Cargo.toml").write_text(f'[package]\nname = "release"\nversion = "0.0.0"\nedition = "2024"\n\n[workspace]\n\n[dependencies]\n{name} = {{ path = "{package}" }}\n')
    made = []
    for part in ["", *wanted]:
        with record.step(f"compile the engine for {part or 'the Mac'}"):
            said = json.loads(run([tool, "get", *part.split(), "--message-format", "json"], game, env))
            made = [*made, *(Path(folder) for folder in said["engines"] if Path(folder) not in made)]
    return tool, made


def pack(files, archive):
    """Pack files under the names they are given, so that the same ones make the same archive. A file with two names is packed
    once, as the largest library of an engine is."""
    def plain(entry):
        entry.uid = entry.gid = 0
        entry.uname = entry.gname = ""
        # Cargo asks a build script again about a file that is newer than its last answer.
        entry.mtime = 86400
        entry.mode = 0o755 if entry.mode & 0o100 else 0o644
        return entry
    packer = ["xz", "-9", "-T0", "-c"] if archive.suffix == ".xz" else ["zstd", "-19", "-T0", "-q", "-c"]
    with archive.open("wb") as to:
        with subprocess.Popen(packer, stdin=subprocess.PIPE, stdout=to) as packed:
            with tarfile.open(fileobj=packed.stdin, mode="w|", format=tarfile.PAX_FORMAT) as tar:
                for name, file in sorted(files.items()):
                    tar.add(file.resolve(), name, recursive=False, filter=plain)
        if packed.returncode:
            raise Refused(f"{packer[0]} could not pack {archive.name}")


def crate_file(folder, env):
    """Have Cargo pack a folder as the crate it would publish."""
    shutil.rmtree(WORK / "packed", ignore_errors=True)
    run(["cargo", "package", "--no-verify", "--allow-dirty", "--offline", "--target-dir", WORK / "packed"], folder, env)
    made, = (WORK / "packed/package").glob("*.crate")
    return made


def needed(source, package, features, target, env):
    """The packages that a program holds, by Cargo's own account, each with its folder."""
    tree = run(["cargo", "tree", "--locked", "--package", package, *features, "--target", target, "--edges", "normal,no-proc-macro",
                "--prefix", "none", "--format", "{p}"], source, env)
    names = {tuple(line.split()[:2]) for line in tree.splitlines() if line.strip()}
    # Cargo leaves out what only a feature brings, unless it is asked.
    metadata = json.loads(run(["cargo", "metadata", "--locked", "--all-features", "--format-version", "1"], source, env))
    folders = {}
    for one in metadata["packages"]:
        folder = Path(one["manifest_path"]).parent
        if (one["name"], f"v{one['version']}") in names:
            folders[f"{one['name']} {one['version']}"] = folder
    if len(folders) != len(names):
        raise Refused(f"Cargo does not say where {sorted(' '.join(name) for name in names if ' '.join(name).replace(' v', ' ') not in folders)} are")
    return folders


def of_others(folders, source):
    """The packages that are not the engine's own, which has one notice for them all, and the folders of those that are."""
    own = {name: folder.relative_to(source).as_posix() for name, folder in folders.items()
           if any(folder.is_relative_to(source / where) for where in ("crates", "tools"))}
    return folders.keys() - own.keys(), set(own.values())


class Release:
    """One release on its way out."""

    def __init__(self, options, names):
        self.version, self.trial, self.names, self.options = options.version, options.trial, names, options
        self.out = options.to / options.version
        self.public = options.to / "public"
        self.work = WORK
        self.record = Record()
        self.wrong, self.sizes, self.wanted = [], {}, {}

    def make(self):
        """Freeze, compile and pack."""
        tree = WORK / "public"
        with self.record.step("freeze the source"):
            shutil.rmtree(tree, ignore_errors=True)
            freeze(tree, self.version, self.names, self.trial)
            self.frozen = sums(tree)
        self.last = last_release(self.version, self.public)
        self.made_from = run(["git", "rev-parse", "--short=12", "HEAD"], ROOT).strip()
        self.unsaved = bool(run(["git", "status", "--porcelain"], ROOT).strip())
        if self.last and self.last.rsplit(".", 1)[0] == self.version.rsplit(".", 1)[0]:
            if gone := lost_since(tree, self.public, f"v{self.last}"):
                raise Refused(f"{self.version} is a patch of {self.last}, and a game that uses {self.last} would lose:\n  " + "\n  ".join(gone)
                              + "\nPut them back, or give this the next middle number")
        self.tree, self.package = tree, WORK / self.names.engine
        env = self.env = account(WORK)
        compiler = run(["rustc", "-vV"], WORK, env).splitlines()
        says = [f"engine {self.version}", f"rust {CHANNEL}", *(f"compiler {line}" for line in compiler),
                f"downloads {self.names.downloads(self.version)}"]
        crate(tree, self.package, "\n".join(says) + "\n")
        # The engine's source as a person's computer unpacks it.
        self.in_crate, self.source = sums(self.package), WORK / "engines" / self.version / "source"
        parts = {"mac": [], "web": ["web"], "ios": ["ios"], "all": ["web", "ios"]}[self.options.only]
        tool, engines = compile_all(tree, self.package, self.version, parts, env, self.record)
        self.downloads = self.out / "downloads"
        self.downloads.mkdir(parents=True, exist_ok=True)
        for old in self.out.iterdir():
            if old != self.downloads:
                shutil.rmtree(old) if old.is_dir() else old.unlink()
        with self.record.step("pack the downloads"):
            lines = self.pack_all(tool, engines)
        with (self.package / "release.txt").open("a") as release:
            release.write("\n".join(lines) + "\n")
        with self.record.step("pack the two crates"):
            self.pack_crates()
        return self

    def pack_all(self, tool, engines):
        """Pack each download by itself. The macro libraries come first and apart, so that macOS scans them while the rest is on
        its way. An archive of the same files that is here from before stays as it is: to pack an engine takes minutes."""
        lines, kept = [], WORK / "packed.json"
        before = json.loads(kept.read_text()) if kept.is_file() else {}

        def part(name, files, suffix="zst"):
            archive = self.downloads / f"thrum-{self.version}-{name}.tar.{suffix}"
            wanted = self.wanted[archive.name] = {name: hashlib.sha256(file.read_bytes()).hexdigest() for name, file in files.items()}
            data = archive.read_bytes() if archive.is_file() else b""
            if before.get(archive.name) != [wanted, hashlib.sha256(data).hexdigest()]:
                archive.unlink(missing_ok=True)
                pack(files, archive)
                data = archive.read_bytes()
                before[archive.name] = [wanted, hashlib.sha256(data).hexdigest()]
                kept.write_text(json.dumps(before))
            raw = {file.stat().st_ino: file.stat().st_size for file in files.values()}
            self.sizes[archive.name] = {"bytes": len(data), "raw": sum(raw.values())}
            lines.append(f"part {name} {len(data)} {hashlib.sha256(data).hexdigest()} {archive.name}")
            print(f"          {archive.name}: {len(data) / 1e6:.1f} MB", flush=True)

        notices = WORK / "licences.txt"
        notices.write_text(self.tool_notices())
        part(f"tool-{COMPUTER}", {"thrum": tool, "licences.txt": notices}, "xz")
        part("tool-source", compiled(self.tree), "xz")
        for engine in engines:
            # Linked where it was tried, for this Mac.
            shutil.rmtree(engine / "live", ignore_errors=True)
            files = {str(file.relative_to(engine.parent)): file for file in every_file(engine)}
            macros = {name: file for name, file in files.items() if file.suffix == ".dylib"}
            if macros:
                part(f"{engine.parent.name}-macros", macros)
            part(engine.parent.name, {name: file for name, file in files.items() if name not in macros})
        for old in self.downloads.iterdir():
            if old.name not in self.wanted:
                old.unlink()
        return lines

    def tool_notices(self):
        """The notices of what the tool holds."""
        folders = needed(self.tree, "thrum-cli", [], COMPUTER, self.env)
        program = WORK / "sdk_notices"
        run(["rustc", "--edition", "2024", "-Copt-level=0", "-o", program, ROOT / "scripts/sdk_notices/main.rs"], WORK, self.env)
        said = run([program, self.version, CHANNEL, self.tree], WORK, self.env, input="".join(f"{folder}\n" for folder in folders.values()))
        self.tool_holds = of_others(folders, self.tree)
        return said

    def pack_crates(self):
        """The folders that Cargo publishes, and beside them the crates as Cargo makes them of these."""
        starter = WORK / self.names.starter
        shutil.rmtree(starter, ignore_errors=True)
        shutil.copytree(self.tree / "crates/thrum-start", starter)
        self.crates = []
        for folder in (self.package, starter):
            shutil.copytree(folder, self.out / "crates" / folder.name)
            made = crate_file(folder, self.env)
            archive = self.out / made.name
            shutil.copyfile(made, archive)
            again = crate_file(folder, self.env)
            if hashlib.sha256(again.read_bytes()).digest() != hashlib.sha256(archive.read_bytes()).digest():
                self.wrong.append(f"{archive.name} is another file each time Cargo packs it")
            self.sizes[archive.name] = {"bytes": archive.stat().st_size, "raw": sum(file.stat().st_size for file in every_file(folder))}
            print(f"          {archive.name}: {archive.stat().st_size / 1e6:.2f} MB", flush=True)
            self.crates.append(archive)
        shutil.copyfile(self.package / "release.txt", self.out / "release.txt")

    def publish_here(self):
        """Give the public repository on this Mac its next commit."""
        self.commit = write_public(self.tree, self.public, self.version, self.names)

    def inspect(self):
        """Look through every file as it was packed."""
        look = inspect.Look(inspect.people(), inspect.owner_only())
        wrong = self.wrong
        wrong += inspect.differences("the copy of the source", self.frozen, sums(self.tree))
        wrong += look.folder(self.tree) + inspect.the_pages(self.tree, self.names.engine)
        engine, starter = self.crates
        listed = {"release.txt": hashlib.sha256((self.package / "release.txt").read_bytes()).hexdigest()}
        wrong += inspect.the_size(engine) + inspect.the_crate(look, engine, {**self.in_crate, **listed})
        wrong += [f"{engine.name} has {name}, which is not so in the public repository" for name in not_as_frozen(self.in_crate, self.frozen)]
        wrong += inspect.the_crate(look, starter, below(self.frozen, "crates/thrum-start"))
        for name, wanted in self.wanted.items():
            wrong += inspect.the_archive(look, self.downloads / name, wanted, [self.source, self.env["CARGO_HOME"]] if "-ship" in name else [])
            if name.endswith(".zst"):
                wrong += inspect.the_parts(name, wanted)
        wrong += self.look_at_notices()
        wrong += advisories(self.tree, self.trial)
        wrong += inspect.the_commits(self.public, look, self.names.author)
        wrong += inspect.differences("the public repository", self.frozen, sums(self.public))
        if wrong:
            raise Refused("this must not go out:\n  " + "\n  ".join(wrong))

    def look_at_notices(self):
        self.works = ported.works(ROOT)
        wrong, self.notices = ported.absent(self.works, self.tree), {}
        for name, wanted in self.wanted.items():
            if "-macros" in name or "-tool-source" in name:
                continue
            file = next((file for file in wanted if Path(file).name == "licences.txt"), None)
            if not file:
                wrong.append(f"{name} has no notices at all")
                continue
            with inspect.opened(self.downloads / name) as files:
                text = next(data for found, data in files if found == file).decode()
            if "-tool-" in name:
                holds, own = self.tool_holds
            else:
                holds, own = of_others(needed(self.source, "thrum-game", *self.features(name), self.env), self.source)
            self.notices[name] = len(holds)
            wrong += inspect.the_notices(name, text, holds) + ported.lost(self.works, name, text, own)
        return wrong

    def features(self, name):
        """What an engine in the downloads was compiled with, which its own list of crates says for the Mac."""
        kind = name.removeprefix(f"thrum-{self.version}-").removesuffix(".tar.zst")
        target, stage = re.fullmatch(r"(.+?)-(dev|ship(?:-flat|-indoor|-weather|-water)?)", kind).groups()
        features = ["multiplayer", "play", "ui", "sound", "pinned-metal"]
        if stage == "ship-flat":
            features = ["multiplayer", "interface", "sound"]
        if stage in ("dev", "ship", "ship-weather"):
            features.append("weather")
        if stage in ("dev", "ship", "ship-water"):
            features.append("water")
        features += ["dev"] if stage == "dev" else []
        return ["--no-default-features", "--features", ",".join(features)], target


def write_public(tree, public, version, names):
    """Make the public repository what was frozen, in a commit that shows one name and one address that nobody can write to."""
    who, where = names.author.rsplit(" <", 1)
    # Nothing of this person's own settings gets into it, such as a mail address or a signature.
    env = {**os.environ, "GIT_CONFIG_GLOBAL": "/dev/null", "GIT_CONFIG_SYSTEM": "/dev/null", "TZ": "UTC",
           "GIT_AUTHOR_NAME": who, "GIT_AUTHOR_EMAIL": where[:-1], "GIT_COMMITTER_NAME": who, "GIT_COMMITTER_EMAIL": where[:-1]}
    git = lambda *words: run(["git", "-C", public, *words], ROOT, env).strip()
    if not (public / ".git").is_dir():
        public.mkdir(parents=True, exist_ok=True)
        git("init", "--quiet", "--initial-branch", "main")
    tag = f"v{version}"
    if tag in git("tag").split():
        if git("rev-parse", f"{tag}^{{commit}}") != git("rev-parse", "HEAD"):
            raise Refused(f"{public} has {tag} already, and a later release after it")
        # Made here before and not sent: this one takes its place.
        git("tag", "--delete", tag)
        if git("rev-list", "--count", "HEAD") == "1":
            git("update-ref", "-d", "HEAD")
        else:
            git("reset", "--quiet", "--soft", "HEAD~1")
    for old in public.iterdir():
        if old.name != ".git":
            shutil.rmtree(old) if old.is_dir() and not old.is_symlink() else old.unlink()
    shutil.copytree(tree, public, symlinks=True, dirs_exist_ok=True)
    git("add", "--all", "--force")
    said = section((tree / "CHANGELOG.md").read_text(), version) or ""
    opening = said.split("\n- ")[0].split("\n\n")[0].strip()
    git("commit", "--quiet", "--message", f"Thrum {version}", *(["--message", opening] if opening and not opening.startswith("-") else []))
    git("tag", tag)
    return git("rev-parse", "HEAD")


def main():
    parser = argparse.ArgumentParser(prog="./dev release", description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("version", help="three numbers, as in 0.2.0")
    parser.add_argument("--trial", action="store_true", help="show that a release can be made, from any checkout; it cannot be published")
    parser.add_argument("--again", action="store_true", help="compile only what changed since the last run")
    parser.add_argument("--only", choices=["mac", "web", "ios", "all"], default="all",
                        help="engines of a trial for the Mac and no more than that, which is quicker")
    parser.add_argument("--to", type=Path, help="the folder for everything it makes, in place of release or, for a trial, release/trial")
    parser.add_argument("--untried", action="store_true", help="of a trial, leave out the empty account")
    options = parser.parse_args()
    options.to = (options.to or ROOT / "release" / ("trial" if options.trial else "")).resolve()
    if not options.trial and (options.only != "all" or options.untried):
        parser.error("--only and --untried are for a trial")
    try:
        names = Names()
        if wrong := not_ready(options.version, names, options.trial, options.to / "public"):
            raise Refused("there is no release yet:\n  " + "\n  ".join(wrong))
        with alone(WORK):
            if not options.trial:
                print("every test, once more: ./dev check-all", flush=True)
                if subprocess.run([ROOT / "dev", "check-all"], cwd=ROOT).returncode:
                    raise Refused("./dev check-all does not pass")
            if not options.again:
                for old in WORK.glob("*"):
                    shutil.rmtree(old, ignore_errors=True) if old.is_dir() else old.unlink()
            WORK.mkdir(exist_ok=True)
            release = Release(options, names).make()
            with release.record.step("write the public repository"):
                release.publish_here()
            with release.record.step("look through every file"):
                release.inspect()
            tried = None
            if not options.untried:
                import sdk_arrival
                tried = sdk_arrival.everything(release)
            print(f"\n{page.write(release, tried)}")
    except Refused as why:
        sys.exit(f"\n./dev release: {why}")


if __name__ == "__main__":
    main()
