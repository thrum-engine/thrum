//! An internal part of [Thrum](https://github.com/thrum-engine/thrum), not a standalone API.
//!
//! Interface paint lists in output pixels.

mod atlas;
mod bounds;
mod compose;
mod face;
mod input;
mod paint_list;
mod spoken;
mod text;
mod tree;
pub use atlas::{Atlas, Mark};
pub use bounds::{Box2, Insets, NodeId};
pub use face::{Face, FaceError};
pub use input::disposition::{Disposition, Routing};
pub use input::focus::{Direction, Scope};
pub use input::layout::{Button, InputLayout};
pub use input::{ButtonState, Contact, Event, Held, Intent, Routed, Router, TextSource};
pub use paint_list::PaintListBuilder;
pub use spoken::{Ask, Spoken, SpokenPart, SpokenRole};
pub use text::{Alignment, Elision, FaceText, RunGlyph, Span, TextError, TextOptions, TextRun};
pub use tree::{
    Anchor, Axis, Font, Image, Marks, Node, NodeKind, PaintInputs, Shadow, Size, SizeRule, Text,
    Tree, TreeError, TreeStats, Viewport,
};

pub use thrum_render::sprite::{
    GlyphSheet, InterfaceConfig, InterfaceSheets, PaintClip, PaintList, PaintStamp, Plate,
    SpriteRow,
};
