use crate::{Entity, Num, Seconds, Vec3};

/// A noise, or a cry that says what the caller noticed.
#[derive(crate::Data, Copy)]
#[thrum_spatial]
#[thrum_schema("thrum::__internal::walkers3d::Noise", "walkers3d::senses")]
pub(super) struct Noise {
    pub(super) place: Vec3,
    pub(super) carries: Num,
    /// Who made it, and does not hear it.
    pub(super) by: Option<Entity>,
    /// Whom or what it tells of, where that was, and how long ago.
    pub(super) tells: Option<(Option<Entity>, Vec3, Seconds)>,
}
