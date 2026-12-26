//! Write the notices of one of Thrum's programs, by the code that does it for a compiled engine.
//!
//!     rustc --edition 2024 scripts/sdk_notices/main.rs
//!     sdk_notices <version> <rust> <source> < the folders of the packages, a line each
//!
//! `scripts/sdk_release.py` compiles it beside the frozen source, for the tool that a release brings.

#![expect(dead_code, reason = "the two files do more for the tool")]

mod licences;
mod release;

use std::{
    env,
    error::Error,
    io::{self, Write as _},
    path::PathBuf,
};

fn main() -> Result<(), Box<dyn Error>> {
    let words: Vec<String> = env::args().skip(1).collect();
    let [version, rust, source] = &words[..] else {
        return Err("give the version, the Rust and the source".into());
    };
    let lines = io::stdin().lines().map(|line| line.map(PathBuf::from));
    let folders: Vec<_> = lines.collect::<Result<_, _>>()?;
    let text = licences::of_an_engine(version, rust, source.as_ref(), &folders)?;
    io::stdout().write_all(text.as_bytes())?;
    Ok(())
}
