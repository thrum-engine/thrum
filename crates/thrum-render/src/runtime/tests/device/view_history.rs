use super::{Host, Policy, gpu, host};
use std::time::{Duration, Instant};

mod admission;

fn retire_scene(host: &mut Host) {
    // Each poll gets what is left of the one deadline, as before the conversion.
    let deadline = Instant::now() + Duration::from_secs(10);
    thrum_test_support::wait::until(
        "camera-history test scene did not retire",
        Duration::from_secs(10),
        || {
            let timeout = deadline.saturating_duration_since(Instant::now());
            if timeout.is_zero() {
                return None;
            }
            host.device
                .poll(wgpu::PollType::Wait {
                    submission_index: None,
                    timeout: Some(timeout),
                })
                .expect("wait for scene or its timing readback");
            host.poll_completed().expect("collect scene").map(|_| ())
        },
    );
    assert_eq!(host.pending_frames(), 0);
}

#[test]
fn a_skipped_camera_cut_resets_only_the_first_submitted_view_in_its_epoch() {
    pollster::block_on(async {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let Some(test_gpu) = thrum_test_support::gpu_on(
            "a_skipped_camera_cut_resets_only_the_first_submitted_view_in_its_epoch",
            &instance,
        ) else {
            return;
        };
        let (capabilities, queue) = gpu(&test_gpu, 7).await;
        let mut host = host(
            &capabilities,
            &queue,
            Policy {
                camera_cut_tick: Some(2),
                empty: true,
                ..Policy::default()
            },
        )
        .await;
        assert!(
            host.advance(Duration::ZERO)
                .expect("initial authority")
                .encode_scene()
                .expect("initial recording")
                .submit(None)
                .expect("initial submission")
                .submitted
        );
        retire_scene(&mut host);
        host.world.authority.tick = 3;
        host.world.publication.tick = 3;
        let abandoned = host
            .advance(Duration::ZERO)
            .expect("post-cut authority")
            .encode_scene()
            .expect("post-cut recording");
        assert!(abandoned.can_acquire_surface());
        drop(abandoned);
        assert!(host.scene.recipe().view.history_reset());
        assert_eq!(host.active.submitted_view_history_epoch, 0);

        let pixels = host.capture_pixels().expect("post-cut capture");
        assert_eq!(pixels.len(), 64 * 64 * 4);
        assert!(host.scene.recipe().view.history_reset());
        assert_eq!(host.active.submitted_view_history_epoch, 0);

        for reset in [true, false] {
            assert!(
                host.advance(Duration::ZERO)
                    .expect("same authority")
                    .encode_scene()
                    .expect("same-epoch recording")
                    .submit(None)
                    .expect("same-epoch submission")
                    .submitted
            );
            assert_eq!(host.scene.recipe().view.history_reset(), reset);
            assert_eq!(host.active.submitted_view_history_epoch, 1);
            retire_scene(&mut host);
        }
    });
}

