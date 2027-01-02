#!/usr/bin/env python3
"""Play a person who installs a release of Thrum, from an empty account on this Mac, with the files that would go out.

    ./dev release 0.2.0 --trial                             # makes the files and plays every case
    python3 scripts/sdk_arrival.py release/0.2.0 start      # one case, on files that are there

    publish     the owner's own commands, against a registry on this Mac
    start       from nothing at all, not even Rust, to a picture
    templates   every template drawn, checked, tested and read by an editor
    rule        a rule saved while the game runs
    export      the game as an app, with nothing of this Mac in it
    web         games in Chrome, one with music and one that talks to the browser itself
    phone       a game with music on the iPhone simulator, and its Xcode project
    versions    forward to this release and back with no network, with a save
    faults      a damaged file, a stopped download, a full disk
    source      an engine compiled here, for another Rust

A case that draws takes its turn on the device by itself."""

import argparse
import json
import math
import os
from pathlib import Path
import re
import shutil
import signal
import struct
import subprocess
import sys
import tempfile
import time
import wave

import device_lock
import ported
import rust_analyzer
from rust_compiler import CHANNEL
from sdk_account import COMPUTER, OTHER, own_rustup, person, say, turn
from sdk_mcp import Mcp
from sdk_publish_registry import serve
from sdk_release_source import ROOT, VERSION, Names, Refused, alone, run

TEMPLATES = ["2d", "platformer", "top-down", "3d", "3d-empty", "first-person", "stealth", "multiplayer", "soundscape"]
# No network at all, whichever program asks for it.
OFFLINE = {"THRUM_DOWNLOADS": "/nowhere", "CARGO_HTTP_PROXY": "http://127.0.0.1:9", "https_proxy": "http://127.0.0.1:9",
           "RUSTUP_DIST_SERVER": "http://127.0.0.1:9"}


class Arrival:
    """One release, the ones before it, and what came of trying it."""

    def __init__(self, folder, work):
        self.folder, self.work, self.names = folder, work, Names()
        self.version = re.match(r"engine (.+)", (folder / "release.txt").read_text())[1]
        numbers = lambda release: tuple(map(int, release.name.split(".")))
        others = [release for release in folder.parent.iterdir() if VERSION.fullmatch(release.name) and (release / "release.txt").is_file()]
        self.before = max((release for release in others if numbers(release) < numbers(folder)), key=numbers, default=None)
        self.has = {line.split()[1] for line in (folder / "release.txt").read_text().splitlines() if line.startswith("part ")}
        self.rows = []

    def told(self, what, came, seconds=None):
        """Put something that worked on the page."""
        load = f"{os.getloadavg()[0]:.0f}"
        self.rows.append({"what": what, "came": came, "seconds": seconds, "load": load})
        say(f"{what}: {came}" + (f"  {seconds:.1f} s" if seconds is not None else ""))

    def person(self, **options):
        return person([self.folder], self.work / "accounts", **options)

    @property
    def install(self):
        return f"cargo install {self.names.starter}"

    def installed(self, account):
        """The command is there, however this person came by it."""
        if not (account.home / ".cargo/bin/thrum").is_file():
            account.type(self.install)

    def new(self, account, name, template="2d"):
        """A new game, whose picture waits until a drawing turn draws it."""
        self.installed(account)
        with turn("gpu"):
            account.type(f"thrum new {name} --template {template}")
        return account.home / name


def no_engine_compiled(account, version, *games):
    """Nothing here compiled any crate of the engine."""
    assert not (account.thrum / version / "built").exists()
    for game in games:
        made = [file.name for file in (game / "target").rglob("lib*.rlib")]
        assert not [name for name in made if "thrum_" in name or "wgpu" in name], made


