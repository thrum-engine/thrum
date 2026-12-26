# Thrum

Thrum is a game engine for 2D and 3D games written in Rust. You describe a game in plain Rust functions, and it runs on
the Mac, in Chrome and on the iPhone from the same source. The engine arrives compiled: a new game draws its first picture
about half a minute after the download, and a saved rule shows in the running game in about half a second.

```sh
cargo install thrum-cli
thrum new starboard
cd starboard && thrum run
```

You need a Mac with Apple silicon, Xcode's command line tools (`xcode-select --install`) and Rust from
[rustup](https://rustup.rs). [Install Thrum](../../book/install.md) has the rest.

## A game

This is a whole one: a ship that you steer with the keys, a pad or a finger.

```rust
use thrum::prelude::*;

pub fn game() -> Game {
    Game::new("Starboard")
        .add(rules_module!(crate::rules))
        .scene(play)
}

fn play(scene: &mut Scene) {
    scene.background(Color::NIGHT);
    scene.camera(Camera2d::exactly(24.0, 18.0));
    scene.players().spawn(rules::ship).control(rules::steer);
}
```

And this is what moves it, in `rules.rs`:

```rust
use crate::art;
use thrum::prelude::*;

#[derive(Actions)]
pub(crate) struct Pilot {
    #[bind(Keys::A_D, Keys::LEFT_RIGHT, Pad::LEFT_STICK_X, Touch::stick_x())]
    steer: Axis,
}

pub(crate) fn ship() -> impl Spawn {
    (Transform2d::at(0, -6), Sprite::new(art::ship::SHIP))
}

pub(crate) fn steer(at: &mut Transform2d, pilot: &Pilot, tick: Tick) {
    at.position.x += pilot.steer * Num::from(9) * tick.dt();
}
```

Rules give the same answer on every machine. So a recording plays back exactly, a test needs no window, and the game
above becomes a match between several people without another line in its rules.

## What is in it

- **2D and 3D:** sprites and tile levels; models, terrain, weather, water and light that bounces, drawn with Metal and
  WebGPU.
- **Physics, characters and minds:** bodies, joints, cars, doors, people who walk and find their way.
- **Matches:** host and join, with invite codes, from the rules you already have.
- **Sound, interface and saves:** music that follows play, menus, a hotbar, save slots.
- **Tools you can ask:** why a rule did what it did, what a pixel is made of, what a change did to the same turn. A coding
  agent uses all of them too, through `thrum mcp`.

[What is not built](../../book/not-built.md) says what is missing, under the names that other engines have for it.

## Read on

[The book](../../book/README.md) teaches one thing in each chapter. The `thrum` command has it too, for the version your game
uses: `thrum docs`, `thrum docs rules` or `thrum docs --search save slots`.

[What changed](../../crates/thrum-game/CHANGELOG.md) names what is new in each version, and what to write in a game that moves to it.

## When something is wrong

[Report a fault](https://github.com/thrum-engine/thrum/issues/new/choose). Say which version you have (`thrum --version`),
what you did and what came of it. A recording of the moment helps most: `thrum run --mac --record fault.run` writes one.

If it is a fault that somebody could use against other people, such as a way into a player's computer through a match,
do not write it there. [Report it in private](https://github.com/thrum-engine/thrum/security/advisories/new).

## Terms

You may use Thrum under the [MIT licence](../../LICENSE-MIT) or the [Apache licence 2.0](../../LICENSE-APACHE).
What you make with it is yours. The engine holds the work of some two hundred other projects, each on its own terms, and none
asks you to share your source. `thrum export` writes their notices into your game as `licences.txt`: leave them there.
