# Install Thrum

You need a Mac with Apple silicon, Xcode's command line tools (`xcode-select --install`) and Rust from
[rustup](https://rustup.rs). You do not need a copy of the engine.

No version is in the registry yet. Until the first one is, [take Thrum from its repository](#take-thrum-from-its-repository).

```sh
cargo install thrum-cli
thrum new starboard
cd starboard && thrum run
```

The first line takes seconds. The second makes a game, downloads the engine already compiled, compiles the game and
draws its first picture to `starboard/target/first.png`. No part of the engine is compiled on your Mac. The download is
about 180 MB, and 100 MB more if you do not have the Rust this engine was compiled with. The engine for release builds,
195 MB, follows while you play. The next game takes seconds and needs no network.

`thrum --version` says which version the command would start here.

## Move to another version

Keep a copy of your saves before upgrading. Changing the version back selects the older engine.
It cannot undo a [save conversion](saves.md#change-what-a-save-holds).

One line in a game's `Cargo.toml` names the engine:

```toml
[dependencies]
thrum-engine = "=0.1.0"
```

To move, change the number and run any `thrum` command, such as `thrum check`. It fetches that version if need be and says what
changed. The first one that checks, plays or exports the game writes `src/art.rs` as that version does and keeps the Rust in
`rust-toolchain.toml` right. That holds too when a plain `cargo build` or your editor used the new number first. To go back,
change the number back. Two games can use two versions on one Mac: `thrum` starts the tool of the version its game names, so
the commands, `thrum docs` and the engine always agree.

| Between | You can count on |
|---|---|
| `0.2.0` and `0.2.1` | Your code compiles, your saves load and your cooked art is still good |
| `0.2` and `0.3` | [The changelog](#read-what-changed) names what changed, what to write instead, and any save that no longer loads |
| Any two versions | Use the same version on every side of an online match. Keep the original engine for reproducing a run. See [replaying older recordings](saves.md#record-a-run-and-replay-it). |

### Read what changed

`thrum docs changes` prints what is new in each version, and `thrum docs changes#0.2.0` one of them.

## Chrome and the iPhone

`thrum run --web` fetches what it needs the first time, 70 MB for Chrome, and `thrum run --ios` 160 MB for the simulator,
with Rust's own parts. What an export needs follows behind. To have it all before you travel, run `thrum get web ios`. The iPhone needs Xcode as well.

## Without a network

Everything you have used once works offline, new games too. `thrum get` lists the versions you have, their sizes and
what is missing. `thrum get --remove 0.2.0` deletes one, and a game that names it brings it again. They live in
`~/.thrum`, or in the folder that `THRUM_HOME` names.

The engine's source is there too, to read. When a message names a file such as `crates/thrum-game/src/lib.rs`, it is in
`~/.thrum/0.2.0/source`.

## On a build machine

On a Mac with rustup and nothing else, the commands and the downloads are the same:

```yaml
- run: cargo install thrum-cli
- run: thrum check && cargo test
- run: thrum export --web
```

Keep `~/.thrum` and `~/.cargo/registry` between runs, by the hash of `Cargo.lock`, and the downloads happen once.
Nothing arrives compiled for Linux yet. With `THRUM_BUILD=source` set, the first two lines are meant to work there: they
fetch the source of the tool and compile it and the engine, once for each version. Do the rest on a Mac.

## Use another compiler

The compiled engine fits one compiler exactly, and unwinds on a panic. With another compiler, or
[`panic = "abort"`](manifest.md#end-on-a-panic), Cargo stops and says so. Put `THRUM_BUILD=source` in front of the same
command once, as in `THRUM_BUILD=source cargo build`. This compiles the engine from the source that came with the crate.
It takes a few minutes, during which Cargo says only `Compiling thrum-engine`, and downloads the 22 MB of other people's crates
that the engine uses. `thrum get source` fetches those ahead of time. Your game changes in nothing, and from then on every
game finds that engine by itself.

## When it refuses

| It says | Do this |
|---|---|
| `the download is not what 0.2.0 was released with` | Run it again. If it repeats, something on the way changes files |
| `0.2.0 needs Rust 1.100.1 and there is no rustup` | Install rustup, or use `THRUM_BUILD=source` with your own Rust |
| `the engine for 0.2.0 is not here` | Run `thrum get` |
| `no compiled engine for this Rust 1.99.1` | Use `thrum`, which brings the right Rust, or `THRUM_BUILD=source` once |

## Read this book from the tool

The tool carries this book as it stood at its version, so what you read matches the engine your game names. It needs no
network.

```sh
thrum docs
thrum docs rules
thrum docs Query
thrum docs T0305
thrum docs --search save slots
thrum docs --full
```

`thrum docs` prints the contents in the llms.txt form: a summary, then one line
for each chapter. `thrum docs <name>` prints a short answer about a chapter, an
item of the SDK, an error code, a command or a tool. A long chapter answers with
its opening and the names of its sections: `thrum docs rules#draw-random-numbers`
prints one, and `thrum docs rules --full` the whole chapter. A name it does not
know is refused with the nearest ones, and `--search` ranks everything the book
names against a few words. `thrum docs --full` prints every chapter in order and then the reference: each
public item of the SDK with its signature, documentation and example. An agent
can read the contents first and fetch only the chapters a task needs.

`thrum help`, or `thrum --help`, prints every command, and `thrum check --help`
describes one with its flags. `thrum describe` lists what this Thrum offers:
its capabilities and whether a game can use each, and every command, tool,
error code and setting.

## Take Thrum from its repository

For a change that is in no version yet, install the tool of one commit. Write the commit's full ID in place of
`REVISION`. For a game that names a commit already, take that one. To begin with the newest, leave `--rev REVISION` out.

```sh
cargo install --locked --force --git https://github.com/thrum-engine/thrum.git --rev REVISION thrum-cli
```

A game that this tool makes names the same commit, and needs the tool of that commit. The first one compiles the engine,
which takes a few minutes, and [every other game uses that engine](manifest.md#the-engine-is-compiled-once). To go back to
released versions, run `cargo install --force thrum-cli`.

[Make a game from a template](new.md)