def publish(arrival):
    """The owner's commands, with a registry and a repository on this Mac in place of the real ones."""
    names, version = arrival.names, arrival.version
    work = arrival.work / "publish"
    shutil.rmtree(work, ignore_errors=True)
    taken = work / "taken"
    taken.mkdir(parents=True)
    cargo_home = Path(os.environ.get("CARGO_HOME", Path.home() / ".cargo"))
    with serve(cargo_home, [taken], takes=taken) as address:
        env = {"HOME": str(work), "CARGO_HOME": str(work / ".cargo"), "RUSTUP_HOME": str(own_rustup()), "PATH": os.environ["PATH"],
               "CARGO_REGISTRIES_LOOPBACK_INDEX": f"{address}/package/", "CARGO_REGISTRIES_LOOPBACK_TOKEN": "a-token-of-nobody"}
        started = time.time()
        for name in (names.engine, names.starter):
            line = ["cargo", "publish", "--no-verify", "--registry", "loopback", "--manifest-path", arrival.folder / "crates" / name / "Cargo.toml"]
            run(line, work, env)
            sent, here = taken / f"{name}-{version}.crate", arrival.folder / f"{name}-{version}.crate"
            assert sent.read_bytes() == here.read_bytes(), f"Cargo sends another {name} than the one that was looked through"
        arrival.told("`cargo publish` for the two crates, to a registry on this Mac", "byte for byte the ones that were looked through",
                     time.time() - started)
    # Sent as it will be, with a remote that is a folder.
    remote = work / "public.git"
    run(["git", "init", "--quiet", "--bare", "--initial-branch", "main", remote], work)
    public = arrival.folder.parent / "public"
    run(["git", "-C", public, "push", "--quiet", remote, "main", f"v{version}"], work)
    run(["git", "clone", "--quiet", remote, work / "clone"], work)
    arrival.told("`git push` of the public repository, to a folder", f"cloned again, it has {run(['git', '-C', work / 'clone', 'rev-list', '--count', 'HEAD'], work).strip()} commits")
    shutil.rmtree(work)


def start(arrival, account):
    """From nothing to a picture, and what a person does next."""
    version, downloads = arrival.version, account.downloads
    account.type(arrival.install)
    arrival.told(f"`{arrival.install}`, with no right Rust here yet", "the command is there", account.took)
    # Timed with the GPU to itself: this is the time that a newcomer waits.
    with turn("gpu", timed=True):
        started = time.time()
        account.type("thrum new starboard")
    game = account.home / "starboard"
    picture = game / "target/first.png"
    drawn = picture.stat().st_mtime
    engine = next(when for name, when in downloads.sent.items() if name.endswith("-dev.tar.zst"))
    last = max([engine, *(when for name, when in downloads.sent.items() if name.startswith("rust/"))])
    fetched = [name for name in downloads.sent if not name.startswith("rust/")]
    arrival.told("`thrum new starboard`", f"Rust, the tool and the engine came, and a picture is drawn {drawn - last:.1f} s after the last byte", drawn - started)
    kept = arrival.folder / "first.png"
    shutil.copy(picture, kept)
    size = sum((arrival.folder / "downloads" / name).stat().st_size for name in fetched if "ship" not in name)
    say(f"fetched for it: {size / 1e6:.0f} MB, {drawn - engine:.1f} s after the engine's last byte")
    account.type("thrum check", game)
    arrival.told("`thrum check`", "no mistake", account.took)
    account.type("cargo test --quiet", game)
    arrival.told("`cargo test`, the first", "passes", account.took)
    # The engine for players came by itself meanwhile, or comes now.
    account.type("thrum get", game)
    account.type("cargo build --release --quiet", game)
    arrival.told("`cargo build --release`", "links the engine for players", account.took)
    with turn("gpu"):
        account.type("thrum new second --template 3d", **OFFLINE)
        took = account.took
    account.type("thrum check", account.home / "second", **OFFLINE)
    no_engine_compiled(account, version, game, account.home / "second")
    arrival.told("`thrum new second --template 3d`, with no network", "drawn and checked, and no crate of the engine was compiled for either game", took)


def analyzer():
    return own_rustup() / "toolchains" / f"{CHANNEL}-{COMPUTER}" / "bin/rust-analyzer"


def nothing_wrong(account, game):
    """rust-analyzer reads the whole game and finds no mistake."""
    said = account.type(f"{analyzer()} diagnostics .", game)
    assert "scan complete" in said and "\nat crate" not in said, said


