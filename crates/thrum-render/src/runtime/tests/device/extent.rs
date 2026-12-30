use super::*;
use crate::error::{FrameGpuError, RenderError};
use crate::synthetic::CaptureSource;

fn retire(host: &mut Host) {
    // Each poll gets what is left of the one deadline, as before the conversion.
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    thrum_test_support::wait::until(
        "extent frames did not retire",
        Duration::from_secs(10),
        || {
            if host.pending_frames() == 0 {
                return Some(());
            }
            let timeout = deadline.saturating_duration_since(std::time::Instant::now());
            if timeout.is_zero() {
                return None;
            }
            host.device
                .poll(wgpu::PollType::Wait {
                    submission_index: None,
                    timeout: Some(timeout),
                })
                .expect("complete frames");
            while host.poll_completed().expect("completion").is_some() {}
            None
        },
    );
}

pub(super) fn verify(host: &mut Host, extent: [u32; 2]) {
    let encoded = host
        .advance(Duration::ZERO)
        .expect("advance")
        .encode_scene()
        .expect("encode");
    let frame = encoded.frame_extent().expect("actual frame");
    assert_eq!(frame.attachments, [extent; 4]);
    assert_eq!(frame.source, extent);
    assert_eq!(frame.destination, extent);
    assert_eq!(frame.viewport, [0, 0, extent[0], extent[1]]);
    // Policy's forward-facing camera gives a diagonal projection.
    assert!(
        (frame.view_projection[1][1] / frame.view_projection[0][0]
            - extent[0] as f32 / extent[1] as f32)
            .abs()
            < 1e-5
    );
    assert!((frame.view_projection[1][1] - 1.0 / 0.5_f32.tan()).abs() < 1e-5);
    encoded.submit(None).expect("submit");
    assert!(host.scene.recipe().view.history_reset());
    retire(host);
    assert!(!host.active.history_reset_pending.resets_history());
}

#[test]
fn portable_launch_graph_survives_endpoint_warmup_and_retired_first_target() {
    pollster::block_on(async {
        let Some(test_gpu) = thrum_test_support::gpu(
            "portable_launch_graph_survives_endpoint_warmup_and_retired_first_target",
            None,
        ) else {
            return;
        };
        let (capabilities, queue) = gpu(&test_gpu, 7).await;
        let mut host = host(&capabilities, &queue, Policy::default()).await;
        let startup_graph = host.scene_graph().expect("initial graph");
        assert_eq!(capabilities.pool().retained_bytes(), 0);
        host.render_once().expect("cook residency endpoint draw");
        let resident = capabilities.pool().retained_bytes();
        assert!(resident > 0, "an endpoint draw is a submission");
        let retired = host
            .advance(Duration::ZERO)
            .expect("first display callback")
            .skip()
            .expect("retire its expired display target");
        assert!(!retired.submitted);
        assert_eq!(host.last_submission(), None);
        assert_eq!(
            host.scene_graph()
                .expect("launch identity before the first live submission")
                .pass_names()
                .collect::<Vec<_>>(),
            startup_graph.pass_names().collect::<Vec<_>>(),
        );
        assert!(host.scene_graph_variant(true).is_ok());
        let [width, height] = host.active.render_extent;
        let pixels = host.capture_pixels().expect("validated endpoint readback");
        assert_eq!(capabilities.pool().retained_bytes(), resident);
        assert_eq!(pixels.len(), (width * height * 4) as usize);
        let encoded = host
            .advance(Duration::ZERO)
            .expect("next display callback")
            .encode_scene()
            .expect("prepare the first live frame");
        assert_eq!(
            encoded.frame_extent().unwrap().attachments,
            [[width, height]; 4]
        );
        assert!(
            encoded
                .submit(None)
                .expect("first live submission")
                .submitted
        );
    });
}

