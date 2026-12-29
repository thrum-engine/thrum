//! Per-picture inputs and the measurements returned to the frame recorder.
use super::{
    geometry::{SpriteAppearanceChange, SpriteFrame},
    light::SpritePictureLighting,
    values::SpritePictureShader,
};

/// Measurements from one recorded sprite frame.
#[derive(Clone, Copy, Debug, Default)]
pub struct SpriteFrameStats {
    /// Accepted world rows visible to the pass (before GPU clipping).
    pub world_rows: u32,
    /// Accepted frame rows.
    pub frame_rows: u32,
    /// Rows with no resident cooked sheet.
    pub pending_sheet_rows: u32,
    /// Rows whose registered frame name is absent from the resident sheet.
    pub missing_frame_rows: u32,
    /// Picture changes applied to marked world rows.
    pub appearance_changes: u32,
    /// Picture changes skipped because the row address or appearance was invalid.
    pub dropped_appearance_changes: u32,
    /// Store generation used by cooked sheets in this recording.
    pub sheet_generation: Option<u64>,
    /// World point at the centre of the submitted view.
    pub view_centre: [f64; 2],
    /// World row records written to the queue.
    pub world_upload_rows: u32,
    /// Payload of world row writes, in bytes.
    pub world_upload_bytes: usize,
    /// Payload of order-list writes, in bytes.
    pub order_upload_bytes: usize,
    /// CPU time spent updating and merging the retained order.
    pub order_cpu: std::time::Duration,
    /// Sum of projected quad area clipped to the output (overdraw included).
    pub shaded_pixels: f64,
    /// Draws recorded by the sprite pass.
    pub draws: u32,
    /// Lights a lit scene packed for this picture.
    pub lights: u32,
    /// Lights past the scene's capacity, or not valid, that this picture dropped.
    pub dropped_lights: u32,
    /// Lights wholly outside the view, which cost nothing.
    pub lights_out_of_view: u32,
    /// Light-buffer pixels the packed lights' quads cover, clipped to the view and summed
    /// over the lights: what the light pass shades.
    pub light_pixels: f64,
    /// Instanced draws the light pass records: one when the picture has a light, else none.
    pub light_draws: u32,
    /// The light buffer's extent, or zero in a scene that is not lit.
    pub light_buffer: [u32; 2],
}

/// The view, frame rows, and world appearance for one encoded 2D picture.
#[derive(Clone, Copy)]
pub struct SpritePicture<'a> {
    /// The view and frame rows sampled together.
    pub frame: SpriteFrame<'a>,
    /// At most one change per marked world row in the draw's publication.
    pub changes: &'a [SpriteAppearanceChange],
    /// The picture's ambient colour and lights. A scene that is not lit ignores them.
    pub lighting: SpritePictureLighting<'a>,
    /// The picture's clocks and the values for the scene's sprite shader. A scene with no
    /// sprite shader ignores them.
    pub shader: SpritePictureShader<'a>,
}

impl<'a> From<SpriteFrame<'a>> for SpritePicture<'a> {
    fn from(frame: SpriteFrame<'a>) -> Self {
        Self {
            frame,
            changes: &[],
            lighting: SpritePictureLighting::default(),
            shader: SpritePictureShader::default(),
        }
    }
}

pub(crate) struct SpriteUpload {
    pub(crate) rows: u32,
    pub(crate) bytes: usize,
    pub(crate) dropped: u32,
    pub(crate) moving: u32,
    pub(crate) stats: SpriteFrameStats,
    pub(super) clip_scale: [f32; 2],
}