def templates(arrival, account):
    """Every template is a game that works, and an editor knows the engine in it and after `cargo add`."""
    if not analyzer().is_file():
        raise SystemExit(f"rust-analyzer is not here: rustup component add rust-analyzer --toolchain {CHANNEL}")
    arrival.installed(account)
    names = [f"game-{template}" for template in TEMPLATES]
    pictures = arrival.folder / "templates"
    pictures.mkdir(exist_ok=True)
    started = time.time()
    with turn("gpu"):
        for template, name in zip(TEMPLATES, names):
            account.type(f"thrum new {name} --template {template}")
            shutil.copy(account.home / name / "target/first.png", pictures / f"{template}.png")
    arrival.told(f"`thrum new` for each of the {len(names)} templates", "each has a picture", time.time() - started)
    started = time.time()
    for name in names:
        account.type("thrum check", account.home / name)
        account.type("cargo test --quiet", account.home / name)
    arrival.told("`thrum check` and `cargo test` in each", "all pass", time.time() - started)
    for name in names:
        nothing_wrong(account, account.home / name)
    arrival.told("an editor's rust-analyzer in each", "reads the whole game and marks nothing")
    in_an_editor(account, arrival.version, account.home / "game-2d")
    arrival.told("an editor, with a mistake saved and a crate added", "it shows the mistake, and explains the engine's items and the crate's")
    no_engine_compiled(account, arrival.version, *(account.home / name for name in names))
    for name in names[1:]:
        shutil.rmtree(account.home / name)


def in_an_editor(account, version, game):
    """What somebody sees who opens a game, makes a mistake and adds two crates."""
    whole_game = (game / "src/lib.rs").read_text()
    (game / "src/lib.rs").write_text(whole_game + "\npub fn wrong() -> u32 {\n    \"word\"\n}\n")
    assert "expected u32" in account.type(f"{analyzer()} diagnostics .", game, fails=True)
    (game / "src/lib.rs").write_text(whole_game)
    # Not every crate of a game uses the engine.
    lib, rules, tables = "src/lib.rs", "src/rules.rs", "tables/src/lib.rs"
    (game / tables).parent.mkdir(parents=True)
    (game / tables).write_text("pub fn springs() -> u8 {\n    7\n}\n")
    (game / "tables/Cargo.toml").write_text('[package]\nname = "tables"\nversion = "0.1.0"\nedition = "2024"\n')
    account.type("cargo add --path tables", game)
    account.type("thrum check", game)
    with rust_analyzer.Editor(analyzer(), game, account.env) as open_game:
        for name in (lib, rules, tables):
            open_game.open(name)
        open_game.wait(lambda: open_game.settled, 120, "a game that is read")

        def knows_the_engine():
            explained, place = open_game.explains(rules, "Sprite::"), open_game.opens(rules, "Sprite::")
            assert "pub struct Sprite" in explained and "---" in explained, explained
            assert place.startswith(f"{account.thrum.resolve()}/{version}/source/crates/thrum-game/"), place
            return explained.split("---")[-1].strip().splitlines()[0], place
        say("Sprite is explained and opened: {}  {}".format(*knows_the_engine()))

        for name, right, wrong in [(lib, "Color::", "Colour::"), (tables, "7", '"seven"')]:
            text = (game / name).read_text()
            started = time.time()
            open_game.save(name, text.replace(right, wrong))
            open_game.wait(lambda: open_game.mistakes(name, "rustc"), 120, "the compiler's words")
            say(f"a mistake saved in {name} shows after {time.time() - started:.1f} s: "
                f"{open_game.mistakes(name, 'rustc')[0]!r}")
            open_game.save(name, text)
            open_game.wait(lambda: not open_game.mistakes(name, "rustc"), 120, "no mistake")
        text = (game / lib).read_text()

        account.type("cargo add serde --features derive", game)
        account.type("cargo add rand", game)
        started = time.time()
        open_game.save(lib, text + "\n#[derive(serde::Serialize)]\npub struct Note {\n    pub text: String,\n}\n\n"
                       "pub fn dice() -> u32 {\n    rand::random_range(1..=6)\n}\n")
        described = game / "rust-project.json"
        seen = [described.stat().st_mtime]

        def watched(ready):
            """What an editor's watcher does beside it: it tells of the description that was written."""
            def look():
                written = described.stat().st_mtime
                if written != seen[0]:
                    seen[0] = written
                    open_game.changed(described.name)
                return ready()
            return look
        open_game.wait(watched(lambda: "/rand-" in open_game.opens(lib, "random_range")), 120, "the added crate")
        say(f"an added crate is known {time.time() - started:.1f} s after the save")
        open_game.wait(watched(lambda: '"macros"' in described.read_text()), 300, "the added crate's macros")
        say(f"and its macros after {time.time() - started:.1f} s")
        knows_the_engine()
    nothing_wrong(account, game)
    no_engine_compiled(account, version, game)