#[test]
fn portable_launch_graph_rejects_stale_variants_after_live_capture() {
    pollster::block_on(async {
        let Some(test_gpu) = thrum_test_support::gpu(
            "portable_launch_graph_rejects_stale_variants_after_live_capture",
            Some(wgpu::Backend::Metal),
        ) else {
            return;
        };
        let (capabilities, queue) = gpu(&test_gpu, 7).await;
        let mut host = culled_host(
            &capabilities,
            &queue,
            Policy {
                atmosphere: true,
                night_stars: Some(false),
                ..Policy::default()
            },
            CullMode::Direct,
            false,
        )
        .await;
        for stars in [false, true] {
            host.source.night_stars = Some(stars);
            assert!(
                host.advance(Duration::ZERO)
                    .expect("display request")
                    .encode_scene()
                    .expect("prepared view")
                    .submit(None)
                    .expect("ordinary submission")
                    .submitted
            );
            for capture in [false, true] {
                let graph = host.scene_graph_variant(capture).expect("live graph");
                assert_eq!(
                    graph.pass_names().any(|name| name == "atmosphere stars"),
                    stars
                );
            }
        }
        let submission = host.last_submission();
        assert_eq!(submission, Some(1));
        host.capture_pixels().expect("detached endpoint readback");
        assert_eq!(host.last_submission(), submission);
        for capture in [false, true] {
            assert!(
                matches!(
                    host.scene_graph_variant(capture),
                    Err(FrameError::Gpu {
                        operation: "graph inspection",
                        error: FrameGpuError::Render(RenderError::StaleTarget),
                    })
                ),
                "a stale slot must not report its graph as the last submitted variant"
            );
        }
    });
}

#[test]
fn coupled_extent_changes_real_targets_projection_and_history_atomically() {
    pollster::block_on(async {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let Some(test_gpu) = thrum_test_support::gpu_on(
            "coupled_extent_changes_real_targets_projection_and_history_atomically",
            &instance,
        ) else {
            return;
        };
        let (capabilities, queue) = gpu(&test_gpu, 7).await;
        let mut host = host(&capabilities, &queue, Policy::default()).await;
        let device = host.device.clone();
        let world = host.world.source();
        let mut stale_visual = host
            .visual_prepare_inputs()
            .prepare(
                FrameLighting::Diagnostic(SyntheticLight::default()),
                0.125,
                None,
            )
            .await
            .expect("old-grid visual");
        for extent in [[48, 96], [96, 48], [48, 96]] {
            assert!(host.resize_scene_surface(extent).expect("coupled resize"));
            assert!(host.active.history_reset_pending.resets_history());
            let target = host.active.slots[0]
                .target
                .require_3d()
                .expect("3D target")
                .output_view()
                .clone();
            let revision = host.presenter_generation;
            assert!(host.resize_scene_surface(extent).expect("same extent"));
            assert_eq!(
                host.active.slots[0]
                    .target
                    .require_3d()
                    .expect("3D target")
                    .output_view(),
                &target,
                "same grid reuses resources"
            );
            assert_eq!(host.presenter_generation, revision);
            verify(&mut host, extent);
            assert_eq!(host.world.source(), world);
            assert_eq!(host.device, device);
            assert!(host.prepared.capabilities().matches(&device));
        }
        assert!(
            host.publish_visual(&mut stale_visual).is_err(),
            "old-size candidates cannot publish"
        );
        let target = host.active.slots[0]
            .target
            .require_3d()
            .expect("3D target")
            .output_view()
            .clone();
        assert!(!host.resize_scene_surface([0, 96]).expect("zero defers"));
        assert!(host.resize_scene_surface([u32::MAX, 96]).is_err());
        assert!(
            !host
                .resize_scene_surface_if([96, 48], || false)
                .expect("stale preparation")
        );
        assert_eq!(host.active.render_extent, [48, 96]);
        assert_eq!(host.presenter.as_ref().unwrap().extent(), [48, 96]);
        assert_eq!(
            host.active.slots[0]
                .target
                .require_3d()
                .expect("3D target")
                .output_view(),
            &target
        );
        assert!(
            host.advance(Duration::ZERO)
                .expect("pending advance")
                .encode_scene()
                .expect("pending encode")
                .submit(None)
                .expect("pending frame")
                .submitted
        );
        assert!(host.pending_frames() > 0);
        assert!(!host.resize_scene_surface([96, 48]).expect("busy defers"));
        assert_eq!(
            host.active.slots[0]
                .target
                .require_3d()
                .expect("3D target")
                .output_view(),
            &target
        );
        retire(&mut host);
        assert!(
            host.resize_scene_surface([96, 48])
                .expect("retry after completion")
        );
        verify(&mut host, [96, 48]);
        host.resize_surface([48, 96])
            .expect("fixed-render surface-only caller");
        assert_eq!(host.active.render_extent, [96, 48]);
        assert_eq!(
            host.active.slots[0]
                .target
                .require_3d()
                .expect("3D target")
                .attachment_extents(),
            [[96, 48]; 4]
        );
        assert_eq!(
            host.presenter
                .as_ref()
                .unwrap()
                .source_viewport(host.active.slots[0].presentation.as_ref().unwrap()),
            ([96, 48], [0, 36, 48, 24])
        );
    });
}

