//! Evenfall: a walk round a lake while the Sun goes down, with six lanterns to light on the way.

mod art;
pub mod rules;
mod screen;

use thrum::GivesWay::{Air, BouncedLight, Contact, LampShadows, Outdoors, Particles, Size};
use thrum::prelude::*;

pub fn game() -> Game {
    // The lake is what one comes for, so its mirror and its ripples stay when a chip can't keep up.
    let look = Look::standard().gives_way(&[Size, Outdoors, Air, LampShadows, BouncedLight, Contact, Particles]);
    Game::new("Evenfall")
        .look(look)
        .add(rules_module!(crate::rules))
        .scene((rules::lake, screen::lake))
        .add(rules::prefabs)
}