#[test]
fn m2_history_commits_in_submission_order_with_two_in_flight_and_cancelled_acquisition() {
    pollster::block_on(async {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let Some(test_gpu) = thrum_test_support::gpu_on(
            "m2_history_commits_in_submission_order_with_two_in_flight_and_cancelled_acquisition",
            &instance,
        ) else {
            return;
        };
        let (capabilities, queue) = gpu(&test_gpu, 7).await;
        let mut host = host(&capabilities, &queue, Policy::default()).await;
        let encoded_a = host
            .advance(Duration::ZERO)
            .unwrap()
            .encode_scene()
            .unwrap();
        let a = encoded_a.history_identity().unwrap();
        let a_view = encoded_a.frame_extent().unwrap().view_projection;
        assert_eq!(a[1], 0);
        encoded_a.submit(None).unwrap();
        assert_eq!(host.pending_frames(), 1);
        // Admit B without polling A's completion. This is the real admission
        // and encoding path with completion deliberately held at the host boundary.
        let (report, advance) = host.admit_world(Duration::ZERO).unwrap();
        let held = crate::runtime::AdvancedFrame {
            host: Some(&mut host),
            report: Some(report),
            tick_cpu: advance.tick_cpu,
            wall_start: Instant::now(),
            recovered_publication: advance.recovered_publication,
        }
        .encode_scene()
        .unwrap();
        let b = held.history_identity().unwrap();
        assert_eq!(
            held.frame_extent().unwrap().previous_view_projection,
            a_view,
            "previous matrices are A before completion"
        );
        assert_eq!(
            b,
            [a[0] + 1, a[0]],
            "held second sample reads A before completion"
        );
        held.submit(None).unwrap();
        assert_eq!(host.pending_frames(), 2);
        assert_eq!(
            host.prepared
                .require_3d()
                .expect("3D scene")
                .history_identity()[1],
            b[0],
            "submit accepts without CPU completion"
        );
        println!("M2 D2.4 two in flight and held submission: A={a:?} B={b:?}");
        drain_history_frames(&mut host, 2);
        host.source.camera = 0.2;
        let cancelled = host
            .advance(Duration::ZERO)
            .unwrap()
            .encode_scene()
            .unwrap();
        let c = cancelled.history_identity().unwrap();
        assert_eq!(
            cancelled.frame_extent().unwrap().previous_view_projection,
            a_view
        );
        assert_eq!(c[1], b[0]);
        cancelled.skip();
        assert_eq!(
            host.prepared
                .require_3d()
                .expect("3D scene")
                .history_identity(),
            c,
            "failed acquisition does not advance"
        );
        let successor = host
            .advance(Duration::ZERO)
            .unwrap()
            .encode_scene()
            .unwrap();
        assert_eq!(successor.history_identity(), Some(c));
        assert_eq!(
            successor.frame_extent().unwrap().previous_view_projection,
            a_view,
            "cancelled pose must not become previous matrices"
        );
        successor.submit(None).unwrap();
        println!("M2 D2.4 cancelled acquisition counted=1; successor={c:?}");
        drain_history_frames(&mut host, 1);
        // A background lease refusal uses the lost/forbidden-queue cancellation:
        // no queue call, and a reset at the next accepted foreground sample.
        host.advance(Duration::ZERO)
            .unwrap()
            .encode_scene()
            .unwrap()
            .cancel_background();
        assert!(host.active.history_reset_pending.resets_history());
        let resumed = host
            .advance(Duration::ZERO)
            .unwrap()
            .encode_scene()
            .unwrap();
        assert_eq!(resumed.history_identity().unwrap()[1], 0);
        resumed.submit(None).unwrap();
        println!("M2 D2.4 background/forbidden-queue drop counted=1; reset predecessor=0");
    });
}

#[test]
fn m2_forced_submission_refusal_resets_without_publishing_the_candidate() {
    pollster::block_on(async {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let Some(test_gpu) = thrum_test_support::gpu_on(
            "m2_forced_submission_refusal_resets_without_publishing_the_candidate",
            &instance,
        ) else {
            return;
        };
        let (capabilities, queue) = gpu(&test_gpu, 7).await;
        let mut host = host(&capabilities, &queue, Policy::default()).await;
        host.advance(Duration::ZERO)
            .unwrap()
            .encode_scene()
            .unwrap()
            .submit(None)
            .unwrap();
        drain_history_frames(&mut host, 1);
        let prior = host
            .prepared
            .require_3d()
            .expect("3D scene")
            .history_identity();
        let mut advanced = host.advance(Duration::ZERO).unwrap();
        let mut report = advanced.report.take().unwrap();
        let host = advanced.host.take().unwrap();
        let frame = host.extract_serial(Duration::ZERO, 0, 0).unwrap();
        let sample = host
            .prepare_extracted(0, &mut report, frame)
            .unwrap()
            .unwrap();
        let recorded = host.encode_scene_only(0, sample).unwrap();
        let result = host.finish_encoded_with(recorded, &mut report, None, Instant::now(), || {
            Err(super::FrameError::gpu(
                "forced submission refusal",
                crate::error::RenderError::TargetExtent,
            ))
        });
        assert!(result.is_err());
        assert_eq!(
            host.prepared
                .require_3d()
                .expect("3D scene")
                .history_identity(),
            prior
        );
        assert!(host.active.history_reset_pending.resets_history());
        assert_eq!(host.pending_frames(), 0);
        let next = host
            .advance(Duration::ZERO)
            .unwrap()
            .encode_scene()
            .unwrap();
        assert_eq!(next.history_identity().unwrap()[1], 0);
        next.submit(None).unwrap();
        println!(
            "M2 D2.4 forced submission refusal counted=1; previous identity retained and next sample reset"
        );
    });
}

