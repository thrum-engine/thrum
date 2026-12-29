//! The facts printed on a failed invocation. The error value can keep these
//! after all of the code, entities and tools that produced them are gone.
use std::{any::Any, fmt};

/// What kind of the game's own code runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Rule,
    /// It draws a picture and makes no tick.
    Frame,
    /// The function `game` itself.
    #[cfg(feature = "dev")]
    Game,
}

/// The game's own code that runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct At {
    pub(crate) name: &'static str,
    /// The tick a rule makes, or the last one before a picture.
    pub(crate) tick: u64,
    pub(crate) kind: Kind,
}

impl At {
    #[cfg(feature = "dev")]
    pub(crate) const fn making() -> Self {
        Self {
            name: thrum_link::pulse::GAME,
            tick: 0,
            kind: Kind::Game,
        }
    }

    pub(crate) const fn rule(name: &'static str, tick: u64) -> Self {
        let kind = Kind::Rule;
        Self { name, tick, kind }
    }

    pub(crate) const fn picture(name: &'static str, tick: u64) -> Self {
        let kind = Kind::Frame;
        Self { name, tick, kind }
    }
}

impl fmt::Display for At {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self { name, tick, .. } = self;
        let name = crate::names::presented(name);
        match self.kind {
            Kind::Rule => write!(output, "rule {name} at tick {tick}"),
            Kind::Frame => write!(output, "frame function {name} after tick {tick}"),
            #[cfg(feature = "dev")]
            Kind::Game => write!(output, "the game's own `{name}`"),
        }
    }
}

/// A line of the game's source, as a message writes it.
#[derive(Debug)]
pub(crate) struct Written(pub(super) String);

/// Where a rule or a frame function failed.
#[derive(Debug)]
pub(crate) struct Fault {
    pub(crate) at: At,
    /// The game's own file, line and column.
    pub(crate) line: Option<String>,
    /// The entities it was at, as the tools write them. The one it took last is first.
    pub(crate) hands: Vec<String>,
}

impl fmt::Display for Fault {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.at.fmt(output)?;
        if let Some(line) = &self.line {
            write!(output, ", {line}")?;
        }
        match &*self.hands {
            [] => Ok(()),
            [one] => write!(output, ", with entity {one} in hand"),
            [several @ .., last] => {
                let several = several.join(", ");
                write!(output, ", with entities {several} and {last} in hand")
            }
        }
    }
}

pub(super) fn words(payload: &(dyn Any + Send)) -> &str {
    payload
        .downcast_ref::<&str>()
        .copied()
        .or_else(|| payload.downcast_ref::<String>().map(String::as_str))
        .unwrap_or("something that is no text")
}
