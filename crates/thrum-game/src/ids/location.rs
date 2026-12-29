//! Where in the game's own Rust a thing was made, for the tool that is asked about it.
//!
//! Only a game built with `dev` keeps it. It is not part of the world: two things that differ in
//! nothing else are the same thing, so no digest, save or comparison sees it.

use std::panic::Location;

/// The line that made something, where a `dev` build knows it. A refused value keeps one, and two that differ
/// in their lines alone are equal.
/// ```
/// use thrum::Error;
/// let made = |error| match error {
///     Error::Invalid { made, .. } => made,
///     Error::Refused(_) => panic!("a value was refused"),
/// };
/// let here = made(Error::invalid("speed", "too high"));
/// let there = made(Error::invalid("speed", "too high"));
/// assert!(here == there);
/// ```
#[doc(hidden)]
#[derive(Clone, Copy, Default)]
pub struct Made(#[cfg(feature = "dev")] Option<Line>);

/// A line of Rust, in the code that ran it.
#[cfg(feature = "dev")]
#[derive(Clone, Copy)]
struct Line {
    file: &'static str,
    number: u32,
    /// None for a line that an image gives back.
    column: Option<u32>,
    /// Whether the game's code has been loaded again since, so that the line may stand elsewhere.
    earlier: bool,
}

#[cfg(feature = "dev")]
impl From<&'static Location<'static>> for Line {
    fn from(caller: &'static Location<'static>) -> Self {
        Self {
            file: caller.file(),
            number: caller.line(),
            column: Some(caller.column()),
            earlier: false,
        }
    }
}

impl PartialEq for Made {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl std::fmt::Debug for Made {
    // What prints a world prints the same in every build.
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Made")
    }
}

impl Made {
    /// The line that called the function this is in, which has to track its caller.
    #[cfg_attr(feature = "dev", track_caller)]
    pub(crate) fn here() -> Self {
        Self(
            #[cfg(feature = "dev")]
            Some(Location::caller().into()),
        )
    }
}

impl From<&'static Location<'static>> for Made {
    #[cfg_attr(
        not(feature = "dev"),
        expect(unused_variables, reason = "only dev keeps it")
    )]
    fn from(caller: &'static Location<'static>) -> Self {
        Self(
            #[cfg(feature = "dev")]
            Some(caller.into()),
        )
    }
}

#[cfg(feature = "dev")]
impl Made {
    /// The line, or nothing for what the SDK itself made.
    fn own(self) -> Option<Line> {
        self.0.filter(|line| is_the_games(line.file))
    }

    /// The game's own file and line, or nothing for what the SDK itself made.
    pub(crate) fn line(self) -> Option<(&'static str, u32)> {
        self.own().map(|line| (line.file, line.number))
    }

    pub(crate) fn json(self) -> Option<serde_json::Value> {
        let line = self.own()?;
        let mut told = serde_json::json!({"file": line.file, "line": line.number});
        if line.earlier {
            told["before_reload"] = true.into();
        }
        Some(told)
    }

    /// The game's own file, line and column, for a message about the code that runs now.
    pub(crate) fn written(self) -> Option<String> {
        let line = self.own().filter(|line| !line.earlier)?;
        let column = line.column?;
        Some(format!("{}:{}:{column}", line.file, line.number))
    }
}

/// Whether this file is the game's own, and not one of the engine, the standard library or a package.
#[cfg(feature = "dev")]
pub(crate) fn is_the_games(file: &str) -> bool {
    // The engine's packages lie side by side, and each is named after it.
    let own = file!().trim_end_matches("thrum-game/src/ids/location.rs");
    let engine = file
        .strip_prefix(own)
        .is_some_and(|file| file.starts_with("thrum") && !file.contains("/tests/"));
    let borrowed = [
        "/rustc/",
        "/library/core/",
        "/library/std/",
        "/.cargo/registry/",
    ]
    .iter()
    .any(|other| file.contains(other));
    !borrowed && (cfg!(test) || !engine)
}

#[cfg(feature = "dev")]
impl Made {
    pub(crate) fn for_reload(self) -> Option<(&'static str, u32, bool)> {
        self.own()
            .map(|line| (line.file, line.number, line.earlier))
    }

    pub(crate) fn from_reload(file: &'static str, number: u32, earlier: bool) -> Self {
        Self(Some(Line {
            file,
            number,
            column: None,
            earlier,
        }))
    }
}
