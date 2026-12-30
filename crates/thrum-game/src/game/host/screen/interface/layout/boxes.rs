//! Geometry shared by column measurement, scrolling, paint, hit testing,
//! and the reports that describe what a player can see.

use super::super::nodes::Identity;
use crate::{SpriteAsset, frame::ui::Place};
use thrum_ui::{Marks, Plate, Shadow};

/// What one item draws.
#[derive(Clone, Debug, PartialEq)]
pub(in super::super) enum Draw {
    Plate(Plate, Option<Shadow>),
    Marks(Marks),
    /// A picture over its box, turned about its middle.
    Picture {
        asset: SpriteAsset,
        tint: [f32; 4],
        turned: f32,
    },
    /// A picture round its box: so many texels of its edge, so many pixels wide.
    Frame {
        asset: SpriteAsset,
        tint: [f32; 4],
        edge: [f32; 2],
    },
    Button {
        enabled: bool,
        /// The part of the picture where it can be seen, while it scrolls.
        within: Option<[f64; 4]>,
    },
}

impl Draw {
    /// Rows of the sprite table it takes.
    pub(in super::super) fn rows(&self) -> usize {
        match self {
            Self::Plate(_, shadow) => 1 + usize::from(shadow.is_some()),
            Self::Marks(marks) => {
                marks.glyphs.len() + marks.shade.as_ref().map_or(0, |shade| shade.0.len())
            }
            Self::Picture { .. } | Self::Frame { .. } => 1,
            Self::Button { .. } => 0,
        }
    }
}

/// A box that something is drawn inside of, left, top, width and height.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in super::super) struct Clip {
    pub(in super::super) rect: [f64; 4],
    pub(in super::super) radius: f64,
    /// Over how many pixels inside its edge what it holds fades.
    pub(in super::super) fade: f64,
}

/// What the boxes an item is in do to it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in super::super) struct Shown {
    pub(in super::super) clip: Option<Clip>,
    pub(in super::super) alpha: f32,
    /// How many times as large it is drawn, and where that puts it: a point of the layout is drawn
    /// at `grown` times itself, and `shift` from there.
    pub(in super::super) grown: f64,
    pub(in super::super) shift: [f64; 2],
}

impl Default for Shown {
    fn default() -> Self {
        Self {
            clip: None,
            alpha: 1.0,
            grown: 1.0,
            shift: [0.0; 2],
        }
    }
}

/// One thing to draw or to press: its box in output pixels, left, top, width and height.
#[derive(Clone, Debug, PartialEq)]
pub(in super::super) struct Item {
    pub(in super::super) key: Identity,
    pub(in super::super) rect: [f64; 4],
    pub(in super::super) draw: Draw,
    pub(in super::super) shown: Shown,
}

impl Item {
    pub(in super::super) fn new(key: Identity, rect: [f64; 4], draw: Draw) -> Self {
        Self {
            key,
            rect,
            draw,
            shown: Shown::default(),
        }
    }

    /// The box as a player sees it, larger or smaller than it was laid out.
    pub(in super::super) fn seen(&self) -> [f64; 4] {
        let Shown { grown, shift, .. } = self.shown;
        let [x, y, wide, high] = self.rect;
        [
            x.mul_add(grown, shift[0]),
            y.mul_add(grown, shift[1]),
            wide * grown,
            high * grown,
        ]
    }

    pub(super) fn shifted(mut self, [x, y]: [f64; 2]) -> Self {
        let shift = |[left, top, width, height]: [f64; 4]| [left + x, top + y, width, height];
        self.rect = shift(self.rect);
        if let Draw::Button { within, .. } = &mut self.draw {
            *within = within.map(shift);
        }
        let shown = &mut self.shown;
        if let Some(clip) = &mut shown.clip {
            clip.rect = shift(clip.rect);
        }
        shown.shift = [
            x.mul_add(1.0 - shown.grown, shown.shift[0]),
            y.mul_add(1.0 - shown.grown, shown.shift[1]),
        ];
        self
    }

    /// Draw only what is inside this, too.
    pub(super) fn clipped(&mut self, clip: Clip) {
        let Some(old) = self.shown.clip else {
            self.shown.clip = Some(clip);
            return;
        };
        let end = |[x, y, wide, high]: [f64; 4]| [x + wide, y + high];
        let (outer, inner) = (end(clip.rect), end(old.rect));
        let low = [0, 1].map(|axis| clip.rect[axis].max(old.rect[axis]));
        let high = [0, 1].map(|axis| outer[axis].min(inner[axis]).max(low[axis]));
        let rect = [low[0], low[1], high[0] - low[0], high[1] - low[1]];
        // One that is whole keeps its corners.
        self.shown.clip = Some(if rect.map(f64::to_bits) == old.rect.map(f64::to_bits) {
            old
        } else {
            Clip { rect, ..clip }
        });
    }
}

