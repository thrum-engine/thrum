//! One writer for a view's record order, source identities and sheet generation.
use std::{
    ops::Range,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicU32, Ordering},
    },
};

use crate::sprite::SpriteSheetPublication;
use bytemuck::{Pod, Zeroable};

/// Pass name recorded in GPU timings.
pub const PASS: &str = "particles and decals";
/// Identifier of the picked piece in the tool's list.
pub const DRAWN: &str = "Draw3d";

/// How far a decal reaches to each side of its surface, in metres.
pub(super) const DEEP: f32 = 0.05;

/// One particle, or one straight piece of a line. `drawn3d/quads.wgsl` declares the same.
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
#[repr(C)]
pub struct Quad {
    /// Its middle, or one end of a line.
    pub a: [f32; 3],
    /// The width there, in metres.
    pub wide_a: f32,
    /// The other end. For a particle that faces the eye, where its middle was in the last picture,
    /// and for one that lies flat, the way out of what it lies on.
    pub b: [f32; 3],
    /// The width at the other end. For a streak, how much of its length it flew since the last
    /// picture, and for any other particle its turn.
    pub wide_b: f32,
    /// Its colour and opacity as half floats.
    pub colour: [u32; 2],
    /// The light of the lamps on it when it is in the air, and the light it gives in times that of
    /// white paper. For a line that lies flat, the way out of the ground at each end.
    pub light: [u32; 2],
    /// Its kind, look and flags, above them how much of the sky it is under, and above that the
    /// page of its sheet.
    pub look: u32,
    /// A particle's seed and how much of its life is over, or how much of a line's colour is left
    /// at each end.
    pub seed: u32,
    /// Where its frame lies in the sheet, or the way to one edge of a line at each end.
    pub extra: [u32; 2],
}

/// One decal: a box about a place on a surface. `drawn3d/decals.wgsl` declares the same.
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
#[repr(C)]
pub struct Mark {
    /// Centre of the box in world space.
    pub at: [f32; 3],
    /// Opacity after fading.
    pub alpha: f32,
    /// Unit vector along its width.
    pub right: [f32; 3],
    /// Half the width in metres.
    pub half_width: f32,
    /// Unit vector along its height.
    pub up: [f32; 3],
    /// Half the height in metres.
    pub half_height: f32,
    /// Unit vector pointing out of the surface.
    pub normal: [f32; 3],
    /// Whether it has a frame, and the page of its sheet, in the places a quad has them.
    pub look: u32,
    /// The frame's place and size in the sheet, and the trimmed edge and size of its whole picture.
    pub frame: [u32; 4],
}

pub mod look {
    //! The bits of a record's look, as the shaders read them.
    /// Billboard facing the eye.
    pub const FACING: u32 = 0;
    /// Stretched along its flight.
    pub const STREAK: u32 = 1;
    /// In the plane of a surface.
    pub const LYING: u32 = 2;
    /// A connected strip facing the eye.
    pub const RIBBON: u32 = 3;
    /// A strip on the ground.
    pub const LYING_RIBBON: u32 = 4;
    /// Soft particle.
    pub const PUFF: u32 = 1 << 4;
    /// Emissive particle.
    pub const FLAME: u32 = 2 << 4;
    /// Fixed in place.
    pub const HELD: u32 = 1 << 7;
    /// Reads a sprite sheet.
    pub const FRAME: u32 = 1 << 8;
    /// Writes a motion vector.
    pub const MOVES: u32 = 1 << 9;
    const SKY: u32 = 16;
    const PAGE: u32 = 24;

    /// How much of the sky a thing is under, from 0 to 1.
    pub fn sky(open: f32) -> u32 {
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a part of one in eight bits"
        )]
        let part = (open.clamp(0.0, 1.0) * 255.0).round() as u32;
        part << SKY
    }

    /// Page number of the frame in its texture array.
    pub const fn page(page: u32) -> u32 {
        page << PAGE
    }
}

/// Records that follow each other and read the same sheet.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Batch {
    pub(super) sheet: Option<usize>,
    pub(super) records: Range<u32>,
}

/// One picture's records.
#[derive(Default)]
pub(super) struct Picture {
    pub(super) quads: Vec<Quad>,
    pub(super) batches: Vec<Batch>,
    pub(super) marks: Vec<Mark>,
    pub(super) mark_batches: Vec<Batch>,
    /// What each quad is a piece of. A decal is known by its place alone.
    pub(super) sources: Vec<Source>,
    /// The sheets that the records were written for.
    pub(super) sheets: Option<Arc<SpriteSheetPublication>>,
}

/// What a quad is a piece of, by its place in the picture's drawings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// A burst or stream of particles.
    Thrown(u32),
    /// A tracer, trail or line.
    Ribbon(u32),
    /// A mark on a surface.
    Decal(u32),
}

impl Source {
    /// Construct a pick key from the index in the source list.
    pub fn of(kind: fn(u32) -> Self, index: usize) -> Self {
        kind(u32::try_from(index).unwrap_or(u32::MAX))
    }

    /// The number that a pick knows it by.
    pub(super) const fn key(self) -> u64 {
        match self {
            Self::Thrown(index) => index as u64,
            Self::Ribbon(index) => 1 << 32 | index as u64,
            Self::Decal(index) => 2 << 32 | index as u64,
        }
    }

    /// What has this number.
    pub const fn from_key(key: u64) -> Self {
        #[expect(clippy::cast_possible_truncation, reason = "the low half is the place")]
        let index = key as u32;
        match key >> 32 {
            0 => Self::Thrown(index),
            1 => Self::Ribbon(index),
            _ => Self::Decal(index),
        }
    }
}

/// What the writer and the drawer of one window share.
struct Shared {
    picture: Mutex<Picture>,
    /// How many parts of a hundred of the asked particles new bursts throw.
    thrown: AtomicU32,
}

