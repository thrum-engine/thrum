//! Windowless fixture without the dev feature.

extern crate thrum_game as thrum;

mod fixture;

fn main() -> thrum::Result {
    fixture::run(|_| Ok(false), |_| {})
}
