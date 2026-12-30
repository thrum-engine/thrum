#[cfg(target_os = "macos")]
use super::super::*;

#[cfg(target_os = "macos")]
fn half_to_f32(bits: u16) -> f32 {
    let sign = u32::from(bits & 0x8000) << 16;
    let exponent = u32::from((bits >> 10) & 0x1f);
    let fraction = u32::from(bits & 0x03ff);
    if exponent == 0 {
        let value = f32::from(bits & 0x03ff) * 2.0_f32.powi(-24);
        return if sign == 0 { value } else { -value };
    }
    f32::from_bits(sign | ((exponent + 112) << 23) | (fraction << 13))
}

#[cfg(target_os = "macos")]
fn submitted_motion_x(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    prepared: &mut PreparedSynthetic,
    target: &mut OffscreenTarget,
    scene: &SyntheticScene,
    changed: &[u32],
    x: u32,
) -> f32 {
    submitted_motion_x_at_alpha(device, queue, prepared, target, scene, changed, x, 1.0)
}

#[cfg(target_os = "macos")]
fn submitted_motion_x_at_alpha(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    prepared: &mut PreparedSynthetic,
    target: &mut OffscreenTarget,
    scene: &SyntheticScene,
    changed: &[u32],
    x: u32,
    alpha: f32,
) -> f32 {
    prepared
        .update_frame(
            queue,
            target,
            scene,
            FrameLighting::Diagnostic(SyntheticLight::default()),
            alpha,
        )
        .expect("live view");
    prepared
        .upload_instances(queue, &scene.instances, changed)
        .expect("instance upload");
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    prepared
        .encode(&mut encoder, 41, target, None)
        .expect("scene with motion");
    let readback = thrum_test_support::readback::Readback::texture(
        device,
        &mut encoder,
        target
            .textures
            .texture(&target.plan.ids.motion)
            .expect("motion target"),
        thrum_test_support::readback::Mip::level(0),
        ..,
    );
    let submission = queue.submit([encoder.finish()]);
    prepared.commit_frame();
    let mapped = readback.wait(device, submission);
    let offset = 32 * 256 + x as usize * 4;
    half_to_f32(u16::from_le_bytes(
        mapped[offset..offset + 2].try_into().unwrap(),
    ))
}

#[cfg(target_os = "macos")]
#[test]
fn metal_motion_history_uses_interpolated_display_samples() {
    pollster::block_on(async {
        let Some(crate::test_device::Opened { device, queue, .. }) = crate::test_device::open(
            "metal_motion_history_uses_interpolated_display_samples",
            None,
            crate::capabilities::DeviceProfile::Portable,
            &tests::support::NO_FEATURES,
        ) else {
            return;
        };
        let mut scene = SyntheticScene::grid(1).expect("one instance");
        let mut prepared = PreparedSynthetic::prepare(&device, &queue, 41, &scene)
            .await
            .expect("scene pipeline");
        let mut target = OffscreenTarget::new(&device, &prepared, 64, 64).expect("target");
        prepared.synchronize_history(&queue, 1, 0);
        submitted_motion_x(&device, &queue, &mut prepared, &mut target, &scene, &[], 32);
        scene.instances[0].previous[3][0] = 0.0;
        scene.instances[0].current[3][0] = 0.2;
        let half = submitted_motion_x_at_alpha(
            &device,
            &queue,
            &mut prepared,
            &mut target,
            &scene,
            &[0],
            35,
            0.5,
        );
        assert!((half + 3.2).abs() < 0.5, "half-step motion: {half}");
        let three_quarters = submitted_motion_x_at_alpha(
            &device,
            &queue,
            &mut prepared,
            &mut target,
            &scene,
            &[],
            37,
            0.75,
        );
        assert!(
            (three_quarters + 1.6).abs() < 0.5,
            "motion must follow the last submitted display sample: {three_quarters}"
        );
    });
}

