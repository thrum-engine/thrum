//! The changed caster bounds considered when reusing shadow maps.
use super::bounds::ShadowBounds;

/// How far what casts inside a box went.
#[derive(Clone, Copy)]
pub(crate) struct CastersMoved {
    pub(crate) bounds: ShadowBounds,
    pub(crate) metres: f32,
    /// It will be somewhere else again in the next picture.
    pub(crate) sways: bool,
}

/// Which casters a contribution drew somewhere else in the last submitted picture.
///
/// The Sun's maps are kept between pictures. A map is drawn again only where a caster moved by
/// enough of its texels to see, so say where that is and how far it was. A caster you leave out
/// keeps its old shadow.
#[derive(Clone, Default)]
pub struct CasterChanges {
    moved: Vec<CastersMoved>,
    detail: Vec<ShadowBounds>,
    unknown: bool,
}

impl CasterChanges {
    /// What casts inside `bounds` moved by at most `metres`. The box holds it both where it was
    /// and where it is.
    pub fn moved(&mut self, bounds: ShadowBounds, metres: f32) {
        self.went(bounds, metres, false);
    }

    /// The same for casters that go on moving, as leaves do in wind.
    ///
    /// Keeping a map gains nothing where they alone have it drawn again at once. Such a map is
    /// drawn for this picture only, and then [`SecondaryShadowCascade::overlaps`](super::SecondaryShadowCascade::overlaps) also leaves out
    /// the casters whose shadow falls where the camera does not look.
    pub fn swayed(&mut self, bounds: ShadowBounds, metres: f32) {
        self.went(bounds, metres, true);
    }

    fn went(&mut self, bounds: ShadowBounds, metres: f32, sways: bool) {
        if metres > 0.0 {
            self.moved.push(CastersMoved {
                bounds,
                metres,
                sways,
            });
        }
    }

    /// Something inside `bounds` came, went or took another shape.
    pub fn replaced(&mut self, bounds: ShadowBounds) {
        self.moved(bounds, f32::INFINITY);
    }

    /// What casts inside `bounds` now does so at another level of detail. Its shadow is much the
    /// same, so the maps take it up within half a second rather than at once.
    pub fn other_detail(&mut self, bounds: ShadowBounds) {
        self.detail.push(bounds);
    }

    /// Anything may have changed anywhere. Every map is drawn whole, in this picture and the next.
    pub fn everything(&mut self) {
        self.unknown = true;
    }

    pub(crate) fn boxes(&self) -> &[CastersMoved] {
        &self.moved
    }

    pub(crate) fn details(&self) -> &[ShadowBounds] {
        &self.detail
    }

    pub(crate) fn unknown(&self) -> bool {
        self.unknown
    }
}
