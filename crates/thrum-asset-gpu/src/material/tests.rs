use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::{
    Candidate, Job, MaterialDiagnostic, MaterialHook, MaterialOutcome, MaterialReload, PipelineSet,
    Queue, Resolving, State, VariantCheck, VariantPath, combine, combine_foliage,
    foliage_modes_label, locate, summary, supported_foliage_entry, validate_foliage_sources,
};

/// The scene's material read, as the renderer's hook point matches it.
const POINT: &str = "fetch_material(input)";

fn hook() -> MaterialHook {
    MaterialHook {
        name: "hooks/moss.wgsl".into(),
        source: String::new(),
    }
}

/// A candidate without a device: still compiling, or resolved and refused.
fn candidate(serial: u64, target: (u64, u64), resolved: bool) -> Candidate {
    Candidate {
        serial,
        target,
        hook: hook(),
        pipeline: None,
        requested: Instant::now(),
        prepare: Duration::ZERO,
        checks: vec![VariantCheck {
            path: VariantPath::RigidMain,
            hook_offset: 0,
            info: Resolving::Ready(wgpu::CompilationInfo {
                messages: Vec::new(),
            }),
            scope: if resolved {
                Resolving::Ready(None)
            } else {
                Resolving::Pending(Box::pin(std::future::pending()))
            },
            failure: None,
        }],
        refused: vec![MaterialDiagnostic {
            file: "hooks/moss.wgsl".into(),
            line: 0,
            column: 0,
            message: "no longer compiles".into(),
        }],
        restore: false,
    }
}

fn reload(state: State) -> MaterialReload {
    MaterialReload(Arc::new(Mutex::new(state)))
}

#[test]
fn one_compile_runs_and_only_the_newest_request_waits() {
    let mut queue = Queue::default();
    assert_eq!(queue.push(1), None);
    assert_eq!(queue.start(), Some(1));
    assert_eq!(queue.push(2), None);
    assert_eq!(queue.start(), None, "one compile at a time");
    assert_eq!(queue.push(3), Some(2), "2 never compiles");
    assert_eq!(queue.push(4), Some(3));
    queue.finished();
    assert_eq!(queue.start(), Some(4));
    queue.finished();
    assert_eq!(queue.start(), None);
}

#[test]
fn requests_before_the_first_frame_coalesce_without_a_compile_target() {
    let material = MaterialReload::new();
    let first = material.request(hook());
    let mut newest_hook = hook();
    newest_hook.name = "hooks/newest.wgsl".into();
    let newest = material.request(newest_hook);

    assert_eq!(
        material.take_outcomes(),
        [MaterialOutcome::Superseded { serial: first }]
    );
    assert!(material.accepted().is_none());
    let mut state = material.state();
    let waiting = state.queue.waiting.as_ref().expect("waiting request");
    assert_eq!(waiting.serial, newest);
    assert_eq!(waiting.hook.name, "hooks/newest.wgsl");
    assert!(state.start().is_none(), "compilation waits for the scene");
    assert!(!state.queue.running);
}

#[test]
fn a_burst_during_a_compile_supersedes_waiting_requests_before_they_compile() {
    let mut state = State::default();
    state.queue.running = true;
    let material = reload(state);
    let serials: Vec<u64> = (0..4).map(|_| material.request(hook())).collect();
    assert_eq!(serials, [1, 2, 3, 4]);
    assert_eq!(
        material.take_outcomes(),
        [1, 2, 3].map(|serial| MaterialOutcome::Superseded { serial })
    );
    let state = material.state();
    assert_eq!(state.queue.waiting.as_ref().map(|job| job.serial), Some(4));
    assert!(state.queue.running, "no second compile started");
}

