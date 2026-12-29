//! A paint list names its publication, rows, clips and optional glyph tiles together.
use super::{
    geometry::SpriteRow,
    sheets::{NamedSheet, PaintStamp, SpriteSheetSource},
};
use std::{sync::Arc, time::Duration};
/// Embedded sheets in paint-list slot order and the interface's paint capacity.
#[derive(Clone, Debug)]
pub struct InterfaceConfig {
    /// Named sheets used by the paint list.
    pub sheets: Vec<NamedSheet>,
    /// Leased sheets in slot order after embedded sheets.
    pub cooked: Option<InterfaceSheets>,
    /// Maximum number of rows considered from each paint list.
    pub row_capacity: u32,
    /// Keep a page of glyphs and plates in the slot after the embedded sheets and before the cooked
    /// ones, for paint lists that carry [`PaintList::glyphs`]. Such a list may name clips and
    /// pictures with edges, and is drawn whichever publication is lent: its rows for a sheet or a
    /// frame that is not there are left out.
    pub glyphs: bool,
}

/// Indexed cooked sheets and the source that lends their views.
#[derive(Clone, Debug)]
pub struct InterfaceSheets {
    /// Manifest names in slot order after embedded sheets.
    pub names: Vec<String>,
    /// The residency lease which lends the exact sheets for a recording.
    pub source: Arc<dyn SpriteSheetSource>,
}

/// Immutable sprite rows in paint order, with positions in output pixels from the top left.
#[derive(Clone, Debug)]
pub struct PaintList {
    /// Output extent used to lay out these rows.
    pub extent: [u32; 2],
    /// Required cooked sheets; embedded-only lists have no stamp.
    pub stamp: Option<PaintStamp>,
    /// The first row is drawn first. A sprite's flash and additive effects are unused, and in
    /// an interface that keeps a glyph page its layer is the number of its clip, from one, or zero
    /// for none.
    pub rows: Arc<[SpriteRow]>,
    /// The parts of the picture that rows may be drawn inside, at most [`PaintList::CLIPS`].
    pub clips: Arc<[PaintClip]>,
    /// The glyph page its rows were laid out for, when the interface keeps one.
    pub glyphs: Option<Arc<GlyphSheet>>,
}

impl PaintList {
    /// Most clips one list may have.
    pub const CLIPS: usize = 64;

    /// Make a row of a cooked picture that fills a box keep the width of its edges, as a frame does
    /// whatever it is stretched round: `texels` from the left, the top, the right and the bottom,
    /// each of them `stretch` output pixels across.
    pub const fn keep_edges(row: &mut SpriteRow, texels: [f32; 4], stretch: f32) {
        row.flash = texels;
        row.additive = stretch;
    }
}

/// A part of the picture that rows are drawn inside.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PaintClip {
    /// Left and top edge, in output pixels.
    pub low: [i32; 2],
    /// Right and bottom edge, in output pixels.
    pub high: [i32; 2],
    /// Corner radius. Half the shorter side makes a disc.
    pub radius: f32,
    /// Over how many pixels inside its edge what it holds fades away. At none the edge is sharp.
    pub fade: f32,
}

/// One glyph's coverage and where it sits on the page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GlyphTile {
    /// Top left corner on the page, in texels.
    pub origin: [u32; 2],
    /// Width and height in texels.
    pub size: [u32; 2],
    /// One coverage byte a texel, in rows from the top.
    pub coverage: Box<[u8]>,
}

/// The glyphs a paint list draws from. A row in the glyph slot names tile `frame - 1`, and
/// frame 0 is the [`Plate`]'s.
///
/// Tiles are only ever added within one epoch, so a stage uploads each once. A new epoch starts
/// the page afresh. The sheet holds every tile, so a stage prepared later catches up by itself.
#[derive(Clone, Debug, Default)]
pub struct GlyphSheet {
    /// Which start of the page these tiles belong to.
    pub epoch: u64,
    /// Every tile since the epoch began.
    pub tiles: Vec<Arc<GlyphTile>>,
}

impl GlyphSheet {
    /// Width and height of the page in texels.
    pub const PAGE: u32 = 2048;
    /// Most tiles one epoch may hold.
    pub const TILES: usize = 2048;
}

/// A filled, bordered rectangle with round corners, or the soft shadow of one, drawn from its
/// shape and so sharp at every size.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Plate {
    /// Corner radius in output pixels. Half the shorter side makes a pill or a disc.
    pub radius: f32,
    /// Linear RGBA fill.
    pub fill: [f32; 4],
    /// Width of the border inside the edge, in output pixels.
    pub border: f32,
    /// Linear RGBA border, blended over the fill.
    pub edge: [f32; 4],
    /// How far the fill fades across the edge, in output pixels. A plate with blur has no border.
    pub blur: f32,
    /// How much of it a clock's hand has swept away from the top, from nothing at 0 to all at 1.
    pub swept: f32,
    /// How far it is turned about its middle, anticlockwise in radians.
    pub turned: f32,
}

/// Where the top left of a box is, in output pixels, once it is turned about its middle.
fn turned_about(origin: [f64; 2], size: [f64; 2], angle: f32) -> [f64; 2] {
    let (sin, cos) = f64::from(angle).sin_cos();
    let [x, y] = size.map(|side| side / 2.0);
    [
        cos.mul_add(-x, sin.mul_add(-y, origin[0] + x)),
        sin.mul_add(x, cos.mul_add(-y, origin[1] + y)),
    ]
}

impl Plate {
    /// The row that draws this plate over a box of output pixels, with the glyph page in `slot`.
    #[must_use]
    pub fn row(&self, slot: u32, origin: [f64; 2], size: [f32; 2]) -> SpriteRow {
        // A blurred edge reaches as far outside the box as inside it.
        let reach = self.blur.max(0.0);
        let origin = origin.map(|start| start - f64::from(reach));
        let size = size.map(|side| side + 2.0 * reach);
        let mut row = SpriteRow::new(0, turned_about(origin, size.map(f64::from), self.turned));
        row.sheet = slot;
        row.scale = size;
        row.rotation = self.turned;
        row.tint = self.fill;
        row.flash = self.edge;
        row.unlit = self.radius;
        row.sort = Some(f64::from(self.swept));
        // The two never meet, so one number carries both: a border inward or a blur outward.
        row.additive = if reach > 0.0 { -reach } else { self.border };
        row
    }
}

/// Work recorded by the interface stage for a frame.
#[derive(Clone, Copy, Debug, Default)]
pub struct InterfaceFrameStats {
    /// Row and view bytes written to the queue, excluding preparation uploads.
    pub uploaded_bytes: usize,
    /// Rows dropped for invalid input or capacity.
    pub dropped_rows: u32,
    /// The paint list was laid out for a different extent.
    pub extent_mismatch: bool,
    /// Publication of the drawn list, if it used cooked sheets.
    pub stamp: Option<PaintStamp>,
    /// No list matched the publication lent to this frame.
    pub stamp_mismatch: bool,
    /// Time spent preparing the stage's uploads for the frame.
    pub upload_cpu: Duration,
    /// CPU time to encode the interface pass or append its draw.
    pub encode_cpu: Duration,
}
