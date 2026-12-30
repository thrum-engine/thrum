/// A rejected authoritative operation; rejection preserves state except its counter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// Nonfinite or out-of-domain input.
    Invalid,
    /// A tick was repeated or skipped.
    Tick,
    /// Directed shape footprints would overlap, or a shape or air motion id is already present.
    Overlap,
    /// The profile's directed shape limit was reached.
    Capacity,
    /// The requested shape id is absent.
    Missing,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Invalid => "input is nonfinite or outside the supported domain",
            Self::Tick => "weather step must commit exactly the next tick",
            Self::Overlap => "shape or air motion identity or footprint overlaps",
            Self::Capacity => "directed shape capacity is exhausted",
            Self::Missing => "directed shape identity is absent",
        })
    }
}

impl std::error::Error for Error {}