class Playing:
    """An agent's session with a game, through `thrum mcp`."""

    def __init__(self, account, game, target="offscreen", **start):
        self.transcript = (game / "target/mcp.jsonl").open("w")
        self.process = subprocess.Popen(["thrum", "mcp"], cwd=game, env=account.env, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                        stderr=(game / "target/mcp.log").open("w"), start_new_session=True)
        self.mcp = Mcp(self.process, self.transcript)
        self.start = {"target": target, **start}

    def __enter__(self):
        try:
            self.mcp.request("initialize", {"protocolVersion": "2025-11-25", "capabilities": {}, "clientInfo": {"name": "arrival", "version": "1"}})
            self.mcp.request("notifications/initialized", notify=True)
            self.mcp.tool("start", **self.start)
        except BaseException:
            self.__exit__()
            raise
        return self.mcp.tool

    def __exit__(self, *_):
        self.process.stdin.close()
        try:
            self.process.wait(timeout=20)
        except subprocess.TimeoutExpired:
            os.killpg(self.process.pid, signal.SIGKILL)
        self.transcript.close()


def ship(tool):
    """Where the 2D template's ship is, after half a second of steering to the right."""
    entity = tool("entities", group={"by": "component", "name": "Transform2d"}, components=["Transform2d"], limit=1)["result"][0]["entity"]
    tool("edit", operation="component", entity=entity, name="Transform2d", field=["position", "x"], value=0)
    tool("input", seat=0, map="Pilot", field="steer", edit={"kind": "steer", "x": 1}, ticks=30)
    tool("time", operation="step", ticks=30)
    return tool("entity", entity=entity, components=["Transform2d"])["result"]["components"]["Transform2d"]["position"]["x"]


def rule(arrival, account):
    """A rule changes in a game that runs, and the game goes on from where it was."""
    game = arrival.new(account, "steered")
    rules = game / "src/rules.rs"
    with turn("gpu"), Playing(account, game) as tool:
        before = ship(tool)
        text = rules.read_text()
        assert "Num::from(9)" in text
        rules.write_text(text.replace("Num::from(9)", "Num::from(3)"))
        started = time.time()
        said = tool("reload")
        took = time.time() - started
        after = ship(tool)
    assert 4 < before < 5 and 1.2 < after < 1.8, (before, after, said)
    arrival.told("a rule saved while the game runs", f"the ship then goes {after:.1f} m in half a second in place of {before:.1f}", took)


def export(arrival, account):
    """An app that names no folder of this Mac and carries everybody's notices."""
    game = arrival.new(account, "sent")
    account.type("thrum get", game)
    account.type("thrum export --mac", game)
    apps = list((game / "export").rglob("*.app"))
    nothing_of_this_mac(game / "export")
    size = sum(file.stat().st_size for file in apps[0].rglob("*") if file.is_file())
    arrival.told("`thrum export --mac`", f"an app of {size / 1e6:.0f} MB with {notices(apps[0])} notices in it, which names no folder of this Mac", account.took)


def nothing_of_this_mac(folder):
    for file in folder.rglob("*"):
        named = file.is_file() and re.search(rb"/(Users|private/tmp)/[^/\0]+/[^\0]{0,80}", file.read_bytes())
        assert not named, f"{file} names a folder of this Mac: {named[0]}"


