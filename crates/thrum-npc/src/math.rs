//! Direction and speed arithmetic shared by the character passes.

use thrum_core::profile::{Number, StateEncode};
use thrum_sim3d::Vector3;

pub(super) fn n(value: i32) -> Number {
    Number::from_i32(value)
}

/// Unit vector, or none for the zero vector or one too short to give a direction.
pub(super) fn unit(vector: Vector3) -> Option<Vector3> {
    let scale = vector.x.abs().max(vector.y.abs()).max(vector.z.abs());
    if scale == Number::ZERO || !scale.is_finite() {
        return None;
    }
    let scaled = vector / scale;
    Some(scaled / scaled.dot(scaled).sqrt())
}

/// Scale a vector down to a length, leaving a shorter one as it is.
pub(super) fn clamp_length(vector: Vector3, limit: Number) -> Vector3 {
    let length = vector.length();
    if length <= limit {
        return vector;
    }
    match unit(vector) {
        // Shrink by one part in a million so rounding never lands above the limit.
        Some(direction) => direction * (limit * shrink()),
        None => Vector3::ZERO,
    }
}

pub(super) fn shrink() -> Number {
    Number::ONE - Number::ONE / n(1 << 20)
}
