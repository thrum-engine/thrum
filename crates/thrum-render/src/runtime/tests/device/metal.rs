//! Metal-only device tests and the fixtures only they use.

use super::*;

/// Collect one timed report per in-flight slot and return each frame's pass buckets.
fn drain_timed(host: &mut Host) -> Vec<crate::timing::SceneGpuTimings> {
    drain_samples(host)
        .into_iter()
        .map(|sample| sample.gpu_pass_ns.expect("real Metal pass timestamps"))
        .collect()
}

/// Collect one timed report per in-flight slot, in submission order.
pub(super) fn drain_samples(host: &mut Host) -> Vec<FrameSample> {
    let mut frames = Vec::with_capacity(IN_FLIGHT);
    thrum_test_support::wait::until(
        "Metal frame report timed out",
        Duration::from_secs(10),
        || {
            if let Some(sample) = host.poll_completed().expect("poll Metal frame") {
                assert!(
                    !sample.timing_fault,
                    "Metal frame timestamp collection failed"
                );
                frames.push(sample);
            }
            (frames.len() >= IN_FLIGHT).then_some(())
        },
    );
    assert_eq!(host.pending_frames(), 0);
    frames
}

#[test]
fn metal_frustum_timestamps_drain_populated_then_empty_prefixes() {
    // Without Sun shadows: this one-cube fixture's shadow passes return invalid
    // Metal stamps in RenderWorld for Direct as well (pre-existing, reported to root).
    pollster::block_on(async {
        let Some(test_gpu) = thrum_test_support::gpu(
            "metal_frustum_timestamps_drain_populated_then_empty_prefixes",
            Some(wgpu::Backend::Metal),
        ) else {
            return;
        };
        let (capabilities, queue) = gpu(&test_gpu, 7).await;
        let mut host = culled_host(
            &capabilities,
            &queue,
            Policy::default(),
            CullMode::Frustum,
            false,
        )
        .await;
        assert_eq!(
            host.prepared
                .require_3d()
                .expect("3D scene")
                .camera_culling(),
            CullMode::Frustum
        );
        pending_slots(&mut host);
        assert_eq!(
            host.prepared
                .require_3d()
                .expect("3D scene")
                .active_instance_count(),
            1
        );
        let populated = drain_samples(&mut host);
        for sample in &populated {
            let counts = sample.camera_culling.expect("frustum counts");
            assert_eq!(
                (counts.mode, counts.active, counts.drawn),
                (CullMode::Frustum, 1, 1)
            );
            assert_eq!(counts.rejected(), 0);
        }
        for passes in populated
            .iter()
            .map(|sample| sample.gpu_pass_ns.as_ref().expect("timed"))
        {
            assert!(
                passes.forward() > 0.0,
                "forward includes the visibility pass"
            );
            assert!(
                passes.history() > 0.0,
                "the populated prefix publishes history"
            );
        }
        // The next submissions on the same slots carry an empty active prefix:
        // visibility still dispatches its offsets pass and stays timed.
        host.source_mut().empty = true;
        pending_slots(&mut host);
        assert_eq!(
            host.prepared
                .require_3d()
                .expect("3D scene")
                .active_instance_count(),
            0
        );
        let empty = drain_samples(&mut host);
        for sample in &empty {
            let counts = sample.camera_culling.expect("frustum counts");
            assert_eq!(
                (counts.active, counts.drawn),
                (0, 0),
                "an empty prefix lists nothing"
            );
        }
        for passes in empty
            .iter()
            .map(|sample| sample.gpu_pass_ns.as_ref().expect("timed"))
        {
            assert!(
                passes.forward() > 0.0,
                "visibility and the sky-free forward pass are timed"
            );
            assert_eq!(
                passes.history(),
                0.0,
                "there is no transform history to publish"
            );
        }
    });
}

/// Draws nothing and computes nothing: an attached contribution that
/// leaves the image unchanged.
struct Attached;

