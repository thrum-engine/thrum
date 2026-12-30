use super::{
    FrameLighting, Reconstruction, SceneFrame, SceneState, SourceTick, SyntheticScene,
    SyntheticView, ViewDiscontinuity, ViewProjection,
};
use crate::{extract::RenderExtractor, synthetic::SyntheticLight};

#[test]
fn inspecting_a_seat_keeps_its_appearance_and_has_a_separate_history() {
    use crate::history::RenderViewId;
    let player = SceneState::empty().for_inspector(false);
    let agent = SceneState::empty().for_inspector(true);
    assert_eq!(player.recipe().root_view, RenderViewId::PRIMARY);
    assert_eq!(agent.recipe().root_view, RenderViewId::AGENT);
    assert_eq!(agent.recipe().clone().root_view, RenderViewId::AGENT);
    let mut keys = std::collections::BTreeSet::new();
    for seat in 0..4 {
        let local = RenderViewId::player(seat).unwrap();
        let inspected = RenderViewId::AGENT.for_seat(seat).unwrap();
        assert_eq!(local.audience(), 1 << seat);
        assert_eq!(inspected.audience(), local.audience());
        for eye in [local, inspected] {
            assert!(eye.is_seat());
            assert_eq!(eye.is_root(), seat == 0);
            assert!(keys.insert(eye.history_key()));
            for slot in [0, u32::MAX] {
                let monitor = eye.monitor(slot);
                assert!(!monitor.is_seat() && !monitor.is_root());
                assert_eq!(monitor.audience(), 128);
                assert!(keys.insert(monitor.history_key()));
            }
        }
    }
    assert!(RenderViewId::AGENT.for_seat(4).is_none());
    assert!(!keys.contains(&0));
}

#[test]
fn the_next_eye_reuses_the_display_report_without_repeating_the_previous_upload() {
    let mut scene = SceneState::new(SyntheticScene::grid(1).expect("one active slot"));
    let mut extractor = RenderExtractor::new(1, 1);
    let sample = |extractor: &mut RenderExtractor, tick: u64, x: f64| {
        extractor.extract(
            SourceTick {
                epoch: 1,
                tick,
                timeline: 1,
            },
            [0.0; 3],
            |rows| {
                assert!(rows.push(0, 1, 7, [x, 0.0, 0.5], 0));
            },
        );
    };
    sample(&mut extractor, 1, 0.0);
    assert_eq!(scene.apply_display(extractor.frame(), false).moving, 0);
    sample(&mut extractor, 2, 1.0);
    assert_eq!(scene.apply_display(extractor.frame(), false).moving, 1);
    assert_eq!(scene.changed, [0]);
    sample(&mut extractor, 3, 1.0);
    assert_eq!(scene.apply_columns(extractor.frame()).moving, 0);
    assert_eq!(scene.apply_display(extractor.frame(), true).moving, 1);
    assert_eq!(scene.changed, [0u32; 0]);
    assert_eq!(scene.apply_display(extractor.frame(), false).moving, 0);
}

#[test]
fn only_an_unbroken_submission_in_the_same_epoch_can_keep_camera_history() {
    let view = SyntheticView::default()
        .with_history_epoch(7)
        .with_history_reset(false);
    let projected = |previous| {
        ViewProjection {
            previous,
            output: [84, 48],
        }
        .apply(&view)
        .discontinuity()
    };
    assert_eq!(projected(None), ViewDiscontinuity::CameraCut);
    assert_eq!(
        projected(Some((6, ViewDiscontinuity::None))),
        ViewDiscontinuity::CameraCut
    );
    assert_eq!(
        projected(Some((7, ViewDiscontinuity::None))),
        ViewDiscontinuity::None
    );
    assert_eq!(
        projected(Some((7, ViewDiscontinuity::HistoryReset))),
        ViewDiscontinuity::HistoryReset
    );
    let reset = ViewProjection {
        previous: Some((7, ViewDiscontinuity::HistoryReset)),
        output: [84, 48],
    };
    assert_eq!(
        reset.apply(&view.with_history_reset(true)).discontinuity(),
        ViewDiscontinuity::CameraCut
    );
}

#[test]
fn a_detached_capture_resets_temporal_sampling_without_reporting_a_camera_cut() {
    let mut scene = SceneState::empty();
    let frame = SceneFrame {
        view: SyntheticView::default()
            .with_history_epoch(5)
            .with_history_reset(false)
            .with_reconstruction(true),
        lighting: FrameLighting::Diagnostic(SyntheticLight::default()),
    };
    let projection = || ViewProjection {
        previous: Some((5, ViewDiscontinuity::None)),
        output: [64, 64],
    };
    assert!(!scene.select_capture(projection(), &frame, Reconstruction::Taau));
    assert!(scene.recipe.view.history_reset());
    assert!(!scene.select_capture(projection(), &frame, Reconstruction::Off));
    assert!(!scene.recipe.view.history_reset());
    let skipped = ViewProjection {
        previous: None,
        output: [64, 64],
    };
    assert!(scene.select_capture(skipped, &frame, Reconstruction::Taau));
}
