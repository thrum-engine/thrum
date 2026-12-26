//! Starts as the storm comes up; `--scene` picks another view and hour (see the crate's guide).

#[cfg(feature = "play")]
fn main() -> thrum::Result {
    storm::game().run()
}

#[cfg(not(feature = "play"))]
fn main() {}