#[test]
fn detached_device_refits_scene_and_presenter_and_refreshes_current_camera() {
    pollster::block_on(async {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let Some(test_gpu) = thrum_test_support::gpu_on(
            "detached_device_refits_scene_and_presenter_and_refreshes_current_camera",
            &instance,
        ) else {
            return;
        };
        let (first, queue) = gpu(&test_gpu, 7).await;
        let mut host = host(&first, &queue, Policy::default()).await;
        let (second, queue) = gpu(&test_gpu.fresh_adapter(), 8).await;
        let mut candidate = host
            .device_prepare_inputs()
            .expect("inputs")
            .prepare(&second, &queue, Some(surface()))
            .await
            .expect("candidate");
        assert!(candidate.resize_scene_surface([0, 96]).is_err());
        assert!(candidate.resize_scene_surface([u32::MAX, 96]).is_err());
        candidate
            .resize_scene_surface([96, 48])
            .expect("landscape refit");
        candidate
            .resize_scene_surface([96, 48])
            .expect("same candidate grid");
        host.publish_device(&mut candidate).expect("publication");
        assert_eq!(host.active.render_extent, [96, 48]);
        assert!(host.active.history_reset_pending.resets_history());
        verify(&mut host, [96, 48]);
        assert!(host.publish_device(&mut candidate).is_err());
        assert!(candidate.resize_scene_surface([48, 96]).is_err());
    });
}

fn verify_capture(host: &mut Host, session: u64, source: CaptureSource, depth: bool) {
    for slot in &host.active.slots {
        assert_eq!(slot.target.capture_source(), source);
        assert_eq!(slot.target.copies_depth(), depth);
    }
    let extent = host.active.render_extent;
    verify(host, extent);
    assert_eq!(host.submitted_capture_omissions(), 0);
    let image = thrum_test_support::wait::until("restored capture", Duration::from_secs(5), || {
        drop(host.poll_completed().expect("poll restored target"));
        host.try_submitted_image().expect("image")
    });
    assert_eq!(image.session, session);
    assert_eq!(image.extent, extent);
    assert_eq!(image.pixel_source, source);
    assert_eq!(image.depth.is_some(), depth);
    host.recycle_submitted_image(image);
}