def notices(folder):
    """How many packages the notices of an exported game name. Those of work inside the engine's own crates are there too."""
    text = next(folder.rglob("licences.txt")).read_text()
    lost = [work["of"] for work in ported.works(ROOT) if work["line"] not in text]
    assert not lost, f"{folder} has no notice for {lost}"
    return len(re.findall(r"(?m)^[\w-]+ \d+\.\d+\.\d+[^\s:]*: \S", text))


def with_music(arrival, account, name):
    """The 2D template with a piece of music, and the very serde that the engine uses."""
    game = arrival.new(account, name)
    lock = next((account.thrum / arrival.version / "source").glob("Cargo.lock"), None)
    lock = lock.read_text() if lock else (ROOT / "Cargo.lock").read_text()
    serde = re.search(r'name = "serde"\nversion = "([\d.]+)"', lock)[1]
    account.type(f"cargo add serde@={serde} --features derive", game)
    music = game / "assets/music"
    music.mkdir(parents=True)
    with wave.open(str(music / "dusk.wav"), "wb") as sound:
        sound.setnchannels(1)
        sound.setsampwidth(2)
        sound.setframerate(48000)
        sound.writeframes(b"".join(struct.pack("<h", round(9000 * math.sin(at * math.tau * 330 / 48000))) for at in range(48000 * 2)))
    (music / "dusk.music.ron").write_text("Music(loop_from: 0.0)\n")
    lib = game / "src/lib.rs"
    text = lib.read_text()
    lib.write_text(text.replace("fn play(scene: &mut Scene) {", "fn play(scene: &mut Scene) {\n    scene.each_frame(|mut music: Screen<'_, Music>| music.track = art::music::DUSK);")
                   + "\n#[derive(serde::Serialize, serde::Deserialize)]\npub struct Note {\n    pub text: String,\n}\n")
    account.type("thrum check --cook", game)
    return game


def web(arrival, account):
    """Games in a Chrome without a window, as `thrum export --web` leaves them, and one that runs from its folder."""
    arrival.installed(account)
    flat, solid = arrival.new(account, "page-2d"), arrival.new(account, "page-3d", "3d")
    account.type("thrum export --web", flat)
    arrival.told("`thrum export --web`, the first", "Rust's part for the browser and the engine for Chrome came, and the page is there", account.took)
    account.type("thrum export --web", solid)
    page = lambda game: next((game / "export").rglob("index.html")).parent
    module = max(page(solid).rglob("*.wasm"), key=lambda file: file.stat().st_size)
    packed = len(subprocess.run(["brotli", "-c", module], capture_output=True).stdout) if shutil.which("brotli") else 0
    arrival.told("`thrum export --web` of the 3D template", f"{module.stat().st_size / 1e6:.1f} MB of WebAssembly" + (f", {packed / 1e6:.1f} after brotli" if packed else "")
                 + f", with {notices(page(solid))} notices", account.took)
    music = with_music(arrival, account, "page-music")
    account.type("thrum export --web", music)
    no_engine_compiled(account, arrival.version, flat, solid, music)
    browser = arrival.new(account, "page-browser")
    account.type("cargo add js-sys", browser)
    lib = browser / "src/lib.rs"
    lib.write_text(lib.read_text().replace("pub fn game() -> Game {", """pub fn game() -> Game {
    #[cfg(target_arch = "wasm32")]
    js_sys::Reflect::set(&js_sys::global(), &"toldByTheGame".into(), &42.into()).expect("the page takes a word");"""))
    account.type("thrum export --web", browser)
    arrival.told("`thrum export --web` of a game that uses `js-sys`", "the engine is compiled from its source this once, in one graph with the game", account.took)
    for game in (flat, solid, music, browser):
        nothing_of_this_mac(page(game))
    work = arrival.work / "pages"
    shutil.rmtree(work, ignore_errors=True)
    work.mkdir(parents=True)
    pages = [str(part) for kind, game in [("2d", flat), ("3d", solid), ("music", music), ("browser", browser)] for part in (kind, page(game))]
    account.type("thrum get web", flat)
    with turn("gpu", "chrome"):
        started = time.time()
        said = run(["node", ROOT / "scripts/exported_pages.mjs", work, *pages], ROOT)
        took = time.time() - started
        for line in said.strip().splitlines():
            kind, came = line.split(": ", 1)
            arrival.told(f"the page of the {kind} game in Chrome", came)
        say(f"four pages in {took:.0f} s")
        with Playing(account, flat, "chrome-webgpu") as tool:
            went = ship(tool)
    assert 4 < went < 5, went
    for picture in work.glob("*.png"):
        shutil.copy(picture, arrival.folder / f"chrome-{picture.name}")
    arrival.told("the game run from its folder, in Chrome, by an agent", f"it steers the ship {went:.1f} m")