#[test]
fn m2_temporal_passes_preserve_named_timing_layout() {
    pollster::block_on(async {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let Some(test_gpu) = thrum_test_support::gpu_on(
            "m2_temporal_passes_preserve_named_timing_layout",
            &instance,
        ) else {
            return;
        };
        let (capabilities, queue) = gpu(&test_gpu, 7).await;
        let mut host = host(&capabilities, &queue, Policy::default()).await;
        host.advance(Duration::ZERO)
            .unwrap()
            .encode_scene()
            .unwrap()
            .submit(None)
            .unwrap();
        host.device
            .poll(wgpu::PollType::wait_indefinitely())
            .unwrap();
        host.poll_gpu().unwrap();
        host.device
            .poll(wgpu::PollType::wait_indefinitely())
            .unwrap();
        let slot = &mut host.active.slots[0];
        let layout = slot.timing_layout().expect("3D timing layout");
        let passes = slot
            .queries_mut()
            .try_collect(7)
            .expect("real timestamp batch")
            .expect("resolved batch");
        println!("M2 actual named timings: {passes:?}");
        assert!(
            crate::features::frame_timing::tests::pass_durations(passes, false, layout,).is_some(),
            "M2 pass layout"
        );
    });
}

fn drain_history_frames(host: &mut Host, count: usize) {
    let mut collected = 0;
    thrum_test_support::wait::until(
        "history frame completion timed out",
        Duration::from_secs(10),
        || {
            if collected < count
                && let Some(sample) = host.poll_completed().expect("history frame completion")
            {
                assert!(!sample.timing_fault, "history frame timing failed");
                assert!(
                    sample.gpu_pass_ns.is_some(),
                    "Metal history proof needs valid timing too"
                );
                collected += 1;
            }
            (collected >= count).then_some(())
        },
    );
    assert_eq!(host.pending_frames(), 0);
}

#[test]
fn a_view_resuming_after_a_gap_rejects_history_until_the_next_submission() {
    pollster::block_on(async {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let Some(test_gpu) = thrum_test_support::gpu_on(
            "a_view_resuming_after_a_gap_rejects_history_until_the_next_submission",
            &instance,
        ) else {
            return;
        };
        let (capabilities, queue) = gpu(&test_gpu, 7).await;
        let mut host = host(&capabilities, &queue, Policy::default()).await;
        assert_eq!(host.render_view().last_submitted_frame_id(), None);
        host.advance(Duration::ZERO)
            .unwrap()
            .encode_scene()
            .unwrap()
            .submit(None)
            .unwrap();
        retire_scene(&mut host);
        assert_eq!(host.render_view().last_submitted_frame_id(), Some(0));
        assert!(!host.render_view().history_reset(1));
        // Two presentation frames where this camera was outside the frustum.
        host.next_submission_order = 3;
        let abandoned = host
            .advance(Duration::ZERO)
            .unwrap()
            .encode_scene()
            .unwrap();
        drop(abandoned);
        assert!(host.scene.recipe().view.history_reset());
        assert_eq!(host.render_view().last_submitted_frame_id(), Some(0));
        for reset in [true, false] {
            host.advance(Duration::ZERO)
                .unwrap()
                .encode_scene()
                .unwrap()
                .submit(None)
                .unwrap();
            assert_eq!(host.scene.recipe().view.history_reset(), reset);
            retire_scene(&mut host);
        }
        assert_eq!(host.render_view().last_submitted_frame_id(), Some(4));
        host.active.temporal = crate::runtime::TemporalMode::ThrottledSupersampled;
        assert!(host.render_view().history_reset(5));
    });
}

