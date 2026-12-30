//! Tool-owned marks and solid outlines added to a submitted layout.
use super::{
    super::overlay::solid::{Shown, Stroke},
    Display,
    ink::{DARK, Over, short},
};
use crate::dev::pointing::{By, Mark};
use thrum_ui::{PaintList, Plate};

const WHITE: [f32; 4] = [0.95, 0.96, 1.0, 1.0];

/// The colour of whoever points: the pointer's, the person's choice, and the agent's.
const fn colour(by: By) -> [f32; 4] {
    match by {
        By::Hover => [0.3, 0.75, 1.0, 1.0],
        By::Person | By::Notice => [1.0, 1.0, 1.0, 1.0],
        By::Agent => [1.0, 0.42, 0.06, 1.0],
    }
}

/// A colour of the marks for letters, which need more light than a line to be read on their dark plate.
fn bright(colour: [f32; 3]) -> [f32; 4] {
    let [red, green, blue] = colour.map(|part| part.mul_add(0.6, 0.38));
    [red, green, blue, 1.0]
}

impl Over<'_> {
    /// Paint what is solid: its outlines, a key to their colours, and the names there is room for.
    fn solid(&mut self, shown: &Shown) {
        // So many names can be told from each other.
        const NAMES: usize = 24;
        let line = short([f64::from(self.pixels()) / 7.0; 2])[0].max(1.5);
        // A dark line on both sides makes an outline show on a picture of any colour. With very many
        // there is no room for it.
        let cased = shown.strokes.len() <= 1000;
        for stroke in &shown.strokes {
            let &Stroke { fill, edge, .. } = stroke;
            if cased {
                let edge = [0.0, 0.0, 0.0, 0.5 * edge[3].max(fill[3])];
                let fill = [0.0; 4];
                self.stroke(stroke, 1.5, [fill, edge], line + 3.0);
            }
            if edge[3] == 0.0 {
                self.stroke(stroke, 0.0, [fill, edge], 0.0);
            } else {
                self.stroke(stroke, 0.0, [fill, edge], line);
            }
        }
        let mut taken = Vec::new();
        let tall = f64::from(self.pixels()) * 1.7;
        let mut at = [
            f64::from(self.pixels()) * 0.5,
            shown.key.iter().fold(self.extent()[1], |at, _| at - tall) - tall * 0.5,
        ];
        for (words, colour) in &shown.key {
            let size = self.name_clear(words, at, bright(*colour), &mut Vec::new());
            taken.push([at, size]);
            at[1] += size[1].max(tall);
        }
        let mut left = NAMES;
        for (at, text, colour) in &shown.names {
            if left == 0 {
                break;
            }
            let known = taken.len();
            let at = at.map(|axis| f64::from(axis) + f64::from(self.pixels()) * 0.4);
            self.name_clear(text, at, bright(*colour), &mut taken);
            left -= taken.len() - known;
        }
    }

    /// A box about its own middle, so much larger all round.
    fn stroke(&mut self, of: &Stroke, grown: f32, [fill, edge]: [[f32; 4]; 2], border: f32) {
        let size = of.size.map(|side| side + 2.0 * grown);
        let origin = [0, 1].map(|axis| f64::from(of.middle[axis] - size[axis] / 2.0));
        let radius = if of.round > 0.0 {
            of.round + grown
        } else {
            0.0
        };
        let plate = Plate {
            radius,
            fill,
            edge,
            border,
            turned: of.turned,
            ..Plate::default()
        };
        self.row(plate.row(0, origin, size));
    }

    fn mark<T>(&mut self, mark: &Mark<T>) {
        if mark.by == By::Notice {
            return self.notice(&mark.label, colour(By::Notice));
        }
        let tint = colour(mark.by);
        let line = f64::from(self.pixels()) / 8.0;
        let tall = f64::from(self.pixels()) * 1.8;
        let Some(bounds) = mark.bounds else {
            // What fills the picture, such as the sky, is named where it was pointed at.
            if let Some(at) = mark.at {
                let at = at.map(|axis| f64::from(axis) + tall / 2.0);
                self.name(&mark.label, at, tint);
            }
            return;
        };
        let [left, top, right, bottom] = bounds.map(f64::from);
        let inside =
            left < self.extent()[0] && top < self.extent()[1] && right > 0.0 && bottom > 0.0;
        if !inside {
            return;
        }
        let edge = |axis: usize, at: f64| at.clamp(0.0, self.extent()[axis]);
        let from = [edge(0, left - line), edge(1, top - line)];
        let to = [edge(0, right + line), edge(1, bottom + line)];
        let size = [to[0] - from[0], to[1] - from[1]];
        for (grown, edge, border) in [(line / 2.0, DARK, line * 2.0), (0.0, tint, line)] {
            #[expect(clippy::cast_possible_truncation, reason = "a line's width")]
            let plate = Plate {
                radius: 3.0,
                edge,
                border: border as f32,
                ..Plate::default()
            };
            let at = from.map(|start| start - grown);
            self.plate(at, size.map(|side| side + 2.0 * grown), plate);
        }
        let above = from[1] - tall;
        let at = [from[0], if above >= 0.0 { above } else { to[1] }];
        self.name(&mark.label, at, tint);
    }
}

impl Display {
    /// Paint the marks over a paint list, or over a picture without one.
    pub(in crate::game::play::hosted) fn mark<T>(
        &mut self,
        paint: Option<PaintList>,
        extent: [u32; 2],
        marks: &[Mark<T>],
        pointing: bool,
        solid: Option<&Shown>,
    ) -> Option<PaintList> {
        let solid = solid.filter(|shown| !shown.key.is_empty());
        if marks.is_empty() && !pointing && solid.is_none() {
            return paint;
        }
        Some(self.annotate(paint, extent, |over| {
            if let Some(shown) = solid {
                over.solid(shown);
            }
            for mark in marks {
                over.mark(mark);
            }
            if pointing {
                let middle = over.extent()[0] / 2.0 - f64::from(over.pixels()) * 10.0;
                over.name(
                    "Point at a thing. Click to choose it, Esc to play",
                    [middle, 0.0],
                    WHITE,
                );
            }
        }))
    }
}