#[cfg(target_os = "macos")]
#[test]
fn metal_motion_history_follows_submitted_frames_and_resets() {
    pollster::block_on(async {
        let Some(crate::test_device::Opened { device, queue, .. }) = crate::test_device::open(
            "metal_motion_history_follows_submitted_frames_and_resets",
            None,
            crate::capabilities::DeviceProfile::Portable,
            &tests::support::NO_FEATURES,
        ) else {
            return;
        };
        let mut scene = SyntheticScene::grid(1).expect("one instance");
        let mut prepared = PreparedSynthetic::prepare(&device, &queue, 41, &scene)
            .await
            .expect("scene pipeline");
        let mut target = OffscreenTarget::new(&device, &prepared, 64, 64).expect("target");
        prepared.synchronize_history(&queue, 1, 0);
        assert_eq!(
            submitted_motion_x(&device, &queue, &mut prepared, &mut target, &scene, &[], 32)
                .to_bits(),
            65504.0_f32.to_bits()
        );
        scene.instances[0].current[3][0] = 0.2;
        let moved = submitted_motion_x(
            &device,
            &queue,
            &mut prepared,
            &mut target,
            &scene,
            &[0],
            38,
        );
        assert!(
            (moved + 6.4).abs() < 0.5,
            "history-pixel minus current-pixel: {moved}"
        );
        scene.instances[0].current[3][0] = 0.4;
        scene.view = scene.view.with_history_reset(true);
        prepared
            .update_frame(
                &queue,
                &mut target,
                &scene,
                FrameLighting::Diagnostic(SyntheticLight::default()),
                1.0,
            )
            .expect("abandoned view update");
        prepared
            .upload_instances(&queue, &scene.instances, &[0])
            .expect("abandoned instance upload");
        let mut abandoned =
            device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        prepared
            .encode(&mut abandoned, 41, &target, None)
            .expect("abandoned encode");
        drop(abandoned);
        queue.submit([]);
        scene.view = scene.view.with_history_reset(false);
        scene.instances[0].current[3][0] = 0.6;
        let after_drop = submitted_motion_x(
            &device,
            &queue,
            &mut prepared,
            &mut target,
            &scene,
            &[0],
            50,
        );
        assert!(
            (after_drop + 12.8).abs() < 0.5,
            "a dropped cut must preserve submitted history: {after_drop}"
        );
        scene.instances[0].set_generation(2);
        let reused = submitted_motion_x(
            &device,
            &queue,
            &mut prepared,
            &mut target,
            &scene,
            &[0],
            50,
        );
        assert!(
            reused.to_bits() == 65504.0_f32.to_bits(),
            "reused generation resets motion: {reused}"
        );
        prepared.synchronize_history(&queue, 2, 0);
        let reset =
            submitted_motion_x(&device, &queue, &mut prepared, &mut target, &scene, &[], 50);
        assert!(
            reset.to_bits() == 65504.0_f32.to_bits(),
            "world epoch resets motion: {reset}"
        );
        scene.instances[0].current[3][0] = 0.7;
        scene.view = SyntheticView::default().with_history_reset(true);
        let cut = submitted_motion_x(
            &device,
            &queue,
            &mut prepared,
            &mut target,
            &scene,
            &[0],
            54,
        );
        assert!(
            cut.to_bits() == 65504.0_f32.to_bits(),
            "camera cut resets motion: {cut}"
        );

        let mut compacted_scene = SyntheticScene::grid(2).expect("two instances");
        for instance in &mut compacted_scene.instances {
            instance.current[3][1] = 0.0;
            instance.previous = instance.current;
        }
        let mut compacted = PreparedSynthetic::prepare(&device, &queue, 41, &compacted_scene)
            .await
            .expect("two-instance scene");
        let mut compacted_target =
            OffscreenTarget::new(&device, &compacted, 64, 64).expect("two-instance target");
        submitted_motion_x(
            &device,
            &queue,
            &mut compacted,
            &mut compacted_target,
            &compacted_scene,
            &[],
            46,
        );
        compacted_scene.instances[0].deactivate();
        compacted_scene.instances[1].set_audience(0b0000_0001, true);
        let after_compaction = submitted_motion_x(
            &device,
            &queue,
            &mut compacted,
            &mut compacted_target,
            &compacted_scene,
            &[0, 1],
            46,
        );
        assert!(
            after_compaction.abs() < 0.001,
            "a stationary bystander keeps its motion vector across compaction: {after_compaction}"
        );
    });
}

#[cfg(target_os = "macos")]
#[test]
fn two_dressed_partitions_keep_casters_picks_and_motion_separate() {
    pollster::block_on(async {
        let Some(crate::test_device::Opened { device, queue, .. }) = crate::test_device::open(
            "two_dressed_partitions_keep_casters_picks_and_motion_separate",
            None,
            crate::capabilities::DeviceProfile::Portable,
            &tests::support::NO_FEATURES,
        ) else {
            return;
        };
        for mode in [CullMode::Direct, CullMode::Frustum, CullMode::Occlusion] {
            let mut scene = SyntheticScene::grid(4).expect("two owners with one override each");
            scene.override_base = Some(2);
            scene.camera_culling = mode;
            for (i, part) in scene.instances.iter_mut().enumerate() {
                part.current[3][1] = 0.0;
                part.previous = part.current;
                if i < 2 {
                    part.set_audience(2, true);
                } else {
                    part.set_audience(1, false);
                }
            }
            let mut prepared = PreparedSynthetic::prepare(&device, &queue, 41, &scene)
                .await
                .expect("scene with two partitions");
            let mut target = OffscreenTarget::new(&device, &prepared, 64, 64).unwrap();
            submitted_motion_x(&device, &queue, &mut prepared, &mut target, &scene, &[], 46);
            scene.instances[0].deactivate();
            scene.instances[2].deactivate();
            scene.instances[3].current[3][0] += 0.1;
            let moved = submitted_motion_x(
                &device,
                &queue,
                &mut prepared,
                &mut target,
                &scene,
                &[0, 2, 3],
                50,
            );
            assert!(
                (moved + 3.2).abs() < 0.5,
                "{mode:?} override motion {moved}"
            );
            let upload = &prepared.instance_upload;
            assert_eq!(upload.draw_ranges().collect::<Vec<_>>(), [0..1, 2..3]);
            assert_eq!(
                upload
                    .active_rows()
                    .map(|(slot, _)| slot)
                    .collect::<Vec<_>>(),
                [1]
            );
            assert_eq!(upload.visible_part(0, 1), None);
            assert_eq!(upload.visible_part(0, 2), Some(1));
            assert_eq!(upload.visible_part(2, 1), Some(3));
            assert_eq!(upload.visible_part(2, 2), None);
            scene.instances[1].deactivate();
            scene.instances[3].current[3][0] += 0.1;
            let moved = submitted_motion_x(
                &device,
                &queue,
                &mut prepared,
                &mut target,
                &scene,
                &[1, 3],
                53,
            );
            assert!(
                (moved + 3.2).abs() < 0.5,
                "{mode:?} no canonical rows {moved}"
            );
            assert_eq!(prepared.instance_upload.active_count(), 0);
            assert_eq!(prepared.active_instance_count(), 1);
        }
    });
}