#[test]
fn a_replaced_device_draws_the_last_accepted_hook_after_the_restore_waits_for_the_old_compile() {
    // Serial 3 is accepted and drawing; serial 4 is compiling for the old device.
    let material = reload(State {
        surface: Some((1, 1)),
        latest: 4,
        accepted: Some((hook(), 3)),
        drawing: true,
        queue: Queue {
            running: true,
            ..Queue::default()
        },
        ..State::default()
    });
    material.state().retargeted((2, 1));
    {
        let mut state = material.state();
        assert!(state.queue.start().is_none(), "no second compile starts");
        assert_eq!(state.queue.restore.as_ref().map(|job| job.serial), Some(3));
    }
    // The new device draws the built-in material meanwhile.
    let mut held = None;
    material.frame_boundary(&mut held, (2, 1));
    assert!(held.is_none());
    assert!(material.restoring());
    // The old job completes: it cannot publish, and the restore compiles next.
    let restore = {
        let mut state = material.state();
        state.post(candidate(4, (1, 1), true));
        state.queue.finished();
        state.queue.start().expect("the restore starts")
    };
    assert!(restore.restore && restore.serial == 3);
    assert_eq!(
        material.take_outcomes(),
        [MaterialOutcome::Retired { serial: 4 }]
    );
    // Until the restore resolves valid, nothing replaces the built-in pipeline.
    let mut pending = candidate(3, (2, 1), false);
    pending.restore = true;
    material.state().post(pending);
    material.frame_boundary(&mut held, (2, 1));
    assert!(held.is_none());
    assert!(material.restoring());
    assert_eq!(material.accepted().as_deref(), Some("hooks/moss.wgsl"));
}

#[test]
fn a_failed_compile_spawn_settles_the_jobs_queued_behind_it() {
    let job = |serial, restore| Job {
        hook: hook(),
        serial,
        requested: Instant::now(),
        restore,
    };
    let mut state = State {
        surface: Some((2, 1)),
        latest: 5,
        accepted: Some((hook(), 3)),
        queue: Queue {
            running: true,
            waiting: Some(job(5, false)),
            restore: Some(job(3, true)),
        },
        ..State::default()
    };
    state.spawn_failed(("hooks/moss.wgsl".into(), 4, false), "out of threads");
    let settled: Vec<_> = state.outcomes.iter().map(MaterialOutcome::serial).collect();
    assert_eq!(
        settled,
        [Some(4), None, Some(5)],
        "the failed job, the restore (no request of its own) and the request"
    );
    assert!(
        matches!(&state.outcomes[1], MaterialOutcome::Dropped { name, .. } if name == "hooks/moss.wgsl")
    );
    assert!(state.outcomes.iter().all(|outcome| matches!(outcome,
        MaterialOutcome::Rejected { diagnostics, .. } | MaterialOutcome::Dropped { diagnostics, .. }
            if diagnostics[0].message.contains("failed to start: out of threads"))));
    assert!(!state.queue.running && state.queue.start().is_none());
    assert!(state.accepted.is_none(), "the built-in material draws");
}

#[test]
fn a_ready_request_stops_being_ready_once_it_has_an_outcome() {
    for outcome in [
        MaterialOutcome::Superseded { serial: 4 },
        MaterialOutcome::Retired { serial: 4 },
    ] {
        let material = reload(State {
            ready: Some(4),
            ..State::default()
        });
        material
            .state()
            .report(MaterialOutcome::Superseded { serial: 3 });
        assert_eq!(material.ready(), Some(4), "another request's outcome");
        material.state().report(outcome);
        assert_eq!(material.ready(), None);
    }
}

#[test]
fn an_unconsumed_candidate_replaced_by_a_newer_one_is_superseded() {
    let mut state = State {
        surface: Some((1, 1)),
        latest: 4,
        ..State::default()
    };
    state.post(candidate(4, (1, 1), false));
    state.latest = 5;
    state.post(candidate(5, (1, 1), false));
    assert_eq!(state.outcomes, [MaterialOutcome::Superseded { serial: 4 }]);
    assert_eq!(
        state.candidate.as_ref().map(|candidate| candidate.serial),
        Some(5)
    );
}

#[test]
fn an_accepted_hook_that_fails_on_a_rebuilt_surface_leaves_the_built_in_material() {
    let material = reload(State {
        surface: Some((2, 1)),
        latest: 3,
        accepted: Some((hook(), 3)),
        restoring: Some(candidate(3, (2, 1), true)),
        ..State::default()
    });
    assert!(material.restoring());
    let mut held = None;
    material.frame_boundary(&mut held, (2, 1));
    assert!(held.is_none(), "nothing replaces the built-in pipeline");
    assert_eq!(material.accepted(), None);
    assert!(!material.restoring());
    let outcomes = material.take_outcomes();
    assert!(
        matches!(&outcomes[..], [MaterialOutcome::Dropped { name, diagnostics }]
            if name == "hooks/moss.wgsl" && diagnostics[0].message == "no longer compiles"),
        "{outcomes:?}"
    );
}

