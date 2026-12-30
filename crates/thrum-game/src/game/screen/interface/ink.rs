//! Paint a late annotation over the last layout. It uses this display's
//! existing type atlas, clips and density, even for an otherwise bare frame.
use super::{
    Display,
    layout::{Type, Voice},
};
use crate::frame::ui::Align;
use thrum_ui::{PaintList, Plate, SpriteRow};

/// Under a frame and its name, so that they show on any picture.
pub(in crate::game) const DARK: [f32; 4] = [0.004, 0.006, 0.012, 0.82];

/// Rows on their way to the end of a paint list.
pub(in crate::game) struct Over<'a> {
    kind: &'a mut Type,
    rows: Vec<SpriteRow>,
    extent: [f64; 2],
    pixels: u32,
}

#[expect(clippy::cast_possible_truncation, reason = "sizes of a picture")]
pub(in crate::game) fn short(size: [f64; 2]) -> [f32; 2] {
    size.map(|side| side as f32)
}

impl Over<'_> {
    pub(in crate::game) fn plate(&mut self, [left, top]: [f64; 2], size: [f64; 2], plate: Plate) {
        if size.iter().all(|side| *side > 0.0) {
            self.rows
                .push(plate.row(0, [left.round(), top.round()], short(size)));
        }
    }

    /// Letters with a dark plate under them, held inside the picture.
    pub(in crate::game) fn name(&mut self, text: &str, at: [f64; 2], tint: [f32; 4]) {
        self.name_clear(text, at, tint, &mut Vec::new());
    }

    /// The same, unless it would cover one of these. Returns how large it is.
    pub(in crate::game) fn name_clear(
        &mut self,
        text: &str,
        at: [f64; 2],
        tint: [f32; 4],
        others: &mut Vec<[[f64; 2]; 2]>,
    ) -> [f64; 2] {
        let voice = Voice {
            heading: false,
            pixels: self.pixels,
        };
        let set = self
            .kind
            .set(text, voice, self.extent[0], Align::Left, false);
        let [width, height] = set.size();
        let pad = f64::from(self.pixels) * 0.4;
        let size = [width + 2.0 * pad, height + pad];
        let at: [f64; 2] = std::array::from_fn(|axis| {
            at[axis]
                .min(self.extent[axis] - size[axis])
                .max(0.0)
                .round()
        });
        let end = |[at, size]: [[f64; 2]; 2], axis: usize| at[axis] + size[axis];
        let covers = |other: &[[f64; 2]; 2]| {
            (0..2)
                .all(|axis| at[axis] < end(*other, axis) && other[0][axis] < end([at, size], axis))
        };
        if others.iter().any(covers) {
            return size;
        }
        others.push([at, size]);
        self.plate(
            at,
            size,
            Plate {
                radius: 4.0,
                fill: DARK,
                ..Plate::default()
            },
        );
        let letters = self.kind.marks(&set, tint, false);
        self.rows.extend(letters.glyphs.iter().map(|letter| {
            let place = [
                at[0] + pad + letter.offset[0],
                at[1] + pad / 2.0 + letter.offset[1],
            ];
            let mut row = SpriteRow::new(letter.frame, place);
            row.scale = [letter.stretch; 2];
            row.tint = tint;
            row
        }));
        size
    }

    /// A line for whoever plays, in the middle and under the one that says they point.
    pub(in crate::game) fn notice(&mut self, text: &str, tint: [f32; 4]) {
        let voice = Voice {
            heading: false,
            pixels: self.pixels,
        };
        let set = self
            .kind
            .set(text, voice, self.extent[0], Align::Left, false);
        let at = [
            (self.extent[0] - set.size()[0]) / 2.0,
            f64::from(self.pixels) * 2.0,
        ];
        self.name(text, at, tint);
    }

    pub(in crate::game) fn row(&mut self, row: SpriteRow) {
        self.rows.push(row);
    }
    pub(in crate::game) const fn extent(&self) -> [f64; 2] {
        self.extent
    }
    pub(in crate::game) const fn pixels(&self) -> u32 {
        self.pixels
    }
}

impl Display {
    pub(in crate::game) fn annotate(
        &mut self,
        paint: Option<PaintList>,
        extent: [u32; 2],
        draw: impl FnOnce(&mut Over<'_>),
    ) -> PaintList {
        let (scale, _) = self.scale_and_insets();
        let mut over = Over {
            kind: &mut self.kind,
            rows: Vec::new(),
            extent: extent.map(f64::from),
            pixels: (14 * scale).max(extent[1].min(extent[0]) / 50),
        };
        draw(&mut over);
        let rows = over.rows;
        let sheet = self.kind.atlas.sheet();
        let (extent, stamp, clips, rows) = if let Some(paint) = paint {
            let joined = paint.rows.iter().copied().chain(rows).collect();
            (paint.extent, paint.stamp, paint.clips, joined)
        } else {
            self.kind.forget_unused();
            (extent, None, std::sync::Arc::default(), rows.into())
        };
        PaintList {
            extent,
            stamp,
            clips,
            rows,
            glyphs: Some(sheet),
        }
    }
}