#[test]
fn four_player_views_submit_one_window_with_distinct_histories() {
    pollster::block_on(async {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let Some(test_gpu) = thrum_test_support::gpu_on(
            "four_player_views_submit_one_window_with_distinct_histories",
            &instance,
        ) else {
            return;
        };
        let (capabilities, queue) = gpu(&test_gpu, 7).await;
        let mut host = host(
            &capabilities,
            &queue,
            Policy {
                players: 4,
                ..Policy::default()
            },
        )
        .await;
        for display in 0..3 {
            host.advance(Duration::ZERO)
                .unwrap()
                .encode_scene()
                .unwrap()
                .submit(None)
                .unwrap();
            retire_scene(&mut host);
            assert_eq!(host.source.selected, 0);
            let views = host.panes.as_ref().unwrap();
            assert_eq!(views.others.len(), 3);
            assert_eq!(host.active.extent(), [32, 32]);
            for eye in &views.others {
                assert_eq!(eye.view.last_submitted_frame_id(), Some(display));
                assert_eq!(eye.view.extent(), [32, 32]);
                assert_eq!(Some(eye.view.id()), eye.camera.id());
            }
            assert_eq!(host.active.last_submitted_frame_id(), Some(display));
            if display == 0 {
                let mut encoder = host
                    .device
                    .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
                let read = thrum_test_support::readback::Readback::texture(
                    &host.device,
                    &mut encoder,
                    &views.output[0],
                    thrum_test_support::readback::Mip::level(0),
                    ..,
                );
                let submission = queue.submit([encoder.finish()]);
                let bytes = read.wait(&host.device, submission);
                let centre =
                    |x: usize, y: usize| bytes[y * 256 + x * 4..y * 256 + x * 4 + 3].to_vec();
                let centres = [
                    centre(16, 16),
                    centre(48, 16),
                    centre(16, 48),
                    centre(48, 48),
                ];
                eprintln!("four eyes {centres:?}");
                assert!(centres.windows(2).all(|pair| pair[0] != pair[1]));
            }
        }
        let pixels = host.capture_pixels().unwrap();
        assert_eq!(pixels.len(), 64 * 64 * 4);
        assert_ne!(
            &pixels[16 * 256 + 64..16 * 256 + 67],
            &pixels[48 * 256 + 192..48 * 256 + 195]
        );
        assert_eq!(host.active.last_submitted_frame_id(), Some(2));
        host.source.players = 1;
        host.advance(Duration::ZERO)
            .unwrap()
            .encode_scene()
            .unwrap()
            .submit(None)
            .unwrap();
        retire_scene(&mut host);
        assert!(host.panes.is_none());
        assert_eq!(host.active.extent(), [64, 64]);
    });
}

#[cfg(not(target_arch = "wasm32"))]
mod replacement {
    use super::{Host, Policy, gpu, host};
    use crate::{
        contribution::{
            ContributionFrame, ContributionPasses, EffectGraph, ExtentResizeJob, FeatureCameras,
            FeatureCapabilities, FeatureDraw, FeatureEffects, FeatureEntry, FeatureLate,
            FeaturePicking, FeaturePlace, FeatureQuality, FeatureShadows, FeatureSlot,
            FeatureTable, RenderFeature, SceneSurface, SecondaryResize, ShadowCapability,
            ViewSupport,
        },
        runtime::FrameError,
    };
    use std::sync::{
        Arc,
        atomic::{AtomicBool, AtomicU32, Ordering},
    };

