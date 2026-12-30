//! Temporarily remove one request. A failed preparation restores the
//! previous requests, including any earlier omission.

use super::PicturePart;
use crate::capabilities::{AmbientOcclusionRequest, GlobalIlluminationRequest, ReflectionsRequest};
use crate::synthetic::SyntheticScene;

/// What a scene asked for before a part was left out.
#[derive(Clone, Copy, PartialEq)]
struct Requests {
    sun_shadows: bool,
    lamp_shadows: bool,
    ambient_occlusion: AmbientOcclusionRequest,
    global_illumination: GlobalIlluminationRequest,
    reflections: ReflectionsRequest,
}

impl Requests {
    fn of(scene: &SyntheticScene) -> Self {
        Self {
            sun_shadows: scene.sun_shadows,
            lamp_shadows: scene.lamp_shadows,
            ambient_occlusion: scene.ambient_occlusion,
            global_illumination: scene.global_illumination,
            reflections: scene.reflections,
        }
    }

    fn put(self, scene: &mut SyntheticScene) {
        scene.sun_shadows = self.sun_shadows;
        scene.lamp_shadows = self.lamp_shadows;
        scene.ambient_occlusion = self.ambient_occlusion;
        scene.global_illumination = self.global_illumination;
        scene.reflections = self.reflections;
    }

    const fn without(mut self, part: PicturePart) -> Self {
        match part {
            PicturePart::SunShadows => self.sun_shadows = false,
            PicturePart::ContactShading => self.ambient_occlusion = AmbientOcclusionRequest::Off,
            PicturePart::BouncedLight => self.global_illumination = GlobalIlluminationRequest::Off,
            PicturePart::Reflections => self.reflections = ReflectionsRequest::Off,
            PicturePart::LampShadows => self.lamp_shadows = false,
            // The view carries it, so nothing is prepared again.
            PicturePart::Bloom => {}
        }
        self
    }
}

/// The part now missing, and the requests to put back.
#[derive(Clone, Copy)]
pub(crate) struct LeftOut {
    part: PicturePart,
    requests: Requests,
}

impl LeftOut {
    /// Whether the view carries the missing part, so no preparation left it out.
    pub(crate) fn is_bloom(self) -> bool {
        self.part == PicturePart::Bloom
    }
}

pub(crate) struct Change {
    current: Requests,
    selected: Option<LeftOut>,
    rebuild: bool,
}

impl Change {
    pub(crate) fn apply(
        scene: &mut SyntheticScene,
        previous: Option<LeftOut>,
        part: Option<PicturePart>,
    ) -> Self {
        let current = Requests::of(scene);
        let whole = previous.map_or(current, |left| left.requests);
        let next = part.map_or(whole, |part| whole.without(part));
        next.put(scene);
        Self {
            current,
            selected: part.map(|part| LeftOut {
                part,
                requests: whole,
            }),
            // Bloom alone changes no scene request.
            rebuild: current != next,
        }
    }

    pub(crate) fn needs_preparation(&self) -> bool {
        self.rebuild
    }

    pub(crate) fn restore(self, scene: &mut SyntheticScene) {
        self.current.put(scene);
    }

    pub(crate) fn commit(self) -> Option<LeftOut> {
        self.selected
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refusing_a_second_omission_restores_the_first_and_preserves_the_original() {
        let mut scene = SyntheticScene::grid(1).expect("one row");
        scene.sun_shadows = true;
        scene.lamp_shadows = true;
        let first = Change::apply(&mut scene, None, Some(PicturePart::SunShadows));
        assert!(first.needs_preparation());
        let installed = first.commit();
        let other = Change::apply(&mut scene, installed, Some(PicturePart::LampShadows));
        assert!(other.needs_preparation());
        assert!(scene.sun_shadows && !scene.lamp_shadows);
        other.restore(&mut scene);
        assert!(!scene.sun_shadows && scene.lamp_shadows);
        let full = Change::apply(&mut scene, installed, None);
        assert!(full.needs_preparation());
        assert!(full.commit().is_none());
        assert!(scene.sun_shadows && scene.lamp_shadows);
        let bloom = Change::apply(&mut scene, None, Some(PicturePart::Bloom));
        assert!(!bloom.needs_preparation());
        assert!(bloom.commit().is_some_and(LeftOut::is_bloom));
    }
}
