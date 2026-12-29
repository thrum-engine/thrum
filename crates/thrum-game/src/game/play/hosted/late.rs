//! Tells the attached tool's memory of late pictures what each call of the game does.

use std::time::Duration;

use thrum_core::noted::{self, Work};
use thrum_render::runtime::FrameSample;

use super::{DevFrames, Instant, Source, World};
use crate::{
    TestGame,
    dev::late::{Late, Stages},
};

/// What the renderer said of the pictures that are done, on its way to the game that keeps it.
#[derive(Default)]
pub(super) struct Done {
    stages: Vec<(u64, Stages)>,
    passes: Option<Vec<(String, f64)>>,
    /// The next picture asks the graphics chip how long its passes take.
    pub(super) times: bool,
}

impl Done {
    pub(super) fn observe(&mut self, sample: &FrameSample) {
        let micros = |time: Duration| u32::try_from(time.as_micros()).unwrap_or(u32::MAX);
        let stages = Stages {
            upload: micros(sample.extract_cpu + sample.upload_cpu),
            encode: micros(sample.encode_cpu),
            wait: micros(sample.surface_wait),
        };
        if self.stages.len() < 16 {
            self.stages.push((sample.submission_order, stages));
        }
        if let Some(timings) = sample
            .gpu_pass_ns
            .as_ref()
            .filter(|_| sample.timing_requested)
        {
            let passes = timings.passes().iter();
            self.passes = Some(
                passes
                    .map(|pass| (pass.name.to_string(), pass.nanoseconds))
                    .collect(),
            );
        }
    }
}

fn late(game: &mut TestGame) -> Option<&mut Late> {
    game.session.dev_link.as_mut().map(|link| &mut link.late)
}

/// Step the game, and remember how long the tick took.
pub(super) fn step(game: &mut TestGame) -> crate::Result {
    if game.session.dev_link.is_none() {
        return game.step();
    }
    let start = Instant::now();
    let stepped = game.step();
    let tick = game.session.world.runtime.tick();
    if let Some(late) = late(game) {
        late.ticked(tick, start.elapsed());
    }
    stepped
}

impl World {
    /// A call of the game begins.
    pub(super) fn late_begins(&self, game: &mut TestGame, now: Duration) {
        let Some(link) = &mut game.session.dev_link else {
            return;
        };
        let display = !link.has_no_display();
        // Retrospective hitch costs start with the first picture. They
        // never reactivate a closed profile or clear every rule's row.
        game.session.world.authority.track_hitches();
        let program = &game.definition.program;
        let late = &mut link.late;
        late.follow(&game.presentation.viewers[0].notes);
        game.session
            .world
            .candidate
            .notes
            .clone_from(&game.presentation.viewers[0].notes);
        if let Some(frames) = &self.dev_frames {
            let mut done = frames.done.lock().expect("done pictures");
            for (submission, stages) in done.stages.drain(..) {
                late.measured(submission, stages);
            }
            if let Some(passes) = done.passes.take() {
                late.passes(passes);
            }
            done.times = late.times_passes();
        }
        late.begin(now, display, |rule| program.rule_name(rule));
    }

    /// The world has gone as far as it does for this picture. Keep what its rules did, for it and for whoever
    /// asked for the picture's costs.
    pub(super) fn late_advanced(&self, game: &mut TestGame, still: bool) {
        let tick = game.session.world.runtime.tick();
        let Some(link) = &mut game.session.dev_link else {
            return;
        };
        let Some(profile) = &game.session.world.authority.profile else {
            return;
        };
        let (ticks, ran) = profile.take_call();
        if link.costs.armed()
            && let Some(frames) = &self.dev_frames
        {
            let call = game.definition.program.call_costs(ticks, &ran);
            frames.costs.lock().expect("frame costs").call = Some(call);
        }
        link.late.advanced(tick, ran, still);
    }
}

impl Source {
    /// Before the game is called, a saved change can be brought in.
    pub(super) fn late_arrives(&self) -> noted::Notes {
        let mut game = self.game.borrow_mut();
        if let Some(late) = late(&mut game) {
            late.arrive();
        }
        game.presentation.viewers[0].notes.clone()
    }

    pub(super) fn late_drew(&self, start: Instant) {
        if let Some(late) = late(&mut self.game.borrow_mut()) {
            late.drew(start.elapsed());
        }
    }
}

impl DevFrames {
    /// Whether the graphics chip should time the passes of the next picture for the memory of late ones.
    pub(super) fn times_for_late(&self) -> bool {
        self.done.lock().expect("done pictures").times
    }
}

/// What a tool has the game do, by name.
pub(super) fn for_a_tool<T>(
    notes: &noted::Notes,
    what: &'static str,
    run: impl FnOnce() -> T,
) -> T {
    notes.time(Work::Tool, || what.into(), run)
}