/// One text as it was placed, for a report.
#[derive(Clone, Debug, PartialEq)]
pub(in super::super) struct Line {
    pub(in super::super) key: Identity,
    pub(in super::super) text: String,
    pub(in super::super) place: Place,
    pub(in super::super) pixels: u32,
    pub(in super::super) rect: [f64; 4],
    /// Whether something else of the interface stands on it, or it on a touch button.
    pub(super) covered: bool,
    /// Whether it is part of a column that scrolls, where a player can bring it into sight.
    pub(in super::super) scrolls: bool,
}

/// How a pointer works a control that holds a value, by the box it is in.
#[derive(Clone, Debug, PartialEq)]
pub(in super::super) struct Grip {
    pub(in super::super) id: u64,
    pub(in super::super) part: Part,
}

#[derive(Clone, Debug, PartialEq)]
pub(in super::super) enum Part {
    /// The value goes where the pointer is along this box.
    Track([f64; 4]),
    /// Before this box's right edge is the one before, and past it the one after.
    Before([f64; 4]),
    /// Each of these opens the page of its place.
    Pages(Vec<[f64; 4]>),
}

impl Grip {
    pub(super) fn shifted(self, [x, y]: [f64; 2]) -> Self {
        let shift = |[left, top, width, height]: [f64; 4]| [left + x, top + y, width, height];
        Self {
            part: match self.part {
                Part::Track(rect) => Part::Track(shift(rect)),
                Part::Before(rect) => Part::Before(shift(rect)),
                Part::Pages(rects) => Part::Pages(rects.into_iter().map(shift).collect()),
            },
            ..self
        }
    }
}

/// Which column: its place, and a number for its title and open page, so that another menu or
/// page begins at its top.
pub(in super::super) type BandKey = (Place, u64);

/// The part of a column that scrolls.
#[derive(Clone, Debug, PartialEq)]
pub(in super::super) struct Band {
    pub(in super::super) key: BandKey,
    /// Where it can be seen, left, top, width and height in output pixels.
    pub(in super::super) view: [f64; 4],
    /// How far it can be scrolled, and how far it is.
    pub(in super::super) most: f64,
    pub(in super::super) at: f64,
    /// Each control in it, and its top and bottom from the top of what scrolls.
    pub(in super::super) rows: Vec<(u64, [f64; 2])>,
    /// Whether it stands on something that takes the controls from play.
    pub(in super::super) over: bool,
}

/// A finished column or part of one, placed from its own top left.
#[derive(Default)]
pub(super) struct Block {
    pub(super) size: [f64; 2],
    pub(super) items: Vec<Item>,
    pub(super) lines: Vec<Line>,
    pub(super) grips: Vec<Grip>,
    pub(super) bands: Vec<Band>,
    /// Where what scrolls of it begins and ends, if it has to.
    pub(super) scrolls: Option<[f64; 2]>,
    /// How tall it is whatever is in it, for a menu whose pages change under one title.
    pub(super) frame: Option<f64>,
}

impl Block {
    pub(super) fn push(&mut self, key: Identity, rect: [f64; 4], draw: Draw) {
        self.items.push(Item::new(key, rect, draw));
    }

    /// Draw it so many times as large about its middle, and so clear. It keeps its room.
    pub(super) fn drawn(&mut self, grown: f64, alpha: f32) {
        let middle = self.size.map(|side| side / 2.0);
        for item in &mut self.items {
            let shown = &mut item.shown;
            shown.alpha *= alpha;
            shown.grown *= grown;
            for (axis, middle) in middle.into_iter().enumerate() {
                let about = middle * (1.0 - grown);
                shown.shift[axis] = shown.shift[axis].mul_add(grown, about);
                if let Some(clip) = &mut shown.clip {
                    clip.rect[axis] = clip.rect[axis].mul_add(grown, about);
                    clip.rect[axis + 2] *= grown;
                }
            }
            if let Some(clip) = &mut shown.clip {
                clip.radius *= grown;
                clip.fade *= grown;
            }
        }
    }

    /// Note a text that was pushed, for a report.
    pub(super) fn say(
        &mut self,
        key: Identity,
        text: &str,
        place: Place,
        pixels: u32,
        rect: [f64; 4],
    ) {
        self.lines.push(Line {
            key,
            text: text.to_owned(),
            place,
            pixels,
            rect,
            covered: false,
            scrolls: false,
        });
    }

    pub(super) fn absorb(&mut self, other: Self, [x, y]: [f64; 2]) {
        let shift = |[left, top, width, height]: [f64; 4]| [left + x, top + y, width, height];
        let items = other.items.into_iter();
        self.items.extend(items.map(|item| item.shifted([x, y])));
        self.lines.extend(other.lines.into_iter().map(|line| Line {
            rect: shift(line.rect),
            ..line
        }));
        let grips = other.grips.into_iter();
        self.grips.extend(grips.map(|grip| grip.shifted([x, y])));
        self.bands.extend(other.bands.into_iter().map(|mut band| {
            band.view = shift(band.view);
            band
        }));
        if let Some([start, end]) = other.scrolls {
            // Of two parts in one column, the first keeps its top and the last its foot.
            let first = self.scrolls.map_or(start + y, |[first, _]| first);
            self.scrolls = Some([first, end + y]);
        }
        self.frame = other.frame.map(|tall| tall + y).or(self.frame);
    }
}