def phone(arrival, account):
    """A game with music on the iPhone simulator, and its Xcode project built."""
    game = with_music(arrival, account, "pocket")
    said = account.type("thrum run --ios", game, fails=True, THRUM_IOS_DEVICE="none")
    arrival.told("`thrum run --ios`, the first", "Rust's part for the iPhone and the engine for the simulator came, and the app is built", account.took)
    folder = arrival.work / "phone"
    shutil.rmtree(folder, ignore_errors=True)
    folder.mkdir(parents=True)
    work = [sys.executable, ROOT / "scripts/sdk_arrival_phone.py", game, folder]
    done = subprocess.run(device_lock.wrap("simulator", work, 7200), cwd=ROOT, env={**account.env, "ACCOUNT_PATH": account.env["PATH"], "PATH": os.environ["PATH"]},
                          text=True, stdout=subprocess.PIPE)
    if done.returncode:
        raise SystemExit(f"the simulator: {done.returncode}\n{done.stdout}\n{said}")
    came = json.loads(done.stdout.splitlines()[-1])
    shutil.copy(folder / "phone.png", arrival.folder / "phone.png")
    arrival.told("the game on the iPhone simulator", came["came"], came["seconds"])
    account.type("thrum export --ios", game)
    took = account.took
    project = next((game / "export").rglob("*.xcodeproj"))
    nothing_of_this_mac(project.parent)
    record = json.loads((project.parent / ".thrum-export.json").read_text())
    started = time.time()
    made = subprocess.run(["xcodebuild", "-project", project, "-target", record["scheme"], "-sdk", "iphonesimulator", "-configuration", "Release",
                           # It asks macOS which files changed, and a busy Mac takes minutes to say.
                           "SDK_STAT_CACHE_ENABLE=NO", f"SYMROOT={folder / 'xcode'}", "build"], cwd=project.parent, text=True, capture_output=True)
    assert "** BUILD SUCCEEDED **" in made.stdout, made.stdout[-4000:]
    arrival.told("`thrum export --ios`, and Xcode builds the project", f"with {notices(project.parent)} notices; Xcode took {time.time() - started:.0f} s", took)
    no_engine_compiled(account, arrival.version, game)
    shutil.rmtree(folder)


# A game that counts its starts, and keeps the count as a player's progress is kept.
COUNTS = """// A game that counts how often it was started.

mod rules;

use thrum::prelude::*;

pub fn game() -> Game {
    Game::new("Counts")
        .add(rules_module!(crate::rules))
        .saved::<rules::Starts>(Slot::new("starts"))
        .scene(|scene: &mut Scene| scene.rules(rules::count))
}
"""
COUNT = """use thrum::prelude::*;

#[derive(Save, Default)]
pub(crate) struct Starts {
    pub(crate) number: u32,
}

pub(crate) fn count(tick: Tick, mut starts: ResMut<'_, Starts>) {
    if tick.number() == Tick::test(1).number() {
        starts.number += 1;
    }
}
"""


