//! Camera and row coordinates before upload. The same geometry describes
//! retained world rows, picture overrides and rows written for one frame.
use crate::render_config::sprite::SpriteSampling;

/// One frame's 2D camera. The host supplies the drawable's physical extent.
#[derive(Clone, Copy, Debug)]
pub struct SpriteView {
    /// World point at the centre of the output.
    pub centre: [f64; 2],
    /// Physical output pixels per world unit, independent of display density.
    pub pixels_per_unit: f32,
}

impl SpriteView {
    pub(crate) fn clip_scale(
        self,
        extent: [u32; 2],
    ) -> Result<[f32; 2], crate::error::RenderError> {
        let scale = extent.map(|side| self.pixels_per_unit / side as f32 * 2.0);
        let limit = f64::from(f32::MAX) / 16.0;
        if self
            .centre
            .into_iter()
            .all(|axis| (-limit..=limit).contains(&axis))
            && scale
                .into_iter()
                .all(|value| value.is_finite() && value > 0.0)
        {
            Ok(scale)
        } else {
            Err(crate::error::RenderError::InvalidView)
        }
    }
}

/// One sprite row, with signed scale for flipping each axis.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpriteRow {
    /// Embedded or cooked sheet slot.
    pub sheet: u32,
    /// Layers draw in increasing order.
    pub layer: i32,
    /// Optional explicit sort value in world units. Defaults to minus Y.
    pub sort: Option<f64>,
    /// Straight linear flash RGB and replacement amount.
    pub flash: [f32; 4],
    /// Fraction of source alpha suppressed after shading.
    pub additive: f32,
    /// How far the row ignores a lit scene's light, from 0 (lit) to 1 (drawn at its own colours).
    /// A scene that is not lit draws every row at its own colours.
    pub unlit: f32,
    /// Embedded rectangle index or cooked frame name handle.
    pub frame: u32,
    /// World position of the authored pivot.
    pub position: [f64; 2],
    /// Counterclockwise rotation about that pivot, in radians.
    pub rotation: f32,
    /// Local X and Y scale.
    pub scale: [f32; 2],
    /// Straight linear RGBA multiplier. RGB may boost a texel above white.
    pub tint: [f32; 4],
}

impl SpriteRow {
    /// A native-size, unrotated row with unchanged colour.
    #[must_use]
    pub const fn new(frame: u32, position: [f64; 2]) -> Self {
        Self {
            sheet: 0,
            layer: 0,
            sort: None,
            flash: [0.0; 4],
            additive: 0.0,
            unlit: 0.0,
            frame,
            position,
            rotation: 0.0,
            scale: [1.0; 2],
            tint: [1.0; 4],
        }
    }
}

/// View and frame rows sampled together by the game.
#[derive(Clone, Copy)]
pub struct SpriteFrame<'a> {
    /// Unjittered view used by every row.
    pub view: SpriteView,
    /// Frame rows borrowed during host preparation. They sort by value on each
    /// layer, with input list position breaking ties. Each row draws before the
    /// first world row on its layer with a strictly greater sort value, or last
    /// on the layer when there is no such row.
    ///
    /// With zero band, equal-valued world rows draw before the frame rows.
    /// With band 1, overlapping world rows A and B can retain order A, B as
    /// their values move from 0 and 1 to 0.75 and 0.25. A frame row F at 0.25
    /// then draws in order F, A, B. Put a mark that must cover a body on a
    /// higher layer.
    pub rows: &'a [SpriteRow],
}

/// A frame selected by a picture. Named cooked sheets use a stable handle.
#[derive(Clone, Copy, Debug)]
pub struct SpriteFrameSelection {
    /// Embedded or cooked sheet slot.
    pub sheet: u32,
    /// Embedded rectangle index or cooked frame name handle.
    pub frame: u32,
}

/// Appearance of one marked world row for this picture only.
#[derive(Clone, Copy, Debug)]
pub struct SpriteAppearanceChange {
    /// Physical world slot.
    pub slot: u32,
    /// Generation of the addressed slot.
    pub generation: u64,
    /// Stable identity of the addressed world row.
    pub identity: u128,
    /// Replacement art. `None` uses the extracted frame and sheet.
    pub frame: Option<SpriteFrameSelection>,
    /// Replacement straight linear RGBA multiplier. `None` uses the extracted tint.
    pub tint: Option<[f32; 4]>,
    /// Replacement straight linear flash RGB and mix amount. `None` uses the extracted flash.
    pub flash: Option<[f32; 4]>,
    /// A sampled pose that replaces both endpoints for this picture.
    /// Requires the row to allow picture transforms.
    pub pose: Option<SpritePose>,
    /// Local X and Y scale multipliers about the interpolated pivot. Defaults to one.
    /// Requires the row to allow picture transforms.
    pub scale_multiplier: Option<[f32; 2]>,
    /// World-axis displacement of the interpolated pivot. Defaults to zero.
    /// Requires the row to allow picture transforms.
    pub pivot_offset: Option<[f32; 2]>,
    /// Counterclockwise turn in radians, added to the row's rotation about the picture
    /// pivot. It adds to the interpolated rotation, or to a replacing pose's rotation.
    /// `None` leaves the rotation as extracted. A value that is not finite drops the change.
    pub turn: Option<f32>,
    /// Mirror the extracted art orientation horizontally about the pivot.
    pub flip_x: bool,
    /// Mirror the extracted art orientation vertically about the pivot, before the turn.
    /// Both mirrors together are a half turn.
    pub flip_y: bool,
    /// Omit the draw while keeping the row's retained place.
    pub hidden: bool,
}

/// The geometric endpoint of a world sprite row.
#[derive(Clone, Copy, Debug)]
pub struct SpritePose {
    /// World position of the authored pivot.
    pub position: [f64; 2],
    /// Counterclockwise rotation about the pivot, in radians.
    pub rotation: f32,
    /// Signed local X and Y scale.
    pub scale: [f32; 2],
}

impl From<SpriteRow> for SpritePose {
    fn from(row: SpriteRow) -> Self {
        Self {
            position: row.position,
            rotation: row.rotation,
            scale: row.scale,
        }
    }
}

// Headroom for GPU subtraction, interpolation and both quad axes.
const POSE_LIMIT: f64 = f32::MAX as f64 / 16.0;

impl SpritePose {
    pub(super) fn geometry(self, units: f32, size: [u32; 2]) -> Option<([f64; 2], f64)> {
        let half_size =
            [0, 1].map(|axis| f64::from(self.scale[axis] / units) * f64::from(size[axis]) * 0.5);
        let [x, y] = half_size;
        let radius = x.hypot(y);
        (self
            .position
            .into_iter()
            .all(|v| (-POSE_LIMIT..=POSE_LIMIT).contains(&v))
            && radius > 0.0
            && radius <= POSE_LIMIT
            && x != 0.0
            && y != 0.0
            && self.rotation.is_finite())
        .then_some((half_size, radius))
    }

    pub(super) fn differs_from(self, row: SpriteRow) -> bool {
        self.position.map(f64::to_bits) != row.position.map(f64::to_bits)
            || self.rotation.to_bits() != row.rotation.to_bits()
            || self.scale.map(f32::to_bits) != row.scale.map(f32::to_bits)
    }
}

#[derive(Clone, Copy)]
pub(super) struct FrameInput {
    pub(super) index: u32,
    pub(super) size: [u32; 2],
    pub(super) offset: [f32; 2],
    pub(super) density: f32,
    pub(super) sampling: SpriteSampling,
    pub(super) tile: bool,
}
