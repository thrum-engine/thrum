use super::*;
use std::sync::{
    Arc,
    atomic::{AtomicU32, Ordering},
};

struct Pane(FeatureSlot, Arc<AtomicU32>);

impl RenderFeature for Pane {
    type ViewState = u32;
    fn capabilities(&self) -> FeatureCapabilities {
        FeatureCapabilities {
            slot: self.0,
            shadows: ShadowCapability::None,
            views: ViewSupport::Primary,
            ray_instances: false,
        }
    }
    fn exchange_view(&mut self, saved: &mut u32) {
        *saved = self.1.swap(*saved, Ordering::Relaxed);
    }
}
impl crate::contribution::FeatureDraw for Pane {}
impl crate::contribution::FeatureLate for Pane {}
impl crate::contribution::FeaturePicking for Pane {}
impl crate::contribution::FeatureShadows for Pane {}
impl crate::contribution::FeatureCameras for Pane {}
impl crate::contribution::FeatureEffects for Pane {}
impl crate::contribution::FeatureQuality for Pane {}
impl FeatureEntry for Pane {
    fn rebuild(&mut self, _: &SceneSurface<'_>) -> Result<(), FrameError> {
        Ok(())
    }
    fn passes(&self) -> ContributionPasses {
        ContributionPasses::default()
    }
    fn encode_upload(&mut self, _: &mut wgpu::CommandEncoder, _: &ContributionFrame) {}
}

#[test]
fn tables_flatten_and_replacing_water_invalidates_only_its_camera_histories() {
    let water = Arc::new(AtomicU32::new(10));
    let trees = Arc::new(AtomicU32::new(20));
    let mut table = FeatureTable::new(vec![
        Box::new(Pane(FeatureSlot::Woods, Arc::clone(&trees))),
        Box::new(FeatureTable::new(vec![Box::new(Pane(
            FeatureSlot::Water,
            Arc::clone(&water),
        ))])),
    ]);
    assert_eq!(table.position(FeatureSlot::Water), Some(1));
    assert_eq!(table.position(FeatureSlot::Woods), Some(0));
    let mut first = TableViews::default();
    let mut second = TableViews::default();
    table.exchange_view(&mut first);
    assert_eq!(water.swap(30, Ordering::Relaxed), 0);
    assert_eq!(trees.swap(40, Ordering::Relaxed), 0);
    table.exchange_view(&mut second);
    table.exchange_view(&mut first);
    assert_eq!(water.load(Ordering::Relaxed), 10);
    assert_eq!(trees.load(Ordering::Relaxed), 20);
    let fresh = Arc::new(AtomicU32::new(0));
    table.push(Box::new(Pane(FeatureSlot::Water, Arc::clone(&fresh))));
    assert_eq!(table.entries.len(), 2);
    table.exchange_view(&mut second);
    assert_eq!(fresh.load(Ordering::Relaxed), 0);
    assert_eq!(trees.load(Ordering::Relaxed), 40);
}

#[test]
fn same_numbered_slot_in_another_table_cannot_claim_old_history() {
    let mut saved = TableViews::default();
    let old = Arc::new(AtomicU32::new(71));
    let mut first =
        FeatureTable::new(vec![Box::new(Pane(FeatureSlot::Water, Arc::clone(&old)))]);
    first.exchange_view(&mut saved);
    drop(first);

    let fresh = Arc::new(AtomicU32::new(18));
    let mut second =
        FeatureTable::new(vec![Box::new(Pane(FeatureSlot::Water, Arc::clone(&fresh)))]);
    second.exchange_view(&mut saved);
    assert_eq!(
        fresh.load(Ordering::Relaxed),
        0,
        "the second table needs a cold camera"
    );
    second.exchange_view(&mut saved);
    assert_eq!(
        fresh.load(Ordering::Relaxed),
        18,
        "the new camera still round trips"
    );
}

#[test]
fn an_additional_place_cannot_install_a_second_water() {
    let place = FeaturePlace::default();
    place.put(Some(Box::new(Pane(FeatureSlot::Water, Arc::default()))));
    let mut table = FeatureTable::new(vec![Box::new(Pane(FeatureSlot::Water, Arc::default()))]);
    table.push_place(place);
    assert_eq!(
        table
            .entries
            .iter()
            .filter(|entry| entry.declared().slot == FeatureSlot::Water)
            .count(),
        1
    );
}

#[test]
fn a_place_cannot_install_another_forwarding_table() {
    let place = FeaturePlace::default();
    place.put(Some(Box::new(FeatureTable::new(vec![Box::new(Pane(
        FeatureSlot::Water,
        Arc::default(),
    ))]))));
    let mut table = FeatureTable::default();
    table.push_place(place);
    assert!(
        !table
            .entries
            .iter()
            .any(|entry| (entry.as_ref() as &dyn std::any::Any).is::<FeatureTable>())
    );
}

#[test]
fn refusing_a_mismatched_post_preserves_the_accepted_member() -> Result<(), FrameError> {
    use crate::contribution::FeatureQuality as _;
    let place = FeaturePlace::named(FeatureSlot::Rain);
    let mut table = FeatureTable::default();
    table.push_place(place.clone());
    let next = Arc::new(AtomicU32::new(32));
    place.try_put(Some(Box::new(Pane(FeatureSlot::Rain, Arc::clone(&next)))))?;
    assert!(
        place
            .try_put(Some(Box::new(Pane(FeatureSlot::Water, Arc::default()))))
            .is_err()
    );
    table.stage_reprepare(None);
    table.exchange_view(&mut TableViews::default());
    assert_eq!(next.load(Ordering::Relaxed), 0);
    assert!(table.position(FeatureSlot::Water).is_none());
    Ok(())
}

#[test]
fn flattened_places_follow_their_slot_until_an_explicit_replacement() {
    use crate::contribution::FeatureQuality as _;
    let place = FeaturePlace::named(FeatureSlot::Rain);
    let mut inner = FeatureTable::default();
    inner.push_place(place.clone());
    let mut table = FeatureTable::new(vec![Box::new(inner)]);
    place.put(Some(Box::new(Pane(FeatureSlot::Rain, Arc::default()))));
    assert!(table.wants_reprepare());
    table.stage_reprepare(None);
    table.push(Box::new(Pane(FeatureSlot::Rain, Arc::default())));
    place.put(None);
    assert!(!table.wants_reprepare());
    assert_eq!(table.position(FeatureSlot::Rain), Some(0));
}
