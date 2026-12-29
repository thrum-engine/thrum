//! A place in a list of effects whose member comes and goes while the scene runs.

#[cfg(not(target_arch = "wasm32"))]
use crate::contribution::FeatureEffects as _;
use std::sync::{Arc, Mutex, PoisonError};

use crate::{
    contribution::{
        ContributionFrame, ContributionPasses, FeatureEntry, SceneDrawStage, SceneSurface,
    },
    runtime::FrameError,
};

type Member = Box<dyn FeatureEntry>;
type Post = Arc<Mutex<Option<Option<Member>>>>;

/// Where a host puts the member of [`FeatureTable::push_place`](super::FeatureTable::push_place).
/// A new member is prepared alone, before the next frame, along the path a change of quality takes:
/// submitted frames finish first, and the last picture stays up while the world runs on. A place
/// with no member adds no pass and draws nothing.
#[derive(Clone, Default)]
pub struct FeaturePlace(Post, crate::contribution::FeatureSlot);

impl FeaturePlace {
    /// Reserve a single named slot. Posts cannot accidentally install a different role.
    #[must_use]
    pub fn named(slot: crate::contribution::FeatureSlot) -> Self {
        Self(Post::default(), slot)
    }
    pub(super) const fn slot(&self) -> crate::contribution::FeatureSlot {
        self.1
    }
    /// Put a member here in place of the one there is, or leave the place empty.
    pub fn put(&self, member: Option<Box<dyn FeatureEntry>>) {
        if let Some(entry) = &member
            && self.1 != crate::contribution::FeatureSlot::Additional
            && entry.declared().slot != self.1
        {
            debug_assert!(false, "posted feature does not match the reserved slot");
            return;
        }
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(member);
    }

    pub(super) fn waits(&self) -> bool {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_some()
    }

    pub(super) fn take(&self) -> Option<Member> {
        let posted = self
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()?;
        Some(posted.unwrap_or_else(|| Box::new(Vacant)))
    }
}

/// The member of an empty place.
pub(super) struct Vacant;

impl crate::contribution::RenderFeature for Vacant {
    type ViewState = ();
    fn capabilities(&self) -> crate::contribution::FeatureCapabilities {
        use crate::contribution::{
            FeatureCapabilities, FeatureSlot, ShadowCapability, ViewSupport,
        };
        FeatureCapabilities {
            slot: FeatureSlot::Additional,
            shadows: ShadowCapability::None,
            views: ViewSupport::Primary,
            ray_instances: false,
        }
    }
    fn exchange_view(&mut self, (): &mut Self::ViewState) {}
}

impl crate::contribution::FeatureDraw for Vacant {
    fn draw_stages(&self) -> Vec<SceneDrawStage> {
        Vec::new()
    }
}
impl crate::contribution::FeatureLate for Vacant {}
impl crate::contribution::FeaturePicking for Vacant {}
impl crate::contribution::FeatureShadows for Vacant {}
impl crate::contribution::FeatureCameras for Vacant {}
impl crate::contribution::FeatureEffects for Vacant {}
impl crate::contribution::FeatureQuality for Vacant {}
impl FeatureEntry for Vacant {
    #[cfg(not(target_arch = "wasm32"))]
    fn supports_candidate_preparation(&self) -> bool {
        true
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn prepare_candidate(
        &self,
        _: &SceneSurface<'_>,
    ) -> Result<crate::contribution::ContributionCandidate, FrameError> {
        Ok(crate::contribution::ContributionCandidate::new(
            self.passes(),
            self.effect_graph(),
            |_: &mut Self| {},
        ))
    }

    fn passes(&self) -> ContributionPasses {
        ContributionPasses::default()
    }

    fn rebuild(&mut self, _: &SceneSurface<'_>) -> Result<(), FrameError> {
        Ok(())
    }

    fn encode_upload(&mut self, _: &mut wgpu::CommandEncoder, _: &ContributionFrame) {}
}

#[cfg(test)]
mod tests {
    use super::super::FeatureTable;
    use super::*;
    use crate::contribution::FeatureQuality as _;
    use crate::sun_path::SunPathProvider;