def versions(arrival, account, folders):
    """A game goes from the release before to this one by its line, and back with no network, and its save lives."""
    old, new, engine = arrival.before.name, arrival.version, arrival.names.engine
    game = arrival.new(account, "travels")
    manifest = game / "Cargo.toml"
    line = re.search(rf'(?m)^{engine} = "={re.escape(old)}"$', manifest.read_text())
    assert line, manifest.read_text()
    (game / "src/lib.rs").write_text(COUNTS)
    (game / "src/rules.rs").write_text(COUNT)
    account.type("thrum check --cook", game)

    def starts():
        """Start the game once, and read how often it was started."""
        kept, began = game / "saves/starts.save", time.time()
        with turn("gpu"), Playing(account, game, slots="saves") as tool:
            tool("time", operation="step", ticks=5)
            # The game writes beside its ticks, and an agent's session that ends does not wait for it.
            while not (kept.is_file() and kept.stat().st_mtime >= began - 1):
                assert time.time() < began + 120, "the game never wrote its save"
                time.sleep(0.1)
            return tool("resource", name="Starts")["result"]["number"]

    def move(version, first, **env):
        """Change the line, and give a command that knows nothing of the game's art before the one that checks it. A plain
        Cargo may refuse the art of the other version."""
        manifest.write_text(re.sub(rf'(?m)^{engine} = "=.*"$', f'{engine} = "={version}"', manifest.read_text()))
        said = account.type(f"{first} || true", game, **env)
        took = account.took
        said += account.type("thrum check", game, **env)
        print(said)
        assert f'version = "{version}"' in (game / "Cargo.lock").read_text()
        art = (game / "src/art.rs").read_text().splitlines()[0]
        assert art == f"//! Generated by thrum {version}.", art
        assert "this game goes " in said, "nobody said what changed"
        return took + account.took

    assert starts() == 1
    folders.append(arrival.folder)
    took = move(new, "thrum get")
    arrival.told(f"a game of {old}, with `{engine} = \"={new}\"` in its line, then `thrum get` and `thrum check`",
                 "the new tool and engine came, it names what changed, the game's art is written anew, and the game is checked", took)
    # The engine for a game's tests and its picture is the new one.
    assert starts() == 2
    beside = arrival.new(account, "beside")
    made = re.search(rf'(?m)^{engine} = "=(.*)"$', (beside / "Cargo.toml").read_text())[1]
    took = move(old, "cargo build --quiet", **OFFLINE)
    arrival.told(f"back to {old} by the same line, with no network and a plain `cargo build` first", "checked with the old tool and engine, which are still here", took)
    assert starts() == 3
    arrival.told("the save of that game", f"written by {old}, then {new}, then {old} again, it has counted three starts")
    account.type("thrum check", beside, **OFFLINE)
    said = account.type("thrum get", game, **OFFLINE)
    print(said)
    arrival.told(f"beside it a new game, made with {made}", f"both are checked with no network, and `~/.thrum` has {account.has()}")
    account.type("cargo test --quiet", beside, **OFFLINE)
    no_engine_compiled(account, old, game)
    no_engine_compiled(account, new, beside)


def whole(account, version):
    """What is in the version's folder is whole, and what was on its way is gone."""
    folder = account.thrum / version
    parts = sorted(path.name for path in (folder / "parts").iterdir()) if (folder / "parts").is_dir() else []
    coming = [path.name for path in (folder / "incoming").iterdir() if path.is_dir()]
    return parts, coming


def faults(arrival):
    """Whatever goes wrong on the way leaves nothing half there, and says what it was."""
    computer, version = f"{COMPUTER}-dev", arrival.version
    with arrival.person() as account:
        downloads = account.downloads
        arrival.installed(account)
        for name, file in [("tool", "-tool-"), ("macros", "-dev-macros."), ("dev", "-dev.")]:
            for fault, words in [("damaged", "is not what"), ("stopped", "could not download")]:
                downloads.fault = (file, fault)
                said = account.type(f"thrum new {name}-{fault}", fails=True)
                assert words in said, said
                assert whole(account, version) == ([], []), whole(account, version)
                assert name != "tool" or not (account.thrum / version / "tool").exists()
                print(said)
            downloads.fault = None
        # Killed in the middle, it leaves what the next command sweeps away.
        downloads.fault = ("-dev.", "stopped")
        game = account.home / "dev-stopped"
        running = subprocess.Popen(["thrum", "check"], cwd=game, env=account.env, stderr=subprocess.DEVNULL)
        coming = account.thrum / version / "incoming" / computer
        while not coming.is_dir():
            time.sleep(0.01)
        running.kill()
        running.wait()
        say(f"killed in the middle: {whole(account, version)}")
        assert whole(account, version)[0] == []
        downloads.fault = None
        account.type("thrum check", game)
        assert whole(account, version) == ([computer], []), whole(account, version)
        arrival.told("a damaged and a stopped download of each kind, and a command killed in the middle", "each is refused with its reason, nothing half there is used, and the next command brings it whole")
    disk = Path(tempfile.mkdtemp(prefix="thrum-disk-", dir="/private/tmp"))
    try:
        subprocess.run(["hdiutil", "create", "-quiet", "-size", "400m", "-fs", "APFS", "-volname", "small", disk / "small.dmg"], check=True)
        subprocess.run(["hdiutil", "attach", "-quiet", "-nobrowse", "-mountpoint", disk / "small", disk / "small.dmg"], check=True)
        with arrival.person(extra={"THRUM_HOME": str(disk / "small/thrum")}) as account:
            arrival.installed(account)
            said = account.type("thrum new cramped", fails=True)
            assert whole(account, version) == ([], []), whole(account, version)
            print(said)
            arrival.told("a disk that is full", "refused, and nothing half installed")
    finally:
        subprocess.run(["hdiutil", "detach", "-quiet", "-force", disk / "small"], check=False)
        shutil.rmtree(disk)