#[test]
fn an_unvalidated_restore_keeps_the_accepted_intent_across_another_rebuild() {
    let material = reload(State {
        surface: Some((2, 1)),
        latest: 3,
        accepted: Some((hook(), 3)),
        drawing: true,
        ..State::default()
    });
    let revision = material.revision();
    material.state().rebuilt((2, 2));
    assert!(material.restoring());
    assert!(material.revision() > revision, "a report shows the restore");
    material.state().restoring = Some(candidate(3, (2, 2), false));
    let mut held = None;
    for _ in 0..3 {
        material.frame_boundary(&mut held, (2, 2));
        assert!(held.is_none(), "an unresolved restore never draws");
    }
    assert_eq!(material.accepted().as_deref(), Some("hooks/moss.wgsl"));
    // Replaced again before it resolved: the restore for the old surface is dropped, and
    // the hook stays accepted for the next one.
    material.state().rebuilt((3, 3));
    assert!(material.state().restoring.is_none());
    assert_eq!(material.accepted().as_deref(), Some("hooks/moss.wgsl"));
    assert!(material.restoring());
    assert_eq!(material.take_outcomes(), Vec::<MaterialOutcome>::new());
}

#[test]
fn the_hook_wraps_the_single_material_read_and_follows_the_glue() {
    let point = POINT;
    let scene = format!("fn shade() {{ let material={point}; }}");
    let combined = combine(&scene, "fn cooked_surface() {}").expect("one hook point");
    assert!(combined.text.starts_with(&scene));
    assert!(
        combined
            .text
            .contains("return cooked_hooked_material(materials[input.material], input);")
    );
    assert_eq!(
        &combined.text[combined.hook_offset..],
        "fn cooked_surface() {}"
    );
    let Err(missing) = combine("fn shade() {}", "") else {
        panic!("no hook point");
    };
    assert_eq!(missing, thrum_render::contribution::HookPointError::Missing);
    let Err(repeated) = combine(&format!("{point} {point}"), "") else {
        panic!("two hook points");
    };
    assert_eq!(
        repeated,
        thrum_render::contribution::HookPointError::Duplicate(2)
    );
}

/// A hook refused because `scene` has no single hook point.
fn refused_by_scene(scene: &str, serial: u64, target: (u64, u64)) -> Candidate {
    let mut refused = candidate(serial, target, true);
    let error = combine(scene, "").err().expect("refused");
    refused.refused[0].message =
        format!("{error}; the cooked material hook does not support this scene shader");
    refused
}

#[test]
fn a_scene_without_one_hook_point_keeps_the_accepted_hook_and_recovers_to_built_in() {
    let point = POINT;
    // A request refused on the current surface keeps the accepted hook drawing.
    let material = reload(State {
        surface: Some((2, 1)),
        latest: 4,
        accepted: Some((hook(), 3)),
        drawing: true,
        candidate: Some(refused_by_scene(&format!("{point}{point}"), 4, (2, 1))),
        ..State::default()
    });
    let mut held = None;
    material.frame_boundary(&mut held, (2, 1));
    assert!(held.is_none(), "nothing replaces the accepted pipeline");
    assert_eq!(material.accepted().as_deref(), Some("hooks/moss.wgsl"));
    assert!(!material.restoring());
    let outcomes = material.take_outcomes();
    assert!(
        matches!(&outcomes[..], [MaterialOutcome::Rejected { serial: 4, diagnostics }]
            if diagnostics[0].message.contains("2 `scene material read` hook points")),
        "{outcomes:?}"
    );
    // A rebuilt surface whose shader lost the hook point draws the built-in material
    // and names the missing hook point.
    material.state().rebuilt((2, 2));
    material.state().restoring = Some(refused_by_scene("fn shade() {}", 3, (2, 2)));
    material.frame_boundary(&mut held, (2, 2));
    assert!(held.is_none(), "the built-in material keeps drawing");
    assert_eq!(material.accepted(), None);
    assert!(!material.restoring());
    let outcomes = material.take_outcomes();
    assert!(
        matches!(&outcomes[..], [MaterialOutcome::Dropped { name, diagnostics }]
            if name == "hooks/moss.wgsl"
                && diagnostics[0].message.starts_with("the scene shader has no `scene material read` hook point")),
        "{outcomes:?}"
    );
}

