use super::super::{surface, surface_view};
use super::{Duration, Policy, gpu, host, retire_scene};
use crate::{
    monitor::Monitor,
    runtime::{SubmissionLease, SurfaceOutput},
};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

// A shell may resume between two queue requests for the same display.
#[derive(Default, Clone)]
struct RefuseOnce(Arc<AtomicBool>);

impl SubmissionLease for RefuseOnce {
    fn permits_frame(&self) -> bool {
        !self.0.swap(false, Ordering::SeqCst)
    }
    fn with_entry(&self, record: &mut dyn FnMut(&dyn Fn() -> bool)) {
        record(&|| self.permits_frame());
    }
}

#[test]
fn a_refused_camera_does_not_repeat_the_previous_submission() {
    pollster::block_on(async {
        let Some(test_gpu) = thrum_test_support::gpu(
            "a_refused_camera_does_not_repeat_the_previous_submission",
            None,
        ) else {
            return;
        };
        let (capabilities, queue) = gpu(&test_gpu, 7).await;
        let mut world = host(
            &capabilities,
            &queue,
            Policy {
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
        let lease = RefuseOnce::default();
        world.set_submission_lease(Box::new(lease.clone()));
        assert_eq!(capabilities.pool().retained_bytes(), 0);
        // The camera submitted. The window did not. Its next order stays the same.
        world
            .advance(Duration::ZERO)
            .unwrap()
            .encode_scene()
            .unwrap()
            .skip();
        assert_eq!(world.last_submission(), None);
        assert_eq!(world.source.monitor_submissions.get(), 1);
        assert!(capabilities.pool().retained_bytes() > 0);
        let retry = world.advance(Duration::ZERO).unwrap();
        lease.0.store(true, Ordering::SeqCst);
        retry.encode_scene().unwrap().skip();
        assert!(!lease.0.load(Ordering::SeqCst));
        assert_eq!(world.last_submission(), None);
        assert_eq!(
            world.source.monitor_submissions.get(),
            1,
            "a refused camera notified the game"
        );
        let accepted = world
            .advance(Duration::ZERO)
            .unwrap()
            .encode_scene()
            .unwrap()
            .submit(None)
            .unwrap();
        assert!(accepted.submitted);
        assert_eq!(world.source.monitor_submissions.get(), 2);
        retire_scene(&mut world);
    });
}

#[test]
fn a_refused_player_cannot_publish_an_incomplete_window() {
    pollster::block_on(async {
        let Some(test_gpu) =
            thrum_test_support::gpu("a_refused_player_cannot_publish_an_incomplete_window", None)
        else {
            return;
        };
        let (capabilities, queue) = gpu(&test_gpu, 7).await;
        let view = surface_view(capabilities.device());
        let output = SurfaceOutput {
            view: &view,
            extent: surface().extent,
        };
        for (players, late) in [(2, true), (4, false)] {
            capabilities.pool().trim(0);
            let mut world = host(
                &capabilities,
                &queue,
                Policy {
                    players,
                    ..Policy::default()
                },
            )
            .await;
            let lease = RefuseOnce::default();
            world.set_submission_lease(Box::new(lease.clone()));
            let frame = world.advance(Duration::ZERO).unwrap();
            lease.0.store(true, Ordering::SeqCst);
            let result = if late {
                frame.encode_scene().unwrap().submit(Some(&output))
            } else {
                frame.submit(Some(&output))
            }
            .unwrap();
            assert!(!lease.0.load(Ordering::SeqCst));
            assert!(result.dropped_view);
            assert_eq!(capabilities.pool().retained_bytes(), 0);
            assert_eq!(world.source.selected, 0);
            assert_eq!(
                world.panes.as_ref().unwrap().others[0]
                    .view
                    .last_submitted_frame_id(),
                None
            );
            assert!(
                !result.surface_presented,
                "the window received a missing pane with {players} players"
            );
            assert!(!result.submitted);
            assert_eq!(world.last_submission(), None);
            assert_eq!(world.pending_frames(), 0);
            assert!(
                world
                    .panes
                    .as_ref()
                    .unwrap()
                    .others
                    .iter()
                    .all(|other| other.view.last_submitted_frame_id().is_none())
            );
            let retry = world
                .advance(Duration::ZERO)
                .unwrap()
                .encode_scene()
                .unwrap();
            assert!(retry.can_acquire_surface());
            let accepted = retry.submit(Some(&output)).unwrap();
            assert!(accepted.surface_presented && accepted.submitted && !accepted.dropped_view);
            assert!(capabilities.pool().retained_bytes() > 0);
            assert_eq!(world.last_submission(), Some(0));
            assert!(
                world
                    .panes
                    .as_ref()
                    .unwrap()
                    .others
                    .iter()
                    .all(|other| other.view.last_submitted_frame_id() == world.last_submission())
            );
            retire_scene(&mut world);
        }
    });
}