def source(arrival):
    """Without a compiled engine for this Rust, Cargo says what to write, and that compiles one for every game."""
    with arrival.person(other=True) as account:
        account.type(arrival.install)
        account.type("thrum new starboard", THRUM_BUILD="source")
        game = account.home / "starboard"
        assert not whole(account, arrival.version)[0], "an engine arrived that nobody asked for"
        toolchain = (game / "rust-toolchain.toml").read_text().replace(CHANNEL, OTHER)
        (game / "rust-toolchain.toml").write_text(re.sub(r"components = .*\n", "", toolchain))
        said = account.type("cargo build", game, fails=True)
        print(said)
        assert "THRUM_BUILD=source" in said
        print(account.type("thrum check", game, fails=True))
        account.type("cargo build", game, THRUM_BUILD="source")
        took = account.took
        account.type("cargo test --quiet", game)
        account.type("thrum check", game)
        arrival.told(f"a game that asks for Rust {OTHER}, for which no engine is compiled", "`cargo build` says to write THRUM_BUILD=source, and that compiles one here", took)


# One person does these one after another, in the account that the first case leaves.
ONE_PERSON = [start, templates, rule, export, web, phone]
ALONE = [publish, faults, source]


def travel(arrival):
    if not arrival.before:
        arrival.told("the release before moved here and back", "not tried: this Mac has no earlier release")
        return
    folders = [arrival.before]
    with person(folders, arrival.work / "accounts") as account:
        versions(arrival, account, folders)


def everything(release):
    """Every case for a new release, for the page that it ends with."""
    arrival = Arrival(release.out, release.work)
    publish(arrival)
    cases = [case for case in ONE_PERSON if not (case is web and not any("wasm32" in part for part in arrival.has)
                                                 or case is phone and not any("ios" in part for part in arrival.has))]
    with arrival.person(other=True) as account:
        for case in cases:
            case(arrival, account)
        say(f"~/.thrum has {account.has()}")
    travel(arrival)
    faults(arrival)
    source(arrival)
    return arrival.rows


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("release", type=Path, help="the folder that ./dev release made")
    parser.add_argument("cases", nargs="+", choices=[case.__name__ for case in [*ALONE, *ONE_PERSON, versions]])
    parser.add_argument("--work", type=Path, default=Path("/private/tmp/thrum-release"), help="where the accounts are for a while")
    options = parser.parse_args()
    # Stopped, it still deletes the account.
    signal.signal(signal.SIGTERM, lambda *_: sys.exit(143))
    with alone(options.work):
        arrival = Arrival(options.release.resolve(), options.work)
        for case in ALONE:
            if case.__name__ in options.cases:
                case(arrival)
        if "versions" in options.cases:
            travel(arrival)
        if cases := [case for case in ONE_PERSON if case.__name__ in options.cases]:
            with arrival.person(other=start in cases) as account:
                for case in cases:
                    case(arrival, account)
    print("\n" + json.dumps(arrival.rows, indent=1), file=sys.stderr)


if __name__ == "__main__":
    try:
        main()
    except Refused as why:
        sys.exit(f"sdk_arrival.py: {why}")
