//! Camera inputs needed to evaluate transport and to validate submitted history.

pub(crate) struct Camera {
    projection: [[f32; 4]; 4],
    inverse: [[f32; 4]; 4],
    eye: [f32; 3],
    epoch: u64,
    reset: bool,
    cut: bool,
}

impl Camera {
    pub(crate) fn new(
        projection: [[f32; 4]; 4],
        inverse: [[f32; 4]; 4],
        eye: [f32; 3],
        epoch: u64,
        reset: bool,
        cut: bool,
    ) -> Self {
        Self {
            projection,
            inverse,
            eye,
            epoch,
            reset,
            cut,
        }
    }

    pub(super) fn view_proj_columns(&self) -> [[f32; 4]; 4] {
        self.projection
    }
    pub(super) fn inverse_view_proj_columns(&self) -> [[f32; 4]; 4] {
        self.inverse
    }
    pub(super) fn camera_position(&self) -> [f32; 3] {
        self.eye
    }
    pub(super) fn history_epoch(&self) -> u64 {
        self.epoch
    }
    pub(super) fn history_reset(&self) -> bool {
        self.reset
    }
    pub(super) fn camera_cut(&self) -> bool {
        self.cut
    }
}

/// The sky reprojects the last submitted projection and sun. Secondary
/// observers also need the pending primary eye's height to share its datum.
#[derive(Clone, Copy)]
pub(super) struct SkySample {
    pub(super) projection: glam::Mat4,
    pub(super) sun: [f32; 3],
    pub(super) height: f32,
}

impl SkySample {
    pub(super) fn observe(camera: &Camera, sun: [f32; 3]) -> Self {
        Self {
            projection: glam::Mat4::from_cols_array_2d(&camera.view_proj_columns()),
            sun,
            height: camera.camera_position()[1],
        }
    }
}