    #[derive(Clone)]
    struct Eye {
        installed: Arc<AtomicU32>,
        cameras: Arc<AtomicU32>,
        refuses: bool,
    }
    impl Eye {
        fn new(id: u32) -> Self {
            Self {
                installed: Arc::new(AtomicU32::new(id)),
                cameras: Arc::default(),
                refuses: false,
            }
        }
    }
    impl RenderFeature for Eye {
        type ViewState = ();
        fn capabilities(&self) -> FeatureCapabilities {
            FeatureCapabilities {
                slot: FeatureSlot::Rain,
                shadows: ShadowCapability::None,
                views: ViewSupport::Primary,
                ray_instances: false,
            }
        }
        fn create_view(&self, _: &SceneSurface<'_>) -> Result<(), FrameError> {
            self.cameras.fetch_add(1, Ordering::Relaxed);
            Ok(())
        }
        fn exchange_view(&mut self, (): &mut ()) {}
    }
    impl FeatureDraw for Eye {}
    impl FeatureLate for Eye {}
    impl FeaturePicking for Eye {}
    impl FeatureShadows for Eye {}
    impl FeatureEffects for Eye {}
    impl FeatureQuality for Eye {}
    impl FeatureCameras for Eye {
        fn needs_render_capacity(&self, _: [u32; 2]) -> bool {
            true
        }
        fn extent_resize_job(
            &self,
            _: [u32; 2],
            _: bool,
        ) -> Result<Option<ExtentResizeJob>, FrameError> {
            let from = self.installed.load(Ordering::Relaxed);
            Ok(Some(Box::new(move |_| {
                Ok(SecondaryResize::new(
                    EffectGraph::default(),
                    move |owner: &mut Self| {
                        owner.installed.store(from, Ordering::Relaxed);
                    },
                ))
            })))
        }
    }
    impl FeatureEntry for Eye {
        fn passes(&self) -> ContributionPasses {
            ContributionPasses::default()
        }
        fn rebuild(&mut self, _: &SceneSurface<'_>) -> Result<(), FrameError> {
            if self.refuses {
                return Err(FrameError::InvalidState("refused replacement"));
            }
            Ok(())
        }
        fn encode_upload(&mut self, _: &mut wgpu::CommandEncoder, _: &ContributionFrame) {}
    }

    async fn mounted(name: &str, players: u8) -> Option<(Host, FeaturePlace, Eye)> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let test_gpu = thrum_test_support::gpu_on(name, &instance)?;
        let (capabilities, queue) = gpu(&test_gpu, 7).await;
        let mut world = host(
            &capabilities,
            &queue,
            Policy {
                players,
                ..Policy::default()
            },
        )
        .await;
        let old = Eye::new(71);
        let place = FeaturePlace::named(FeatureSlot::Rain);
        place.put(Some(Box::new(old.clone())));
        let mut table = FeatureTable::default();
        table.push_place(place.clone());
        world
            .attach_scene_contribution(Box::new(table))
            .expect("original scene");
        Some((world, place, old))
    }

    fn verify_return_to_one_player(world: &mut Host) {
        let extent = world.active.render_extent;
        world.source_mut().players = 1;
        super::super::extent::verify(world, extent);
    }

    #[test]
    fn unchanged_passes_still_require_the_new_features_camera_bindings() {
        pollster::block_on(async {
            let Some((mut world, place, old)) = mounted(
                "unchanged_passes_still_require_the_new_features_camera_bindings",
                2,
            )
            .await
            else {
                return;
            };
            world.prepare_grid().expect("two players");
            assert_eq!(old.cameras.load(Ordering::Relaxed), 1);
            let fresh = Eye::new(18);
            place.put(Some(Box::new(fresh.clone())));
            world.reprepare_scene_contribution().expect("same graph");
            world.prepare_grid().expect("same layout");
            assert_eq!(
                fresh.cameras.load(Ordering::Relaxed),
                1,
                "player two needs the new feature's camera resources"
            );
            world.prepare_grid().expect("steady layout");
            assert_eq!(
                fresh.cameras.load(Ordering::Relaxed),
                1,
                "a stable camera is retained"
            );
            place.put(Some(Box::new(Eye::new(19))));
            world.reprepare_scene_contribution().expect("same graph");
            verify_return_to_one_player(&mut world);
        });
    }

    #[test]
    fn same_graph_replacement_refuses_detached_extent_from_previous_installation() {
        pollster::block_on(async {
            let Some((mut world, place, _)) = mounted(
                "same_graph_replacement_refuses_detached_extent_from_previous_installation",
                1,
            )
            .await
            else {
                return;
            };
            let prepare = |world: &Host| {
                world
                    .extent_prepare_inputs([96, 48])
                    .expect("inputs")
                    .build(&AtomicBool::new(false))
                    .expect("extent")
                    .expect("still wanted")
            };
            let previous = prepare(&world);
            assert!(world.admits_extent(&previous));
            let fresh = Eye::new(18);
            place.put(Some(Box::new(fresh.clone())));
            world.reprepare_scene_contribution().expect("same graph");
            let accepted = world.publish_extent(previous);
            assert_eq!(
                fresh.installed.load(Ordering::Relaxed),
                18,
                "stale worker result wrote through to the replacement"
            );
            assert!(!accepted, "previous installation has retired");
            let current = prepare(&world);
            assert!(world.publish_extent(current), "a new request can finish");
        });
    }

    #[test]
    fn failed_replacement_retires_detached_work_before_the_owner_disappears() {
        pollster::block_on(async {
            let Some((mut world, place, _)) = mounted(
                "failed_replacement_retires_detached_work_before_the_owner_disappears",
                2,
            )
            .await
            else {
                return;
            };
            world.prepare_grid().expect("two players");
            let previous = world
                .extent_prepare_inputs([96, 48])
                .expect("inputs")
                .build(&AtomicBool::new(false))
                .expect("extent")
                .expect("still wanted");
            let mut refused = Eye::new(18);
            refused.refuses = true;
            place.put(Some(Box::new(refused)));
            assert!(world.reprepare_scene_contribution().is_err());
            assert!(world.contribution_error().is_some());
            assert!(
                !world.admits_extent(&previous),
                "detached work lost its owner"
            );
            verify_return_to_one_player(&mut world);
        });
    }
}