#[cfg(target_os = "macos")]
#[test]
fn player_cameras_share_scene_buffers_and_retain_separate_samples() {
    pollster::block_on(async {
        let Some(crate::test_device::Opened { device, queue, .. }) = crate::test_device::open(
            "player_cameras_share_scene_buffers_and_retain_separate_samples",
            None,
            crate::capabilities::DeviceProfile::Portable,
            &tests::support::NO_FEATURES,
        ) else {
            return;
        };
        let mut scene = SyntheticScene::grid(1).expect("one shared mesh");
        let mut prepared = PreparedSynthetic::prepare(&device, &queue, 41, &scene)
            .await
            .unwrap();
        let mesh = prepared.instance_upload.buffer().clone();
        let mut first = OffscreenTarget::new(&device, &prepared, 64, 64).unwrap();
        let second_id = crate::history::RenderViewId::player(1).unwrap();
        let mut other = prepared.prepare_view(second_id, &scene).unwrap();
        let eye = prepared.mounted.exposure.eye.clone();
        let samples = prepared.mounted.exposure.samples.clone();
        let moved = submitted_motion_x(&device, &queue, &mut prepared, &mut first, &scene, &[], 32);
        assert!(moved > 65000.0);
        let primary_key = prepared.mounted.history.key().unwrap();
        prepared.exchange_view(&mut other).unwrap();
        assert_eq!(other.id(), crate::history::RenderViewId::PRIMARY);
        assert_eq!(&mesh, prepared.instance_upload.buffer());
        assert_ne!(eye, prepared.mounted.exposure.eye);
        assert_ne!(samples, prepared.mounted.exposure.samples);
        assert!(matches!(
            prepared.check_owner(&first),
            Err(RenderError::StaleTarget)
        ));
        let mut second = OffscreenTarget::new(&device, &prepared, 64, 64).unwrap();
        scene.view = SyntheticView::default().with_exposure(0.25).unwrap();
        scene.instances[0].current[3][0] = 0.1;
        let moved = submitted_motion_x(
            &device,
            &queue,
            &mut prepared,
            &mut second,
            &scene,
            &[0],
            35,
        );
        assert!(moved > 65000.0);
        assert_ne!(
            prepared.mounted.history.key().unwrap().view,
            primary_key.view
        );
        prepared.exchange_view(&mut other).unwrap();
        assert_eq!(other.id(), second_id);
        assert_eq!(prepared.mounted.exposure.eye, eye);
        assert_eq!(prepared.mounted.exposure.samples, samples);
        scene.view = SyntheticView::default();
        scene.instances[0].current[3][0] = 0.2;
        let moved =
            submitted_motion_x(&device, &queue, &mut prepared, &mut first, &scene, &[0], 38);
        assert!(
            (moved + 6.4).abs() < 0.5,
            "first eye uses its own transform: {moved}"
        );
        prepared.exchange_view(&mut other).unwrap();
        let moved =
            submitted_motion_x(&device, &queue, &mut prepared, &mut second, &scene, &[], 38);
        assert!(
            (moved + 3.2).abs() < 0.5,
            "second eye uses its own transform: {moved}"
        );
        let mut stranger = PreparedSynthetic::prepare(&device, &queue, 41, &scene)
            .await
            .unwrap();
        let third = OffscreenTarget::new(&device, &stranger, 64, 64).unwrap();
        let parked = other.id();
        assert!(matches!(
            stranger.exchange_view(&mut other),
            Err(RenderError::GraphPassMismatch)
        ));
        // Both worlds must be able to submit their original targets after refusal.
        stranger.check_owner(&third).unwrap();
        assert_eq!(other.id(), parked);
        prepared.check_owner(&second).unwrap();
        prepared.exchange_view(&mut other).unwrap();
        prepared.check_owner(&first).unwrap();
        assert_eq!(other.id(), second_id);
    });
}