impl crate::contribution::RenderFeature for Attached {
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

impl crate::contribution::FeatureDraw for Attached {}
impl crate::contribution::FeatureLate for Attached {}
impl crate::contribution::FeaturePicking for Attached {}
impl crate::contribution::FeatureShadows for Attached {}
impl crate::contribution::FeatureCameras for Attached {}
impl crate::contribution::FeatureEffects for Attached {}
impl crate::contribution::FeatureQuality for Attached {}
impl crate::contribution::FeatureEntry for Attached {
    fn passes(&self) -> crate::contribution::ContributionPasses {
        crate::contribution::ContributionPasses::default()
    }
    fn rebuild(&mut self, _: &crate::contribution::SceneSurface<'_>) -> Result<(), FrameError> {
        Ok(())
    }
    fn encode_upload(
        &mut self,
        _: &mut wgpu::CommandEncoder,
        _: &crate::contribution::ContributionFrame,
    ) {
    }
}

/// Each slot's prepass instance count, read after its frame completed.
fn prepass_counts(host: &Host) -> Vec<u32> {
    host.active
        .slots
        .iter()
        .map(|slot| {
            let args = crate::synthetic::camera_culling::tests::prepass_args(
                slot.target.require_3d().expect("3D target"),
            )
            .expect("occlusion slot");
            let bytes =
                thrum_test_support::readback::buffer(&host.device, &host.queue, args, ..20);
            u32::from_le_bytes(bytes[4..8].try_into().expect("instance count"))
        })
        .collect()
}

fn capture(host: &mut Host) -> Vec<u8> {
    let mut pending = host.begin_capture().expect("capture");
    finish_capture(host, &mut pending)
}

#[test]
fn culled_modes_survive_surface_resize_and_device_replacement() {
    pollster::block_on(async {
        let Some(test_gpu) = thrum_test_support::gpu(
            "culled_modes_survive_surface_resize_and_device_replacement",
            Some(wgpu::Backend::Metal),
        ) else {
            return;
        };
        let (first, queue) = gpu(&test_gpu, 7).await;
        let (second, new_queue) = gpu(&test_gpu.fresh_adapter(), 8).await;
        let mut direct = culled_host(
            &second,
            &new_queue,
            Policy::default(),
            CullMode::Direct,
            false,
        )
        .await;
        let expected = capture(&mut direct);
        let mut direct_first =
            culled_host(&first, &queue, Policy::default(), CullMode::Direct, false).await;
        direct_first.resize_surface([96, 48]).expect("resize");
        let expected_first = capture(&mut direct_first);
        for mode in [CullMode::Frustum, CullMode::Occlusion] {
            let mut host = culled_host(&first, &queue, Policy::default(), mode, false).await;
            pending_slots(&mut host);
            drain_timed(&mut host);
            host.resize_surface([96, 48]).expect("resize");
            assert_eq!(
                host.prepared
                    .require_3d()
                    .expect("3D scene")
                    .camera_culling(),
                mode,
                "{mode:?} after resize"
            );
            pending_slots(&mut host);
            for sample in drain_samples(&mut host) {
                let counts = sample.camera_culling.expect("culled frames report counts");
                assert_eq!(counts.mode, mode, "{mode:?}: counts after resize");
            }
            // The render extent is the host's, so a resized presenter
            // leaves the capture equal to Direct's on the same device.
            assert_eq!(
                capture(&mut host),
                expected_first,
                "{mode:?} image after resize"
            );
            let mut candidate = host
                .device_prepare_inputs()
                .expect("inputs")
                .prepare(&second, &new_queue, Some(surface()))
                .await
                .expect("replacement");
            host.publish_device(&mut candidate).expect("publish");
            assert_eq!(host.generation, 8);
            assert_eq!(
                host.prepared
                    .require_3d()
                    .expect("3D scene")
                    .camera_culling(),
                mode,
                "{mode:?} after replacement"
            );
            // The replacement's slots time every pass of the mode's layout,
            // and its capture equals Direct on the same device.
            pending_slots(&mut host);
            for sample in drain_samples(&mut host) {
                let counts = sample.camera_culling.expect("culled frames report counts");
                assert_eq!(counts.mode, mode, "{mode:?}: counts after replacement");
            }
            assert_eq!(capture(&mut host), expected, "{mode:?} replacement image");
        }
    });
}

#[test]
fn metal_occlusion_timestamps_count_the_prepass_with_and_without_a_contribution() {
    pollster::block_on(async {
        let Some(test_gpu) = thrum_test_support::gpu(
            "metal_occlusion_timestamps_count_the_prepass_with_and_without_a_contribution",
            Some(wgpu::Backend::Metal),
        ) else {
            return;
        };
        let (capabilities, queue) = gpu(&test_gpu, 7).await;
        let mut direct = culled_host(
            &capabilities,
            &queue,
            Policy::default(),
            CullMode::Direct,
            false,
        )
        .await;
        let expected = capture(&mut direct);
        let mut host = culled_host(
            &capabilities,
            &queue,
            Policy::default(),
            CullMode::Occlusion,
            false,
        )
        .await;
        assert_eq!(
            host.prepared
                .require_3d()
                .expect("3D scene")
                .camera_culling(),
            CullMode::Occlusion
        );
        // Each frame's counts arrive on its own report, without waiting, and
        // match the prepass arguments its slot's GPU work wrote.
        let timed = |host: &mut Host, label: &str| {
            pending_slots(host);
            let samples = drain_samples(host);
            let prepass = prepass_counts(host);
            for (sample, &prepass) in samples.iter().zip(&prepass) {
                let passes = sample.gpu_pass_ns.as_ref().expect("timed");
                assert!(
                    passes.forward() > 0.0,
                    "{label}: forward and culling are timed"
                );
                let counts = sample.camera_culling.expect("occlusion counts");
                assert_eq!(
                    (counts.mode, counts.active, counts.drawn),
                    (CullMode::Occlusion, 1, 1),
                    "{label}: the cube is drawn once"
                );
                assert_eq!(counts.prepass, prepass, "{label}: prepass count");
            }
            prepass
        };
        // A cold frame has an empty prepass; the next one replays the cube.
        assert_eq!(timed(&mut host, "cold"), [0, 1]);
        assert_eq!(timed(&mut host, "still"), [1, 1]);
        assert_eq!(capture(&mut host), expected, "still capture equals Direct");
        // A contribution changes nothing: no fallback, the same lists.
        host.set_scene_contribution(Box::new(Attached))
            .expect("attach");
        assert_eq!(timed(&mut host, "contributed"), [1, 1]);
        assert_eq!(
            capture(&mut host),
            expected,
            "contributed capture equals Direct"
        );
        host.contribution = None;
        assert_eq!(timed(&mut host, "returned"), [1, 1]);
        assert_eq!(
            capture(&mut host),
            expected,
            "returned capture equals Direct"
        );
    });
}

#[test]
fn occlusion_keeps_a_blended_contribution_on_top() {
    pollster::block_on(async {
        let Some(test_gpu) = thrum_test_support::gpu(
            "occlusion_keeps_a_blended_contribution_on_top",
            Some(wgpu::Backend::Metal),
        ) else {
            return;
        };
        let (capabilities, queue) = gpu(&test_gpu, 7).await;
        let mut hosts = Vec::new();
        for mode in [CullMode::Direct, CullMode::Occlusion] {
            hosts
                .push(culled_host(&capabilities, &queue, Policy::default(), mode, false).await);
        }
        let plain = capture(&mut hosts[0]);
        for host in &mut hosts {
            host.set_scene_contribution(Box::new(
                crate::synthetic::camera_culling::tests::Veil::default(),
            ))
            .expect("veil");
        }
        let veiled = capture(&mut hosts[0]);
        let covered = veiled
            .as_chunks::<4>()
            .0
            .iter()
            .zip(plain.as_chunks::<4>().0)
            .filter(|(a, b)| a != b)
            .count();
        assert!(covered > 0, "the veil is visible");
        // Cold history: the contribution draws after the final list, as in
        // Direct, so the blend stays on top.
        assert_eq!(capture(&mut hosts[1]), veiled, "cold capture");
        for _ in 0..2 {
            pending_slots(&mut hosts[1]);
            drain_samples(&mut hosts[1]);
        }
        assert_eq!(capture(&mut hosts[1]), veiled, "settled capture");
    });
}

#[test]
fn culling_counts_never_hold_render_slots_or_cross_a_replacement() {
    pollster::block_on(async {
        let Some(test_gpu) = thrum_test_support::gpu(
            "culling_counts_never_hold_render_slots_or_cross_a_replacement",
            Some(wgpu::Backend::Metal),
        ) else {
            return;
        };
        let (first, queue) = gpu(&test_gpu, 7).await;
        let (second, new_queue) = gpu(&test_gpu.fresh_adapter(), 8).await;
        let mut host =
            culled_host(&first, &queue, Policy::default(), CullMode::Frustum, false).await;
        // A mapping callback that never arrives leaves frames retiring
        // without counts, and copies nothing into the busy buffer.
        for slot in &mut host.active.slots {
            slot.target
                .require_3d_mut()
                .expect("3D target")
                .stall_culling_stats(true);
        }
        for _ in 0..2 {
            pending_slots(&mut host);
            for sample in drain_samples(&mut host) {
                assert!(
                    sample.camera_culling.is_none(),
                    "a busy buffer counts nothing"
                );
            }
        }
        for slot in &mut host.active.slots {
            slot.target
                .require_3d_mut()
                .expect("3D target")
                .stall_culling_stats(false);
        }
        pending_slots(&mut host);
        for sample in drain_samples(&mut host) {
            let counts = sample.camera_culling.expect("counts resume");
            assert_eq!((counts.active, counts.drawn), (1, 1));
        }
        // Real mappings left pending on the old device: the new device's
        // empty prefix must be all that publishes.
        pending_slots(&mut host);
        let mut candidate = host
            .device_prepare_inputs()
            .expect("inputs")
            .prepare(&second, &new_queue, Some(surface()))
            .await
            .expect("replacement");
        host.publish_device(&mut candidate).expect("publish");
        assert_eq!(host.pending_frames(), 0, "the old slots are abandoned");
        host.source_mut().empty = true;
        pending_slots(&mut host);
        for sample in drain_samples(&mut host) {
            let counts = sample.camera_culling.expect("replacement counts");
            assert_eq!(
                (counts.mode, counts.active, counts.drawn),
                (CullMode::Frustum, 0, 0),
                "only the new device's frames publish counts"
            );
        }
    });
}

/// Submit one frame on `slot` and wait for its report.
fn one_frame(host: &mut Host, slot: usize) -> FrameSample {
    let mut report = host
        .advance(Duration::ZERO)
        .expect("world observation")
        .submit(None)
        .expect("no optional view");
    let frame = host.extract_serial(Duration::ZERO, 0, 0).expect("extract");
    host.submit_extracted(
        slot,
        &mut report,
        None,
        frame,
        super::super::super::Instant::now(),
    )
    .expect("slot submission");
    thrum_test_support::wait::until(
        "Metal frame report timed out",
        Duration::from_secs(10),
        || host.poll_completed().expect("poll Metal frame"),
    )
}

#[test]
fn a_late_mapping_is_never_attributed_to_the_next_frame_on_its_slot() {
    pollster::block_on(async {
        let Some(test_gpu) = thrum_test_support::gpu(
            "a_late_mapping_is_never_attributed_to_the_next_frame_on_its_slot",
            Some(wgpu::Backend::Metal),
        ) else {
            return;
        };
        let (capabilities, queue) = gpu(&test_gpu, 7).await;
        let mut host = culled_host(
            &capabilities,
            &queue,
            Policy::default(),
            CullMode::Frustum,
            false,
        )
        .await;
        // Frame A (one active slot) retires while its mapping still looks
        // pending, so it reports no count.
        let mut report = host
            .advance(Duration::ZERO)
            .expect("world observation")
            .submit(None)
            .expect("no optional view");
        let frame = host.extract_serial(Duration::ZERO, 0, 0).expect("extract");
        host.submit_extracted(
            0,
            &mut report,
            None,
            frame,
            super::super::super::Instant::now(),
        )
        .expect("frame A");
        let real = host.active.slots[0]
            .target
            .require_3d_mut()
            .expect("3D target")
            .defer_culling_mapping()
            .expect("Frustum counts");
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        let a = thrum_test_support::wait::until("frame A", Duration::from_secs(10), || {
            host.poll_completed().expect("poll A")
        });
        assert!(a.camera_culling.is_none(), "A retired before its count");
        // A's mapping shares frame A's deadline.
        thrum_test_support::wait::until(
            "A's mapping",
            deadline.saturating_duration_since(std::time::Instant::now()),
            || {
                if !crate::synthetic::OffscreenTarget::culling_mapping_pending(&real) {
                    return Some(());
                }
                host.device
                    .poll(wgpu::PollType::Wait {
                        submission_index: None,
                        timeout: Some(Duration::from_secs(10)),
                    })
                    .expect("A's mapping");
                None
            },
        );
        // Frame B (empty prefix) reuses the slot unarmed; A's settled
        // mapping becomes visible while B runs, and must not become B's.
        host.source_mut().empty = true;
        let mut report = host
            .advance(Duration::ZERO)
            .expect("world observation")
            .submit(None)
            .expect("no optional view");
        let frame = host.extract_serial(Duration::ZERO, 0, 0).expect("extract");
        host.submit_extracted(
            0,
            &mut report,
            None,
            frame,
            super::super::super::Instant::now(),
        )
        .expect("frame B");
        host.active.slots[0]
            .target
            .require_3d_mut()
            .expect("3D target")
            .reveal_culling_mapping(&real);
        let b = thrum_test_support::wait::until("frame B", Duration::from_secs(10), || {
            host.poll_completed().expect("poll B")
        });
        assert_eq!(
            b.camera_culling, None,
            "B was unarmed: A's count is not B's"
        );
        // The next frame on the slot is armed and reports its own count.
        let c = one_frame(&mut host, 0);
        let counts = c.camera_culling.expect("C counts");
        assert_eq!(
            (counts.mode, counts.active, counts.drawn),
            (CullMode::Frustum, 0, 0)
        );
    });
}

#[test]
fn metal_frame_timestamps_survive_an_empty_instance_set() {
    pollster::block_on(async {
        let Some(test_gpu) = thrum_test_support::gpu(
            "metal_frame_timestamps_survive_an_empty_instance_set",
            Some(wgpu::Backend::Metal),
        ) else {
            return;
        };
        let (capabilities, queue) = gpu(&test_gpu, 7).await;
        let mut host = host(
            &capabilities,
            &queue,
            Policy {
                empty: true,
                atmosphere: true,
                ..Policy::default()
            },
        )
        .await;
        pending_slots(&mut host);
        assert_eq!(
            host.prepared
                .require_3d()
                .expect("3D scene")
                .active_instance_count(),
            0
        );
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        for _ in 0..IN_FLIGHT {
            // Every in-flight frame shares the one deadline.
            let sample = thrum_test_support::wait::until(
                "Metal frame report",
                deadline.saturating_duration_since(std::time::Instant::now()),
                || host.poll_completed().expect("poll Metal frame"),
            );
            assert!(
                !sample.timing_fault,
                "Metal frame timestamp collection failed"
            );
            assert!(sample.camera_culling.is_none(), "Direct lists nothing");
            let passes = sample
                .gpu_pass_ns
                .as_ref()
                .expect("real Metal pass timestamps");
            assert!(
                passes.forward() > 0.0,
                "the sky still executes the forward pass"
            );
            assert_eq!(
                passes.history(),
                0.0,
                "there is no transform history to publish"
            );
        }
    });
}