    struct Lake(Arc<Mutex<Vec<&'static str>>>, &'static str);

    impl crate::contribution::RenderFeature for Lake {
        type ViewState = ();
        fn capabilities(&self) -> crate::contribution::FeatureCapabilities {
            use crate::contribution::{
                FeatureCapabilities, FeatureSlot, ShadowCapability, ViewSupport,
            };
            FeatureCapabilities {
                slot: FeatureSlot::Additional,
                shadows: ShadowCapability::None,
                views: ViewSupport::Primary,
                ray_instances: false,
            }
        }
        fn exchange_view(&mut self, (): &mut Self::ViewState) {}
    }

    impl crate::contribution::FeatureDraw for Lake {}
    impl crate::contribution::FeatureLate for Lake {}
    impl crate::contribution::FeaturePicking for Lake {}
    impl crate::contribution::FeatureShadows for Lake {}
    impl crate::contribution::FeatureCameras for Lake {}
    impl crate::contribution::FeatureEffects for Lake {}
    impl crate::contribution::FeatureQuality for Lake {
        fn owns_sun_path(&self) -> bool {
            self.1 == "water"
        }
        fn stage_reprepare(&mut self, _: Option<&mut SunPathProvider>) {
            self.0.lock().unwrap().push(self.1);
        }
    }
    impl FeatureEntry for Lake {
        fn passes(&self) -> ContributionPasses {
            ContributionPasses {
                compute: true,
                ..ContributionPasses::default()
            }
        }

        fn rebuild(&mut self, _: &SceneSurface<'_>) -> Result<(), FrameError> {
            Ok(())
        }

        fn encode_upload(&mut self, _: &mut wgpu::CommandEncoder, _: &ContributionFrame) {}
    }

    #[test]
    fn member_removing_a_wood_or_rain_slot_keeps_the_water_lighting() {
        let mut provider = SunPathProvider::new("optical", 16, 4);
        let mut list = FeatureTable::new(Vec::new());
        let woods = FeaturePlace::default();
        woods.put(Some(Box::new(Lake(Arc::default(), "wood"))));
        list.push_place(woods.clone());
        woods.put(None);
        list.stage_reprepare(Some(&mut provider));
        assert!(provider.active().is_some());
        woods.put(Some(Box::new(Lake(Arc::default(), "water"))));
        list.stage_reprepare(Some(&mut provider));
        woods.put(None);
        list.stage_reprepare(Some(&mut provider));
        assert!(provider.active().is_none());
    }

    #[test]
    fn a_place_changes_its_member_alone_and_can_be_empty() {
        let staged = Arc::new(Mutex::new(Vec::new()));
        let member = |name| -> Box<dyn FeatureEntry> { Box::new(Lake(Arc::clone(&staged), name)) };
        let place = FeaturePlace::default();
        let mut list = FeatureTable::new(vec![member("sky")]);
        list.push_place(place.clone());
        let works = |list: &FeatureTable| list.entries[1].passes().compute;
        assert!(!works(&list) && !list.wants_reprepare(), "it starts empty");

        place.put(Some(member("first")));
        assert!(list.wants_reprepare());
        list.stage_reprepare(None);
        assert!(works(&list) && !list.wants_reprepare());
        assert_eq!(
            *staged.lock().unwrap(),
            ["first"],
            "the sky is not made again"
        );

        // Of two that are put before a picture, the last is shown.
        place.put(None);
        place.put(Some(member("third")));
        list.stage_reprepare(None);
        assert_eq!(*staged.lock().unwrap(), ["first", "third"]);
        place.put(None);
        list.stage_reprepare(None);
        assert!(!works(&list));

        // What is put before the list is made is there from the start.
        place.put(Some(member("fourth")));
        let mut list = FeatureTable::new(Vec::new());
        list.push_place(place);
        assert!(!list.wants_reprepare() && list.entries[0].passes().compute);
    }
}