#[test]
fn offsets_become_hook_lines_and_character_columns() {
    let hook = "fn a() {}\n// é\n  let x = y;\n";
    assert_eq!(locate(hook, 0), Some((1, 1)));
    let y = hook.find('y').expect("y");
    assert_eq!(locate(hook, y), Some((3, 11)));
    let after_accent = hook.find("\n  let").expect("line 3");
    assert_eq!(locate(hook, after_accent), Some((2, 5)));
    assert_eq!(locate(hook, hook.len() + 1), None);
}

#[test]
fn naga_messages_lose_their_combined_source_rendering() {
    let parse = "\nShader 'cooked material hook' parsing error: expected ';', found 'let'\n   ┌─ wgsl:812:5\n   │\n812 │     let\n   │     ^^^ expected ';'\n\n";
    assert_eq!(summary(parse), "expected ';', found 'let'");
    let validation = "\nShader validation error: Function [4] 'cooked_surface' is invalid\n  ┌─ :3:1\n  │\n  = Expression [2] is invalid\n  = Type resolution failed\n";
    assert_eq!(
        summary(validation),
        "Function [4] 'cooked_surface' is invalid; Expression [2] is invalid; Type resolution failed"
    );
    assert_eq!(
        summary("unresolved value 'roughnes'"),
        "unresolved value 'roughnes'"
    );
}

fn valid_candidate(serial: u64, target: (u64, u64), name: &str) -> Candidate {
    Candidate {
        serial,
        target,
        hook: MaterialHook {
            name: name.into(),
            source: String::new(),
        },
        pipeline: Some(PipelineSet(None)),
        requested: Instant::now(),
        prepare: Duration::ZERO,
        checks: vec![
            VariantCheck::scope_only(VariantPath::RigidMain, Resolving::Ready(None)),
            VariantCheck::scope_only(
                VariantPath::FoliageMain { cutout: false },
                Resolving::Ready(None),
            ),
            VariantCheck::scope_only(
                VariantPath::FoliageMain { cutout: true },
                Resolving::Ready(None),
            ),
            VariantCheck::scope_only(
                VariantPath::FoliageSecondary {
                    index: 0,
                    cutout: false,
                },
                Resolving::Ready(None),
            ),
            VariantCheck::scope_only(
                VariantPath::FoliageSecondary {
                    index: 0,
                    cutout: true,
                },
                Resolving::Ready(None),
            ),
        ],
        refused: Vec::new(),
        restore: false,
    }
}

#[test]
fn foliage_material_combine_wraps_hook_point_with_wind_and_forward_entries() {
    let point = POINT;
    let scene = format!("fn read() -> MaterialRecord {{ return {point}; }}");
    let combined = combine_foliage(&scene, "fn cooked_surface() {}").expect("foliage hook point");
    assert!(
        combined
            .text
            .contains("return plant_coloured(cooked_hooked_material(materials[0], input), input);")
    );
    assert!(combined.text.contains("fn plant_vertex("));
    assert!(combined.text.contains("fn cooked_hooked_material("));
    assert_eq!(
        &combined.text[combined.hook_offset..],
        "fn cooked_surface() {}"
    );
    assert_eq!(
        combine_foliage("fn read() {}", "").err(),
        Some(thrum_render::contribution::HookPointError::Missing)
    );
    assert_eq!(
        combine_foliage(&format!("{point} {point}"), "").err(),
        Some(thrum_render::contribution::HookPointError::Duplicate(2))
    );
    assert!(supported_foliage_entry("fragment", false));
    assert!(supported_foliage_entry("shadowed_fragment", false));
    assert!(!supported_foliage_entry("cooked_detail_fragment", false));
    assert!(supported_foliage_entry("secondary_fragment", true));
    assert!(supported_foliage_entry("secondary_shadowed_fragment", true));
    assert!(!supported_foliage_entry("fragment", true));
    assert_eq!(foliage_modes_label(true, true), "solid and cutout");
    assert_eq!(foliage_modes_label(true, false), "solid");
    assert_eq!(foliage_modes_label(false, true), "cutout");
}

