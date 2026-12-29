use super::*;

#[test]
fn same_sized_player_views_must_not_share_a_temporal_scaler() {
    let Some(crate::test_device::Opened {
        capabilities,
        queue,
        ..
    }) = crate::test_device::open(
        "independent MetalFX",
        Some(wgpu::Backend::Metal),
        crate::capabilities::DeviceProfile::Portable,
        &crate::capabilities::DeviceRestriction::default(),
    )
    else {
        return;
    };

    let factory = Factory::new(&capabilities, &queue, MetalFxProbe::None);
    let first = factory.extent(RenderViewId::PRIMARY, [320, 180]).unwrap();
    let next_slot = factory.extent(RenderViewId::PRIMARY, [320, 180]).unwrap();
    let second = factory
        .extent(RenderViewId::player(1).unwrap(), [320, 180])
        .unwrap();
    let agent = factory.extent(RenderViewId::AGENT, [320, 180]).unwrap();
    let mirror = factory
        .extent(RenderViewId::PRIMARY.monitor(0), [320, 180])
        .unwrap();
    assert!(!Arc::ptr_eq(&agent, &mirror));
    assert!(!Arc::ptr_eq(&mirror, &first));
    assert!(!Arc::ptr_eq(&agent, &second));
    assert!(Arc::ptr_eq(&first, &next_slot));
    assert!(!Arc::ptr_eq(&first, &second));
}