mod edits {
    use super::{Duration, Host, Policy, gpu, host, retire_scene};
    use crate::{history::ViewDiscontinuity, monitor::Monitor, runtime::SceneSource};

    fn draw(host: &mut Host, reset: bool) {
        let encoded = host
            .advance(Duration::ZERO)
            .unwrap()
            .encode_scene()
            .unwrap();
        assert_eq!(encoded.history_identity().unwrap()[1] == 0, reset);
        assert!(encoded.submit(None).unwrap().submitted);
        retire_scene(host);
    }

    // Sample the real projection without submitting. Restore the recipe and
    // each parked camera so the next ordinary frame must consume its own cut.
    fn check_eye(host: &mut Host, expected: ViewDiscontinuity) {
        let mut frame = host
            .source
            .frame(host.world.authority, 1.0, host.active.extent(), None)
            .unwrap();
        host.active.mount_monitor(&mut frame).unwrap();
        let original = host.scene.recipe().view;
        let projection = host.view_projection();
        host.scene
            .select_display(projection, &frame, host.active.render_scale)
            .unwrap();
        assert_eq!(
            host.scene.recipe().view.discontinuity(),
            expected,
            "eye {:?}",
            host.active.id
        );
        *host.scene.view_for_commit() = original;
    }

    fn check_views(host: &mut Host, players: ViewDiscontinuity, camera: ViewDiscontinuity) {
        check_eye(host, players);
        let mut grid = host.panes.take().unwrap();
        assert_eq!(grid.others.len(), 3);
        for (seat, eye) in (1_u8..).zip(&mut grid.others) {
            host.set_other(eye, seat).unwrap();
            check_eye(host, players);
            host.set_other(eye, 0).unwrap();
        }
        host.panes = Some(grid);
        let mut bank = host.monitors.take().unwrap();
        let monitor = bank.parked[0].as_mut().unwrap();
        host.set_other(monitor, 0).unwrap();
        check_eye(host, camera);
        host.set_other(monitor, 0).unwrap();
        host.monitors = Some(bank);
    }