#[test]
fn foliage_material_setup_refuses_empty_modes_and_unsupported_entries_by_view() {
    let valid_scene = format!("fn read() -> MaterialRecord {{ return {POINT}; }}");
    let empty = validate_foliage_sources(
        false,
        false,
        (&valid_scene, "fragment"),
        &[],
        "hooks/empty.wgsl",
        "",
    )
    .err()
    .expect("empty modes refused");
    assert_eq!(empty[0].file, "hooks/empty.wgsl");
    assert!(empty[0].message.contains("no active batch mode"));

    let bad = validate_foliage_sources(
        false,
        true,
        (&valid_scene, "cooked_detail_fragment"),
        &[("fn no_hook() {}", "fragment")],
        "hooks/bad-entry.wgsl",
        "",
    )
    .err()
    .expect("unsupported entries refused");
    assert!(bad.iter().any(|d| d.file == "hooks/bad-entry.wgsl"
        && d.message.contains("foliage cutout (main)")
        && d.message.contains("cooked_detail_fragment")));
    assert!(bad.iter().any(|d| d.file == "hooks/bad-entry.wgsl"
        && d.message.contains("foliage cutout (secondary view 0)")
        && d.message.contains("unsupported fragment entry `fragment`")));
    assert!(bad.iter().any(|d| d.file == "hooks/bad-entry.wgsl"
        && d.message.contains("foliage cutout (secondary view 0)")
        && d.message.contains("no `scene material read` hook point")));
}

#[test]
fn foliage_material_failed_cutout_variant_reports_named_diagnostic_and_keeps_previous() {
    let mut failed = valid_candidate(4, (1, 1), "hooks/cutout-bad.wgsl");
    failed.checks[2].failure = Some("override scene_alpha_cutoff invalid".into());
    let material = reload(State {
        surface: Some((1, 1)),
        latest: 4,
        accepted: Some((hook(), 3)),
        drawing: true,
        candidate: Some(failed),
        ..State::default()
    });
    let mut held = None;
    material.frame_boundary(&mut held, (1, 1));
    assert!(
        held.is_none(),
        "a failed cutout variant must not replace the active set"
    );
    assert_eq!(
        material.accepted().as_deref(),
        Some("hooks/moss.wgsl"),
        "previous accepted hook stays active"
    );
    assert!(!material.restoring());
    let outcomes = material.take_outcomes();
    assert!(
        matches!(
            &outcomes[..],
            [MaterialOutcome::Rejected { serial: 4, diagnostics }]
            if diagnostics.len() == 1
                && diagnostics[0].file == "hooks/cutout-bad.wgsl"
                && diagnostics[0].message.contains("foliage cutout (main)")
                && diagnostics[0].message.contains("override scene_alpha_cutoff invalid")
        ),
        "{outcomes:?}"
    );
}