#[test]
fn a_tight_scene_refusal_restores_parked_slots_and_the_old_scene_draws() {
    use crate::runtime::staging::SceneBudget;
    pollster::block_on(async {
        let Some(test_gpu) = thrum_test_support::gpu(
            "a_tight_scene_refusal_restores_parked_slots_and_the_old_scene_draws",
            None,
        ) else {
            return;
        };
        let (capabilities, queue) = gpu(&test_gpu, 7).await;
        let mut live = host(&capabilities, &queue, Policy::default()).await;
        let extent = live.active.render_extent;
        let owner = Arc::clone(&live.visual_owner);
        let budget = SceneBudget {
            estimated: 1,
            allowance: Some(0),
        };
        let before = live.memory();
        assert!(budget.admit_first(&capabilities).is_err());
        assert!(
            SceneBudget {
                estimated: 0,
                allowance: Some(0)
            }
            .admit_first(&capabilities)
            .is_ok()
        );
        // A whole mobile host may be vetoed even after all its pipelines
        // succeeded. Its controls and drawable must retire with the candidate.
        let candidate = live
            .prepare_replacement::<FrameError, _>(budget, async |site| {
                Ok((
                    host(site.capabilities, site.queue, Policy::default()).await,
                    42,
                ))
            })
            .await
            .expect("park old targets");
        candidate.cancel().expect("restore after foreground veto");
        assert!(Arc::ptr_eq(&owner, &live.visual_owner));
        assert_eq!(live.memory(), before);
        verify(&mut live, extent);
        let failure = live
            .reassemble::<FrameError>(
                budget,
                async |_, _, _| {
                    Err(FrameError::InvalidState(
                        "injected pipeline allocation failure",
                    ))
                },
                |_, _, _, _| panic!("published a rejected scene"),
            )
            .await;
        assert!(matches!(
            failure,
            Err(FrameError::InvalidState(
                "injected pipeline allocation failure"
            ))
        ));
        assert!(Arc::ptr_eq(&owner, &live.visual_owner));
        assert!(live.has_free_slot());
        assert_eq!(live.memory(), before);
        verify(&mut live, extent);
        live.enable_depth_capture(91)
            .expect("scene light and depth");
        let tap = live.captures.owner().expect("capture enabled");
        {
            use std::task::{Context, Waker};
            let mut candidate = std::pin::pin!(live.reassemble::<FrameError>(
                budget,
                async |_, _, _| std::future::pending().await,
                |_, _, _, _| panic!("published a cancelled scene")
            ));
            assert!(
                candidate
                    .as_mut()
                    .poll(&mut Context::from_waker(Waker::noop()))
                    .is_pending()
            );
        }
        assert!(Arc::ptr_eq(&owner, &live.visual_owner));
        assert!(live.captures.admits(Some(&tap)));
        verify_capture(&mut live, 91, CaptureSource::SceneLinear, true);
        // Ending a session leaves its targets installed until the next request.
        live.disable_submitted_capture();
        let failure = live
            .reassemble::<FrameError>(
                budget,
                async |site, _, _| {
                    let candidate = host(site.capabilities, site.queue, Policy::default()).await;
                    drop(site.device.create_buffer(&wgpu::BufferDescriptor {
                        label: Some("invalid storage buffer after model attachment"),
                        size: 4,
                        usage: wgpu::BufferUsages::empty(),
                        mapped_at_creation: false,
                    }));
                    Ok(candidate)
                },
                |_, _, _, _| panic!("published invalid resources"),
            )
            .await;
        assert!(
            matches!(failure, Err(FrameError::Gpu { .. })),
            "{failure:?}"
        );
        assert_eq!(live.submitted_capture_usage(), None);
        let target = &live.active.slots[0].target;
        assert_eq!(target.capture_source(), CaptureSource::SceneLinear);
        assert!(target.copies_depth());
        // The user can change stages before drawing the first resumed picture.
        live.enable_submitted_capture(92).expect("switch to SDR");
        assert!(!live.captures.admits(Some(&tap)));
        verify_capture(&mut live, 92, CaptureSource::Sdr, false);
        live.disable_submitted_capture();
        let last = live.last_submission();
        live.reassemble::<FrameError>(
            budget,
            async |site, _, _| Ok(host(site.capabilities, site.queue, Policy::default()).await),
            |_, _, _, _| {},
        )
        .await
        .expect("retry");
        assert!(!Arc::ptr_eq(&owner, &live.visual_owner));
        assert_eq!(live.last_submission(), last);
        verify(&mut live, extent);
        let accepted = live
            .prepare_replacement::<FrameError, _>(budget, async |site| {
                Ok((
                    host(site.capabilities, site.queue, Policy::default()).await,
                    42,
                ))
            })
            .await
            .expect("retry whole host");
        let (retired, controls) = accepted.install();
        assert_eq!(controls, 42);
        assert!(!Arc::ptr_eq(&retired.visual_owner, &live.visual_owner));
        verify(&mut live, extent);
        // The source can request a new split before the next picture has
        // installed it. Cancelling must restore the last drawable layout.
        assert!(live.resize_scene_surface([1, 1]).expect("tiny drawable"));
        assert!(live.has_free_slot());
        live.source_mut().players = 2;
        let refusal = live
            .reassemble::<FrameError>(
                budget,
                async |_, _, _| Err(FrameError::InvalidState("declined replacement")),
                |_, _, _, _| panic!("published a rejected scene"),
            )
            .await;
        assert!(refusal.is_err());
        live.source_mut().players = 1;
        assert!(
            live.has_free_slot(),
            "lost the installed layout after {refusal:?}"
        );
        assert!(live.extent_prepare_inputs(extent).is_ok());
        assert!(
            live.resize_scene_surface(extent)
                .expect("return to full size")
        );
        verify(&mut live, extent);
        // A request to close an installed split must not flatten it on cancellation.
        live.source_mut().players = 2;
        live.prepare_grid().expect("two installed panes");
        let primary = live.active.pane.expect("primary pane");
        live.source_mut().players = 1;
        {
            use std::task::{Context, Waker};
            let mut candidate = std::pin::pin!(live.reassemble::<FrameError>(
                budget,
                async |_, _, _| std::future::pending().await,
                |_, _, _, _| panic!("published a cancelled scene")
            ));
            assert!(
                candidate
                    .as_mut()
                    .poll(&mut Context::from_waker(Waker::noop()))
                    .is_pending()
            );
        }
        assert_eq!(live.active.pane, Some(primary));
        assert_eq!(live.panes.as_ref().unwrap().others.len(), 1);
        assert!(live.has_free_slot());
        live.prepare_grid()
            .expect("apply the new request on the next picture");
        assert!(live.panes.is_none());
        verify(&mut live, extent);
    });
}