    #[test]
    fn one_jitter_sequence_of_pixel_readings_leaves_the_player_history_untouched() {
        use crate::{
            history::RenderViewId,
            runtime::{FrameError, PicturePart, staging::SceneBudget},
            synthetic::{JITTER_FRAMES, SyntheticScene},
        };

        fn history(host: &Host, owner: RenderViewId) -> [u64; 2] {
            assert_eq!(host.render_view().id(), owner);
            let scene = host.prepared.require_3d().unwrap();
            assert_eq!(
                scene.temporal_history_key().unwrap().view,
                owner.history_key()
            );
            scene.history_identity()
        }

        pollster::block_on(async {
            let Some(test_gpu) = thrum_test_support::gpu(
                "one_jitter_sequence_of_pixel_readings_leaves_the_player_history_untouched",
                None,
            ) else {
                return;
            };
            let (capabilities, queue) = gpu(&test_gpu, 7).await;
            let source = |owner| Policy {
                owner,
                reconstruction: true,
                ..Policy::default()
            };
            let mut player = host(&capabilities, &queue, source(RenderViewId::PRIMARY)).await;
            let mut agent = host(&capabilities, &queue, source(RenderViewId::AGENT)).await;
            assert_eq!(player.render_view().extent(), agent.render_view().extent());
            draw(&mut player, true);
            draw(&mut player, false);
            let before = history(&player, RenderViewId::PRIMARY);
            let submitted = player.render_view().last_submitted_frame_id();
            draw(&mut agent, true);
            history(&agent, RenderViewId::AGENT);

            // The same held endpoint is read with the shadows omitted. Its
            // fresh history advances through every phase of the light reading.
            agent.leave_out(Some(PicturePart::SunShadows)).unwrap();
            agent.enable_depth_capture(1).unwrap();
            for phase in 0..JITTER_FRAMES {
                draw(&mut agent, phase == 0);
                let image = thrum_test_support::wait::until(
                    "inspector light and depth",
                    Duration::from_secs(5),
                    || {
                        drop(agent.poll_completed().unwrap());
                        agent.try_submitted_image().unwrap()
                    },
                );
                assert!(image.depth.is_some() && image.exposure().is_some());
                agent.recycle_submitted_image(image);
                assert_eq!(
                    history(&agent, RenderViewId::AGENT)[1],
                    u64::from(phase) + 1
                );
            }
            agent.disable_submitted_capture();
            agent.leave_out(None).unwrap();
            draw(&mut agent, true);
            history(&agent, RenderViewId::AGENT);
            agent
                .replace_scene(SyntheticScene::grid(1).unwrap(), None)
                .await
                .unwrap();
            draw(&mut agent, true);
            history(&agent, RenderViewId::AGENT);

            // A whole host replacement must not smuggle the inspector's
            // history into the player's display, even on this same device.
            let budget = SceneBudget {
                estimated: 0,
                allowance: None,
            };
            assert!(matches!(
                Box::pin(
                    player.prepare_replacement::<FrameError, _>(budget, async move |_| Ok((
                        agent,
                        ()
                    )))
                )
                .await,
                Err(FrameError::InvalidState(
                    "the prepared scene belongs to a different display owner"
                ))
            ));
            assert_eq!(player.render_view().last_submitted_frame_id(), submitted);
            assert_eq!(history(&player, RenderViewId::PRIMARY), before);
            draw(&mut player, false);
            assert_eq!(history(&player, RenderViewId::PRIMARY)[1], before[0]);
        });
    }

    #[test]
    fn scene_edits_reach_four_panes_and_a_continuous_camera_once() {
        use ViewDiscontinuity::{CameraCut, HistoryReset};
        let steady = ViewDiscontinuity::None;
        pollster::block_on(async {
            let Some(test_gpu) = thrum_test_support::gpu(
                "scene_edits_reach_four_panes_and_a_continuous_camera_once",
                None,
            ) else {
                return;
            };
            let (capabilities, queue) = gpu(&test_gpu, 7).await;
            let mut host = host(
                &capabilities,
                &queue,
                Policy {
                    players: 4,
                    monitor: Some(Monitor {
                        camera: 19,
                        seat: 0,
                        eye: [0.0, 0.0, 2.0],
                        forward: [0.0, 0.0, -1.0],
                        up: [0.0, 1.0, 0.0],
                        fov: 1.0,
                        extent: [32, 32],
                        interval: Duration::ZERO,
                        visible: true,
                        mirrored: false,
                    }),
                    ..Policy::default()
                },
            )
            .await;
            draw(&mut host, true);
            draw(&mut host, false);
            check_views(&mut host, steady, steady);

            // Unchanged tick, camera epoch and extent. A subsequent phase
            // edit must not erase the stronger cut while these eyes wait.
            host.source_mut().camera = 0.0;
            host.phase_source_mut().camera = 0.0;
            host.advance(Duration::ZERO).unwrap().skip().unwrap();
            check_views(&mut host, CameraCut, CameraCut);
            host.capture_pixels().unwrap();
            check_views(&mut host, CameraCut, CameraCut);
            draw(&mut host, true);
            check_views(&mut host, steady, steady);

            host.phase_source_mut().camera = 0.0;
            check_views(&mut host, HistoryReset, HistoryReset);
            draw(&mut host, true);
            check_views(&mut host, steady, steady);

            assert!(!host.with_monitor(1.0, 0, |_| Ok(false)).unwrap());
            check_views(&mut host, steady, CameraCut);
            draw(&mut host, false);
            check_views(&mut host, steady, steady);
        });
    }