impl Default for Shared {
    fn default() -> Self {
        Self {
            picture: Mutex::default(),
            thrown: AtomicU32::new(100),
        }
    }
}

impl Shared {
    fn picture(&self) -> MutexGuard<'_, Picture> {
        self.picture.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Let a record join the batch before it if both can be drawn with one sheet.
fn join(batches: &mut Vec<Batch>, sheet: Option<usize>, index: usize) {
    let index = u32::try_from(index).expect("a picture has fewer than 2^32 records");
    match batches.last_mut() {
        Some(last) if sheet.is_none() || last.sheet.is_none() || last.sheet == sheet => {
            last.sheet = last.sheet.or(sheet);
            last.records.end = index + 1;
        }
        _ => batches.push(Batch {
            sheet,
            records: index..index + 1,
        }),
    }
}

/// The game side of a single view. Only the matching drawer reads its records.
pub struct Records {
    shared: Arc<Shared>,
    capacity: usize,
    decals: usize,
}

/// Write a picture in the order it will be drawn. Dropping this guard
/// publishes the batches and their exact sheet generation together.
pub struct Drawing<'a> {
    picture: MutexGuard<'a, Picture>,
    capacity: usize,
    decals: usize,
}

impl Records {
    /// Start a new picture even when the previous view has become empty.
    pub fn start(&self, sheets: Option<&Arc<SpriteSheetPublication>>) -> Drawing<'_> {
        let mut picture = self.shared.picture();
        picture.quads.clear();
        picture.sources.clear();
        picture.batches.clear();
        picture.marks.clear();
        picture.mark_batches.clear();
        picture.sheets = sheets.cloned();
        Drawing {
            picture,
            capacity: self.capacity,
            decals: self.decals,
        }
    }

    /// The fraction of requested particles admitted by the governor.
    pub fn thrown(&self) -> f32 {
        #[expect(clippy::cast_precision_loss, reason = "a part of a hundred")]
        let part = self.shared.thrown.load(Ordering::Relaxed) as f32;
        part / 100.0
    }

    /// Inspect the batches without handing out a mutable list or a device.
    pub fn inspect<R>(&self, read: impl FnOnce(&[Quad], usize) -> R) -> R {
        let picture = self.shared.picture();
        read(&picture.quads, picture.batches.len())
    }
}

impl Drawing<'_> {
    /// Append one particle or line to the sorted list.
    ///
    /// # Panics
    /// Panics if the writer exceeds this view's particle and line capacity.
    pub fn quad(&mut self, sheet: Option<usize>, source: Source, quad: Quad) {
        let at = self.picture.quads.len();
        assert!(
            at < self.capacity,
            "too many particles and lines for this view"
        );
        join(&mut self.picture.batches, sheet, at);
        self.picture.quads.push(quad);
        self.picture.sources.push(source);
    }

    /// Append one surface mark.
    ///
    /// # Panics
    /// Panics if the writer exceeds this view's decal capacity.
    pub fn decal(&mut self, sheet: Option<usize>, mark: Mark) {
        let at = self.picture.marks.len();
        assert!(at < self.decals, "too many decals for this view");
        join(&mut self.picture.mark_batches, sheet, at);
        self.picture.marks.push(mark);
    }
}

/// The drawer can inspect the published records and provide the next
/// particle budget. Only the writer can clear or append to the picture.
pub(super) struct Reader(Arc<Shared>);

impl Reader {
    pub(super) fn picture(&self) -> impl std::ops::Deref<Target = Picture> + '_ {
        self.0.picture()
    }

    pub(super) fn set_thrown(&self, percent: u32) {
        self.0.thrown.store(percent, Ordering::Relaxed);
    }
}

#[cfg_attr(
    target_arch = "wasm32",
    expect(
        clippy::arc_with_non_send_sync,
        reason = "the browser device is not Send; the browser host is single-threaded"
    )
)]
pub(super) fn channel(capacity: u32, decals: usize) -> (Records, Reader) {
    let shared = Arc::new(Shared::default());
    let reader = Reader(Arc::clone(&shared));
    (
        Records {
            shared,
            capacity: capacity as usize,
            decals,
        },
        reader,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_batch_takes_what_reads_the_same_sheet_and_what_reads_none() {
        let mut batches = Vec::new();
        for (index, sheet) in [None, Some(1), None, Some(1), Some(0), None]
            .into_iter()
            .enumerate()
        {
            join(&mut batches, sheet, index);
        }
        let sheets: Vec<_> = batches
            .iter()
            .map(|b| (b.sheet, b.records.clone()))
            .collect();
        assert_eq!(sheets, [(Some(1), 0..4), (Some(0), 4..6)]);
    }

    #[test]
    fn each_view_publishes_batches_and_sources_together() {
        let (left, first) = channel(1, 1);
        let (right, second) = channel(1, 1);
        {
            let mut draw = left.start(None);
            draw.quad(None, Source::Ribbon(5), Quad::default());
            draw.decal(None, Mark::default());
        }
        {
            let picture = first.picture();
            assert_eq!(picture.sources, [Source::Ribbon(5)]);
            assert_eq!(picture.quads.len(), 1);
            assert_eq!(picture.mark_batches.len(), 1);
        }
        assert!(second.picture().quads.is_empty());
        first.set_thrown(25);
        assert_eq!(left.thrown().to_bits(), 0.25_f32.to_bits());
        assert_eq!(right.thrown().to_bits(), 1.0_f32.to_bits());
        drop(left.start(None));
        let cleared = first.picture();
        assert!(cleared.quads.is_empty());
        assert_eq!(cleared.sources, []);
        assert_eq!(cleared.mark_batches, []);
    }
}
