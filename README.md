# Thrum

Thrum is a game engine in Rust, for 2D and 3D, that an AI agent can use as well as you can. An agent finds what the engine
offers by asking, writes the rules, plays the game, looks at it, listens to it, and can say which line of Rust drew a pixel.
You see each change in the running game about a second after it is saved.

**[Play its games in Chrome](https://thrum-engine.github.io)**, and see what we are building, why, and how far it is.

![The game that `thrum new --template 3d` makes: a cloaked figure before stairs, towers and the sea](tests/fixtures/pictures/template-3d.png)

## Why we are building it

Most engines are built round an editor. A person clicks, and the game lives in windows and files that only the editor reads.
An agent that wants to help has to guess. Thrum starts from the other end:

- **Everything can be asked, in words.** What the engine can and can't do, what is in the world, what a player hears, why a
  rule failed. Nothing that matters is only on a screen.
- **Nobody waits.** An idea is worth trying when the answer comes in a second, so that is what a saved rule, a colour or a
  house moved in Blender takes to show.
- **Each device is used for what it can do.** A fast path of its own for every chip is more than a team of people can keep up.
  Agents can write one, time it and look after it, so Thrum need not settle for what all devices have in common.
- **People keep the part that needs them.** The agent does the heavy lifting beside you in the same running game, and you
  judge whether it looks right and whether it is fun.

[The vision](docs/plans/VISION.md) says this in full, with nine ambitions.

## Where it stands

Here is where the nine ambitions stand on 30 December 2026.

| Ambition | | True today | Missing |
|---|---|---|---|
| 1. An agent can find and use everything | Strong | It starts, plays, steps, edits, photographs and hears a game with no window. Two agents that had never seen Thrum each made a 3D game from an empty folder, in 36 and 102 minutes | A crash on a player's machine leaves nothing to look at |
| 2. A Rust SDK that is good to write | Strong, and still changing | Rules are plain functions. Two to four people can share a screen or each have a view. In 3D a rule can raise a lake, and a camera can show the back door on a monitor | Glass, a sea for games and the smaller gaps listed in the book |
| 3. A change shows at once | Strong | A saved rule shows in half a second in a small 2D game and in about a second in the 3D template, a house moved in Blender in half a second, a shader of the game in a tenth | The first game on a Mac compiles the engine for some minutes. A rule takes 2 to 6 s to show in Chrome |
| 4. Faster than people alone could keep it | Behind | Metal and WebGPU have paths of their own. Over the whole screen of an M3 Max the simplest of four test scenes takes 7.7 ms a frame, where 120 frames a second leave 8.3 | The other three take 8.9 to 12.7 ms. They were timed off-screen and not yet on the screen itself, and nothing but that Mac has been measured. Pages with water now prepare their shaders in stages. Cold load times still need measuring |
| 5. The game explains itself | Strong | It names the rule, the line and the thing behind a failure, what drew a pixel, what drowned a sound, what a frame cost and why one came late | An agent that is given a broken game and nothing else, and finds every fault in it |
| 6. People and agents at one running game | Under way | Both can point at a thing in the same game, tune a setting while it runs, undo a change or keep it in the source, and replay the last five minutes | A designer who has made a whole game this way |
| 7. Looks like a game you would buy | Under way | Skies, clouds, lakes, rivers, woods, bounced light and lamps that stop at walls, with nothing set | The templates look like prototypes. Skin, hair and eyes |
| 8. A world that behaves the same everywhere | Strong | A recording ends in the same state, to the bit, on the Mac, in Chrome and in the iPhone simulator. An online game answers the hand at once over a slow line | On an M3 Max a thousand bodies took 1.72 ms a tick in a mixed scene and 2.40 ms in a pile. The pile still misses 2 ms |
| 9. Open, with nothing locked in | Begun | MIT or Apache-2.0. Models and levels come in as plain glTF files, from Blender or anything else | Games are made on a Mac only. No Windows, Linux, Android or console, and no release in a registry |

[The roadmap](docs/plans/ROADMAP.md) puts what comes next in order, with how each piece will be proved. The book lists every
gap a game meets, with what to use instead, and `thrum describe capabilities` answers for any one of them.

## Built in public

One person sets the direction and judges the result. AI agents write nearly all of the code, try to break each other's work,
and say in every commit what changed. The work happens here: the roadmap is the only list of priorities, a number names the
Mac and the day it was measured, and a thing is called finished when somebody who didn't build it has checked it. This
repository begins with the engine as it stood on 26 December 2026. [The log](site/log) tells what changed, with what went
wrong on the way.

Tell us what you miss, or what broke, in [an issue](https://github.com/thrum-engine/thrum/issues).

## Make a game

You need a Mac with Apple silicon, its command line tools (`xcode-select --install`) and Rust from [rustup](https://rustup.rs).
Three commands take you to the picture above, running:

```sh
cargo install --locked --git https://github.com/thrum-engine/thrum thrum-cli
thrum new starboard --template 3d
cd starboard && thrum run
```

The first run compiles the engine, which takes a few minutes. Every later game uses that engine.

Making your own game? Start with [Make a game with Thrum](book/README.md). To make it with an agent, open the folder in it and
point it at `AGENTS.md`, which says where to start. Give it `thrum mcp` as an MCP server too, so that it can play, see and hear
the game. In Claude Code, which made the games on our website, that is `claude mcp add thrum -- thrum mcp` in the game's folder,
and `thrum docs agent` says what it can then ask. [Examples](examples/README.md) lists the games and scenes
worth reading, each with what it shows.

## Work on the engine

You also need Python 3.11 or later.

```sh
git clone https://github.com/thrum-engine/thrum && cd thrum
./dev compiler install
rustup target add wasm32-unknown-unknown aarch64-apple-ios-sim x86_64-pc-windows-msvc
./dev cargo install --locked cargo-nextest
./dev cargo fetch --locked
./dev starter      # a lit scene that reloads as you edit it
./dev quick        # checks what you changed
```

[CONTRIBUTING.md](CONTRIBUTING.md) has the commands and the tests, [AGENTS.md](AGENTS.md) how work runs here for people and
agents alike, [the roadmap](docs/plans/ROADMAP.md) what comes next, and [where things live](docs/plans/ARCHITECTURE.md) which
crate does what. [All documentation](docs/README.md) is one page of links.

## Licence

Thrum is under the [MIT licence](LICENSE-MIT) or the [Apache licence 2.0](LICENSE-APACHE), as you choose.

Code, fonts and art that came from elsewhere keep their own terms, listed file by file in
[docs/provenance](docs/provenance).