    #[cfg(live_shaders)]
    #[test]
    fn sharing_a_site_preserves_each_worlds_shader_reset() {
        const ORIGINAL: &str = "@compute @workgroup_size(1) fn shared_picture() {}\n";
        const EDIT: &str = "@compute @workgroup_size(1) fn shared_picture() { _ = 11u; }\n";
        pollster::block_on(async {
            let Some(test_gpu) =
                thrum_test_support::gpu("sharing_a_site_preserves_each_worlds_shader_reset", None)
            else {
                return;
            };
            let (capabilities, queue) = gpu(&test_gpu, 7).await;
            let mut first = host(&capabilities, &queue, Policy::default()).await;
            let mut second = host(&capabilities, &queue, Policy::default()).await;
            for world in [&mut first, &mut second] {
                draw(world, true);
                draw(world, false);
            }
            let site = capabilities.site();
            let shaders = site.shaders();
            let checkout = thrum_test_support::Scratch::new("shared-picture");
            let file = checkout.as_ref().join("crates/sample/src/shared.wgsl");
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(&file, ORIGINAL).unwrap();
            assert_eq!(
                shaders.watch_checkout(checkout.as_ref(), &[]),
                std::slice::from_ref(&file)
            );
            let module = site.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("shared world history"),
                source: wgpu::ShaderSource::Wgsl(ORIGINAL.into()),
            });
            let layout = site.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: None,
                bind_group_layouts: &[],
                immediate_size: 0,
            });
            let pipeline = site.compute(&wgpu::ComputePipelineDescriptor {
                label: Some("shared world history"),
                layout: Some(&layout),
                module: &module,
                entry_point: Some("shared_picture"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                cache: None,
            });
            let prior = wgpu::ComputePipeline::clone(&pipeline);
            std::fs::write(&file, EDIT).unwrap();
            assert!(shaders.reload().unwrap().unwrap().pipelines > 0);
            first.advance(Duration::ZERO).unwrap().skip().unwrap();
            assert_ne!(prior, *pipeline);
            second.capture_pixels().unwrap();
            for world in [&mut second, &mut first] {
                draw(world, true);
                draw(world, false);
            }
            // The second world admits its frame before the first installs
            // another edit. Its next encoding must consume that reset once.
            let admitted = second.advance(Duration::ZERO).unwrap();
            let running = wgpu::ComputePipeline::clone(&pipeline);
            std::fs::write(&file, ORIGINAL).unwrap();
            assert!(shaders.reload().unwrap().unwrap().pipelines > 0);
            first.advance(Duration::ZERO).unwrap().skip().unwrap();
            assert_ne!(running, *pipeline);
            assert!(!admitted.can_sleep(false));
            let encoded = admitted.encode_scene().unwrap();
            assert_eq!(encoded.history_identity().unwrap()[1], 0);
            assert!(encoded.submit(None).unwrap().submitted);
            retire_scene(&mut second);
            draw(&mut second, false);
            draw(&mut first, true);

            std::fs::write(&file, "broken").unwrap();
            assert!(shaders.reload().unwrap().is_err());
            draw(&mut first, false);
            draw(&mut second, false);

            let installed = wgpu::ComputePipeline::clone(&pipeline);
            std::fs::write(&file, EDIT).unwrap();
            assert!(shaders.reload().unwrap().unwrap().pipelines > 0);
            drop((first, second));
            shaders.retire(capabilities.device());
            assert!(!shaders.install());
            assert_eq!(installed, *pipeline);
        });
    }
}
