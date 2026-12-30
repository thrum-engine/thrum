//! The payloads a picture can put on a panel. A submitted control retains
//! only these values, with no reference to the cursor that made it.
use super::{
    style::{Align, Panel},
    words::words_of,
};
use crate::{Color, Entity, Spot3d, SpriteAsset};

/// The key or pad button an action is bound to, drawn as a glyph for the device last used.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Prompt {
    pub(crate) label: String,
    pub(crate) device: crate::frame::pad::Device,
    pub(crate) glyph: Glyph,
    pub(crate) caption: Option<String>,
}

/// The art a prompt's glyph is drawn on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Glyph {
    /// A keycap.
    Key,
    /// A face button of the common layout, south, east, west and north.
    Face(u8),
    /// Any other pad control.
    Pad,
}

impl Glyph {
    pub(crate) fn of(pad: Option<crate::frame::pad::Pad>) -> Self {
        match pad.map(crate::frame::pad::Pad::name) {
            None => Self::Key,
            Some("SOUTH") => Self::Face(0),
            Some("EAST") => Self::Face(1),
            Some("WEST") => Self::Face(2),
            Some("NORTH") => Self::Face(3),
            Some(_) => Self::Pad,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Bar {
    pub(crate) fraction: f32,
    pub(crate) color: Option<Color>,
    /// How long and how high it is, in points, where it says.
    pub(crate) size: [Option<f32>; 2],
    /// What it is known by, or none.
    pub(crate) words: String,
}

impl Bar {
    pub(crate) fn new(fraction: f32) -> Self {
        Self {
            fraction: if fraction.is_finite() {
                fraction.clamp(0.0, 1.0)
            } else {
                0.0
            },
            color: None,
            size: [None; 2],
            words: String::new(),
        }
    }
}

/// What a line takes as the way to its start and to its end, as a line editor's own keys give them.
pub(crate) const START: char = '\u{1}';
pub(crate) const END: char = '\u{5}';

/// What a field shows.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Written {
    pub(crate) text: String,
    /// What it says while it is empty.
    pub(crate) hint: String,
    /// The most characters it takes.
    pub(crate) most: usize,
    /// Where the next letter goes, in characters, while the player writes in it.
    pub(crate) caret: Option<usize>,
}

/// The field a player writes in, and where in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Typing {
    pub(crate) id: u64,
    pub(crate) caret: usize,
}

/// The sheet of letters a pad writes with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Letters {
    pub(super) id: u64,
    pub(super) upper: bool,
}

/// Which piece of the world a map shows, and in what frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Chart {
    /// The place in its middle, to the right and up.
    pub(crate) middle: [f32; 2],
    /// How much of the world is between its left and its right.
    pub(crate) across: f32,
    /// How far what it shows is turned anticlockwise, in radians.
    pub(crate) turned: f32,
    pub(crate) round: bool,
    pub(crate) side: f32,
}

/// One thing on a map.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Mark {
    pub(crate) shows: Shows,
    /// Where its middle is, to the right and up in the world.
    pub(crate) at: [f32; 2],
    pub(crate) color: Color,
    /// In points, for what keeps its size. A share of the world has its own.
    pub(crate) size: f32,
    pub(crate) turned: f32,
    /// Whether it waits at the edge when it is off the map.
    pub(crate) kept: bool,
    pub(crate) words: String,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Shows {
    Dot,
    Picture(SpriteAsset),
    /// So much of the world, plain or with a picture of it.
    Area([f32; 2], Option<SpriteAsset>),
}

/// A box in the description. What is between it and its `Element::Close` stands inside.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Nest {
    pub(crate) kind: Kind,
    pub(crate) gap: Option<f32>,
    pub(crate) align: Option<Align>,
    /// How wide and how tall it is, in points, where it says.
    pub(crate) size: [Option<f32>; 2],
    pub(crate) panel: Option<Panel>,
    pub(crate) motion: Motion,
}

/// How a box sets what is inside.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Kind {
    Row,
    Column,
    /// So many equal cells across.
    Grid(u16),
    /// A column that is at most this tall, in points, and then scrolls.
    List(f32),
    /// A column that is pressed as one. The control comes first in it.
    Tile,
    Map(Chart),
}

/// Where a box is on its way in or out: how clear, how far aside and how large.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Motion {
    pub(crate) alpha: f32,
    /// In points, to the right and down.
    pub(crate) offset: [f32; 2],
    pub(crate) grown: f32,
}

impl Default for Motion {
    fn default() -> Self {
        Self {
            alpha: 1.0,
            offset: [0.0; 2],
            grown: 1.0,
        }
    }
}

impl Nest {
    pub(super) fn new(kind: Kind) -> Self {
        Self {
            kind,
            gap: None,
            align: None,
            size: [None; 2],
            panel: None,
            motion: Motion::default(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Thing {
    Entity(Entity),
    Spot(Spot3d),
    Flat([f32; 2]),
}

/// Where a group stands in the world, and what it asks of the way there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Over {
    pub(crate) thing: Thing,
    /// How much higher than it would, in the world's units.
    pub(crate) raised: f32,
    /// Whether a wall between it and the eye hides it.
    pub(crate) walls: bool,
    /// How far from the eye it can still be read.
    pub(crate) within: Option<f32>,
    /// Whether it waits at the edge of the screen while its thing is off it.
    pub(crate) kept: bool,
    /// Where this picture has it.
    pub(crate) seen: Seen,
}

/// Where one picture has a thing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Seen {
    /// Across and down, as shares of the picture.
    pub(crate) at: [f32; 2],
    /// How far away it is, to draw a nearer one over a farther one.
    pub(crate) depth: f32,
    pub(crate) alpha: f32,
}

/// A picture on its own.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Picture {
    pub(crate) asset: SpriteAsset,
    /// What it shows, for whoever cannot see it. Empty for one that only decorates.
    pub(crate) words: String,
    /// The longer side in points.
    pub(crate) size: f32,
    pub(crate) tint: Color,
    pub(crate) alpha: f32,
    /// In radians, anticlockwise.
    pub(crate) turned: f32,
}

impl Picture {
    pub(crate) fn new(asset: SpriteAsset, size: f32) -> Self {
        Self {
            asset,
            words: words_of(asset),
            size,
            tint: Color::WHITE,
            alpha: 1.0,
            turned: 0.0,
        }
    }
}

/// What a cell of a hotbar or an inventory shows.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Cell {
    pub(crate) picture: Option<SpriteAsset>,
    pub(crate) tint: Color,
    pub(crate) count: Option<u32>,
    pub(crate) selected: bool,
    /// How much of a wait is left, from 0 to 1.
    pub(crate) cooling: f32,
    pub(crate) prompt: Option<Prompt>,
    /// Its side in points.
    pub(crate) size: f32,
}