#[test]
fn foliage_material_skipped_submission_holds_ready_until_promoted_or_superseded() {
    let material = reload(State {
        surface: Some((1, 1)),
        latest: 1,
        candidate: Some(valid_candidate(1, (1, 1), "hooks/first.wgsl")),
        ..State::default()
    });
    let mut held = None;
    // Frame 1 boundary validates and holds the candidate, then submission is skipped.
    assert!(!material.settled());
    material.frame_boundary(&mut held, (1, 1));
    assert!(material.settled());
    assert!(held.is_some());
    assert_eq!(material.ready(), Some(1));
    assert!(material.accepted().is_none());
    assert_eq!(material.take_outcomes(), []);

    // Frame 2 boundary with no new request keeps the held candidate ready.
    material.frame_boundary(&mut held, (1, 1));
    assert!(held.is_some());
    assert_eq!(material.ready(), Some(1));
    assert_eq!(material.take_outcomes(), []);

    // A newer request arrives before submission: the held candidate is superseded.
    let newer = material.request(MaterialHook {
        name: "hooks/second.wgsl".into(),
        source: String::new(),
    });
    assert_eq!(newer, 2);
    material.frame_boundary(&mut held, (1, 1));
    assert!(held.is_none());
    assert_eq!(material.ready(), None);
    assert_eq!(
        material.take_outcomes(),
        [MaterialOutcome::Superseded { serial: 1 }]
    );

    // The newer candidate validates, waits across a skipped frame, and promotes on submission.
    material
        .state()
        .post(valid_candidate(2, (1, 1), "hooks/second.wgsl"));
    material.frame_boundary(&mut held, (1, 1));
    assert_eq!(material.ready(), Some(2));
    let eligible = held.take().expect("eligible replacement");
    assert!(material.promote(eligible));
    assert_eq!(material.ready(), None);
    assert_eq!(material.accepted().as_deref(), Some("hooks/second.wgsl"));
    let outcomes = material.take_outcomes();
    assert!(
        matches!(
            &outcomes[..],
            [MaterialOutcome::Promoted { serial: 2, name, .. }] if name == "hooks/second.wgsl"
        ),
        "{outcomes:?}"
    );
}

#[test]
fn foliage_material_rebuild_restores_set_or_drops_on_failed_secondary_cutout() {
    let material = reload(State {
        surface: Some((1, 1)),
        latest: 2,
        accepted: Some((
            MaterialHook {
                name: "hooks/forest.wgsl".into(),
                source: String::new(),
            },
            2,
        )),
        drawing: true,
        ..State::default()
    });
    // Surface rebuild retargets the accepted hook as a restore.
    material.state().retargeted((2, 1));
    assert!(material.restoring());
    let restore_job = material.state().queue.start().expect("restore job");
    assert!(restore_job.restore && restore_job.serial == 2);

    // Successful restore brings back the full set together.
    let mut restored = valid_candidate(2, (2, 1), "hooks/forest.wgsl");
    restored.restore = true;
    material.state().post(restored);
    let mut held = None;
    material.frame_boundary(&mut held, (2, 1));
    let eligible = held.take().expect("restored set");
    assert!(!material.promote(eligible));
    assert!(!material.restoring());
    assert_eq!(material.accepted().as_deref(), Some("hooks/forest.wgsl"));
    assert_eq!(material.take_outcomes(), []);

    // Second rebuild where secondary cutout fails drops the accepted hook with a named path.
    material.state().retargeted((3, 1));
    let mut broken = valid_candidate(2, (3, 1), "hooks/forest.wgsl");
    broken.restore = true;
    broken.checks[4].failure = Some("mirror cutout validation failed".into());
    material.state().post(broken);
    material.frame_boundary(&mut held, (3, 1));
    assert!(held.is_none());
    assert!(!material.restoring());
    assert_eq!(material.accepted(), None);
    let outcomes = material.take_outcomes();
    assert!(
        matches!(
            &outcomes[..],
            [MaterialOutcome::Dropped { name, diagnostics }]
            if name == "hooks/forest.wgsl"
                && diagnostics[0].file == "hooks/forest.wgsl"
                && diagnostics[0].message.contains("foliage cutout (secondary view 0)")
                && diagnostics[0].message.contains("mirror cutout validation failed")
        ),
        "{outcomes:?}"
    );
}

#[test]
fn a_surface_constructor_can_enable_thin_light_without_naming_a_member() {
    let config = thrum_render::SceneShaderConfig::examples()[0];
    let scene = super::hook_program(config, false);
    let hook = "fn cooked_surface(given: CookedSurface, at: CookedSurfacePoint) -> CookedSurface {
        return CookedSurface(given.base_colour, given.roughness, given.metalness, given.emissive, given.occlusion, vec4(1.0,0.2,0.3,1.0));
    }";
    let result = combine(&scene, hook).unwrap();
    assert!(result.text.contains("fn direct_brdf_translucent("));
    wgpu::naga::front::wgsl::parse_str(&result.text).expect("constructed surface");
}
