//! Where in the game's own Rust a thing was made, for the tool that is asked about it.
//!
//! Only a game built with `dev` keeps it. It is not part of the world: two things that differ in
//! nothing else are the same thing, so no digest, save or comparison sees it.

use std::panic::Location;
#[cfg(feature = "dev")]
use std::sync::Arc;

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
pub struct Made(#[cfg(feature = "dev")] Option<&'static Location<'static>>);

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
            Some(Location::caller()),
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
            Some(caller),
        )
    }
}

#[cfg(feature = "dev")]
impl Made {
    /// The game's own file and line, or nothing for what the SDK itself made.
    pub(crate) fn line(self) -> Option<(&'static str, u32)> {
        let caller = self.0.filter(|caller| is_the_games(caller.file()))?;
        Some((caller.file(), caller.line()))
    }

    pub(crate) fn json(self) -> Option<serde_json::Value> {
        Origin::from(self).json()
    }

    /// The game's own file, line and column, for a message about the code that runs now.
    pub(crate) fn written(self) -> Option<String> {
        let caller = self.0.filter(|caller| is_the_games(caller.file()))?;
        Some(caller.to_string())
    }
}

/// A recipe or an entity can outlive the code that made it. Live code
/// already owns its file name. Reloaded lines share a name owned by the
/// records themselves, including any recipe still held by a picture.
#[derive(Clone)]
pub(crate) enum Origin {
    Code(Made),
    #[cfg(feature = "dev")]
    Imported {
        file: Arc<str>,
        line: u32,
        before_reload: bool,
    },
}

impl From<Made> for Origin {
    fn from(made: Made) -> Self {
        Self::Code(made)
    }
}

impl Default for Origin {
    fn default() -> Self {
        Self::Code(Made::default())
    }
}

impl PartialEq for Origin {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl std::fmt::Debug for Origin {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Made")
    }
}

impl Origin {
    /// A diagnostic can point into the code running now. An imported
    /// location has no column and may belong to a previous build.
    #[cfg(not(thrum_flat))]
    pub(crate) fn code(&self) -> Made {
        match self {
            Self::Code(made) => *made,
            #[cfg(feature = "dev")]
            Self::Imported { .. } => Made::default(),
        }
    }

    #[cfg(feature = "dev")]
    pub(crate) fn source(&self) -> Option<(&str, u32, bool)> {
        match self {
            Self::Code(made) => made.line().map(|(file, line)| (file, line, false)),
            Self::Imported {
                file,
                line,
                before_reload,
            } => is_the_games(file).then_some((file, *line, *before_reload)),
        }
    }

    #[cfg(feature = "dev")]
    pub(crate) fn line(&self) -> Option<(&str, u32)> {
        self.source().map(|(file, line, _)| (file, line))
    }

    #[cfg(feature = "dev")]
    pub(crate) fn json(&self) -> Option<serde_json::Value> {
        let (file, line, earlier) = self.source()?;
        let mut told = serde_json::json!({"file": file, "line": line});
        if earlier {
            told["before_reload"] = true.into();
        }
        Some(told)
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

#[cfg(all(test, not(feature = "dev")))]
mod release_tests {
    #[test]
    fn a_finished_game_carries_no_source_metadata() {
        assert_eq!(size_of::<super::Made>(), 0);
        assert_eq!(size_of::<super::Origin>(), 0);
    }
}
