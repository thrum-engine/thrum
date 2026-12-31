//! Join frame costs to the display opportunities and quality settings that
//! produced them. This state outlives individual render slots.

use crate::{
    governor::{
        DisplayRecord, FrameCost, GivesWay, Governor, Order, QualityState, SampleMark, TimingSource,
    },
    render_config::scale::RenderScale,
    resources::{
        native::{NativeOutcome, NativeSegment},
        quality::QualityKnob,
    },
    runtime_host::sample::{FrameSample, GovernorFrame},
    timing::TimingCategory,
};
use std::{
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

pub(super) struct GovernorHost {
    policy: Governor,
    display: DisplayRecord,
    preparing: bool,
    frame_transition: (u64, u64),
    first_frame: bool,
    world: WorldCost,
    finished: Finished,
    knobs: GovernorKnobs,
}

/// Updates of the world, and how long they took together.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
struct Updates {
    count: u32,
    took: Duration,
}

/// What the world's updates cost the thread that draws, when both share it.
#[derive(Default)]
struct WorldCost {
    /// The updates that the last picture with any waited for. They hold up every picture beside them.
    last: Updates,
    /// The updates since the last picture was submitted.
    since: Updates,
}

impl WorldCost {
    /// The world made its due updates. A page that shows every second refresh makes some of them
    /// with no picture, and those hold up the next one all the same.
    fn updated(&mut self, count: u32, took: Duration) {
        self.since.count = self.since.count.saturating_add(count);
        self.since.took = self.since.took.saturating_add(took);
    }

    fn submitted(&mut self) {
        if self.since.count > 0 {
            self.last = std::mem::take(&mut self.since);
        }
    }

    /// The updates that held this picture up.
    fn beside(&self, sample: &FrameSample) -> Updates {
        if sample.world_threaded {
            // A world on a thread of its own holds no picture up.
            Updates::default()
        } else if sample.completed_ticks > 0 {
            Updates {
                count: sample.completed_ticks,
                took: sample.tick_cpu,
            }
        } else {
            self.last
        }
    }
}

/// How long after its submission the graphics chip had finished each of the last pictures, in
/// nanoseconds, by the order they were submitted in. Zero until one is finished.
#[derive(Clone, Default)]
pub(super) struct Finished(Arc<[AtomicU64; 8]>);

impl Finished {
    pub(super) fn after(&self, order: u64, elapsed: Duration) {
        let nanoseconds = u64::try_from(elapsed.as_nanos()).unwrap_or(u64::MAX);
        let at = usize::try_from(order % self.0.len() as u64).unwrap_or_default();
        self.0[at].store(nanoseconds.max(1), Ordering::Release);
    }

    /// The soonest of them. Everything else that runs on the machine can only make the news of a
    /// picture later than the chip was, never sooner.
    fn soonest(&self) -> Option<Duration> {
        let finished = self.0.iter().map(|picture| picture.load(Ordering::Acquire));
        finished
            .filter(|&nanoseconds| nanoseconds != 0)
            .min()
            .map(Duration::from_nanos)
    }
}

struct GovernorKnobs {
    committed: Arc<[QualityKnob]>,
    apply_tier: bool,
    snapshot_dirty: bool,
}

#[derive(Clone, Copy)]
struct DisplayTick {
    number: u64,
    presented: bool,
    mark: Option<SampleMark>,
}

/// A fresh display link starts at an unknown tick but preserves the total
/// count of missed opportunities across surface changes.
#[derive(Default)]
pub(super) struct DisplayHistory {
    tick: Option<DisplayTick>,
    missed: u64,
}

impl DisplayHistory {
    pub(super) fn unnumbered(&self) -> bool {
        self.tick.is_none()
    }
    pub(super) fn forget_tick(&mut self) {
        self.tick = None;
    }
    pub(super) fn missed(&self) -> u64 {
        self.missed
    }

    pub(super) fn presented(&mut self) {
        if let Some(tick) = self.tick.as_mut() {
            tick.presented = true;
        }
    }

    pub(super) fn begin(
        &mut self,
        number: u64,
        now: Duration,
        generation: (u64, u64),
        mut governor: Option<&mut GovernorHost>,
    ) {
        if self.tick.is_some_and(|tick| tick.number == number) {
            return;
        }
        if let Some(policy) = governor.as_deref_mut() {
            policy.boundary(now, generation);
        }
        let mark = governor.as_ref().map(|governor| governor.policy.mark());
        if let Some(previous) = self.tick {
            let gap = number.saturating_sub(previous.number).saturating_sub(1);
            let count = gap + u64::from(!previous.presented);
            self.missed = self.missed.saturating_add(count);
            // A gap straddling a build has no reliably attributable observations.
            if let Some(governor) = governor
                && let Some(mark) = mark
                && previous.mark == Some(mark)
            {
                // A coalesced callback counts against delivery, but it has no
                // render outcome. It breaks a streak of known render misses.
                if gap == 0 {
                    governor
                        .policy
                        .observe_missed(mark, count, previous.presented);
                } else {
                    governor.policy.interrupt_display_observations(mark);
                }
            }
        }
        self.tick = Some(DisplayTick {
            number,
            presented: false,
            mark,
        });
    }
}

impl GovernorHost {
    pub(super) fn new(
        scale: RenderScale,
        display: DisplayRecord,
        order: Order,
        offered: &[GivesWay],
        generation: (u64, u64),
    ) -> Self {
        Self {
            policy: Governor::new(scale, display).with_order(order, offered),
            display,
            preparing: false,
            frame_transition: generation,
            first_frame: false,
            world: WorldCost::default(),
            finished: Finished::default(),
            knobs: GovernorKnobs {
                committed: Arc::from([]),
                apply_tier: true,
                snapshot_dirty: true,
            },
        }
    }

    pub(super) fn set_display(&mut self, display: DisplayRecord, preparing: bool) {
        self.display = display;
        self.preparing = preparing;
    }

    pub(super) fn shown_at(&mut self, output_percent: u32) {
        self.policy.shown_at(output_percent);
    }

    pub(super) fn policy(&self) -> &Governor {
        &self.policy
    }
    pub(super) fn interval(&self) -> Duration {
        self.display.interval
    }

    pub(super) fn observe_animation(
        &mut self,
        order: u64,
        interval: Duration,
        page: Duration,
        finished: Option<Duration>,
    ) {
        let mark = self.policy.mark();
        let cost = FrameCost {
            world: self.world.last.took.min(page),
            updates: self.world.last.count,
            ..self.policy.animation_frame(interval, page, finished)
        };
        self.policy.observe(order, mark, cost);
    }

    pub(super) fn finished(&self) -> Finished {
        self.finished.clone()
    }

    pub(super) fn finished_in(&self, pending: usize) -> Option<Duration> {
        (pending <= 1).then(|| self.finished.soonest()).flatten()
    }

    pub(super) fn boundary(&mut self, now: Duration, generation: (u64, u64)) {
        if self.frame_transition != generation {
            self.frame_transition = generation;
            self.first_frame = true;
            self.refresh();
        }
        self.policy
            .boundary(now, self.display, self.preparing || self.first_frame);
    }

    /// The display opportunity carries the same mark as the tier chosen here,
    /// even if the caller does not need to touch an individual control.
    pub(super) fn commit(
        &mut self,
        now: Duration,
        offered: Option<Vec<GivesWay>>,
        history: &mut DisplayHistory,
    ) -> (QualityState, bool) {
        if let Some(offered) = offered {
            self.policy.offer(&offered);
        }
        let changed = self.policy.commit(now);
        let state = self.policy.state();
        let mark = self.policy.mark();
        if let Some(tick) = &mut history.tick {
            tick.mark = Some(mark);
        }
        (state, !mark.held() && (self.knobs.apply_tier || changed))
    }

    pub(super) fn needs_offer(&self) -> bool {
        self.knobs.apply_tier
    }
    pub(super) fn applied(&mut self) {
        self.knobs.apply_tier = false;
    }
    pub(super) fn dirty_knobs(&mut self) {
        self.knobs.snapshot_dirty = true;
    }
    pub(super) fn needs_snapshot(&self) -> bool {
        self.knobs.snapshot_dirty
    }
    pub(super) fn record_knobs(&mut self, mut knobs: Vec<QualityKnob>) {
        knobs.retain(|knob| knob.governor_steps.is_some());
        self.knobs.committed = knobs.into();
        self.knobs.snapshot_dirty = false;
    }

    pub(super) fn frame(&self) -> GovernorFrame {
        GovernorFrame {
            state: self.policy.state(),
            knobs: Arc::clone(&self.knobs.committed),
            order: self.policy.order(),
            spent: self.policy.spent(),
            source: self.policy.source(),
            budget: self.policy.budget(),
            display: self.display,
            mark: self.policy.mark(),
            aerial_age: None,
            chart_update: None,
            chart_position: None,
            chart_change: None,
        }
    }

    pub(super) fn submitted(&mut self) {
        self.first_frame = false;
        self.world.submitted();
    }

    /// The world made this many updates in this time, with or without a picture to follow.
    pub(super) fn updated(&mut self, count: u32, took: Duration) {
        self.world.updated(count, took);
    }

    pub(super) fn refresh(&mut self) {
        self.knobs.apply_tier = true;
        self.knobs.snapshot_dirty = true;
    }

    /// Offer a completed sample's cost to the policy: the cost, and whether the
    /// policy admitted it.
    pub(super) fn observe(&mut self, sample: &FrameSample) -> Option<(FrameCost, bool)> {
        let frame = sample.governor.as_ref()?;
        let gpu = sample.gpu_pass_ns.as_ref().and_then(|timing| {
            let segment = match sample.native_segment.as_ref().map(NativeSegment::outcome) {
                Some(NativeOutcome::Timed([start, end])) => (end - start) * 1e9,
                Some(NativeOutcome::Pending | NativeOutcome::Failed) => return None,
                _ => 0.0,
            };
            let measured = timing.sum() + sample.gpu_present_ns.unwrap_or_default();
            // Passes can overlap. Use the timed output interval when available,
            // with a floor from passes that can outlast the output consumer. It
            // starts at the first pass and ends with the output, so it holds the
            // native segment between the two.
            let span = timing
                .timed_pass_span_nanoseconds()
                .map_or(measured + segment, |span| {
                    timing
                        .passes()
                        .iter()
                        .fold(span, |span, pass| span.max(pass.nanoseconds))
                });
            let scale_work =
                timing.bucket(TimingCategory::Forward) + timing.bucket(TimingCategory::Effects);
            // Discount the scale-dependent share by the same overlap. Gaps
            // and the separately timed native segment stay fixed on recovery.
            let scale_work = if span < measured {
                scale_work * (span / measured)
            } else {
                scale_work
            };
            let ns = |value| Duration::try_from_secs_f64(value * 1e-9).ok();
            Some((ns(span)?, ns(scale_work)?))
        });
        let Updates {
            count: updates,
            took: world,
        } = self.world.beside(sample);
        let processor = sample.render_cpu + world;
        let gpu = gpu.map(|(elapsed, scale_dependent)| FrameCost {
            elapsed,
            scale_dependent,
            processor,
            world,
            updates,
            source: TimingSource::Gpu,
        });
        #[cfg(not(target_arch = "wasm32"))]
        let gpu = gpu.or(Some(FrameCost {
            elapsed: processor,
            scale_dependent: Duration::ZERO,
            processor,
            world,
            updates,
            source: TimingSource::RenderCpu,
        }));
        let cost = gpu?;
        let admitted = self
            .policy
            .observe(sample.submission_order, frame.mark, cost);
        Some((cost, admitted))
    }
}

#[cfg(test)]
mod tests {
    use super::{DisplayHistory, Duration, Finished, Updates, WorldCost};
    use crate::runtime::tests::sample;

    #[test]
    fn a_repeated_tick_keeps_its_present_and_a_fresh_display_keeps_the_count() {
        let mut history = DisplayHistory::default();
        history.begin(10, Duration::ZERO, (0, 0), None);
        history.presented();
        history.begin(10, Duration::ZERO, (0, 0), None);
        history.begin(12, Duration::ZERO, (0, 0), None);
        assert_eq!(history.missed(), 1);
        history.begin(13, Duration::ZERO, (0, 0), None);
        assert_eq!(history.missed(), 2);
        history.forget_tick();
        assert!(history.unnumbered());
        history.begin(100, Duration::ZERO, (1, 0), None);
        assert_eq!(history.missed(), 2);
    }

    /// On a page that shows every second refresh, all the updates can fall between two pictures.
    /// What a slow one took must not count after that.
    #[test]
    fn an_update_that_no_picture_was_made_of_holds_up_the_next() {
        let ms = Duration::from_millis;
        let mut world = WorldCost::default();
        let mut picture = sample(1);
        picture.tick_cpu = ms(12);
        world.updated(1, ms(12));
        world.submitted();
        assert_eq!(world.beside(&picture).took, ms(12));
        picture.completed_ticks = 0;
        assert_eq!(world.beside(&picture).took, ms(12));
        for _ in 0..2 {
            world.updated(1, ms(2));
            world.updated(0, ms(0));
            world.submitted();
        }
        let light = Updates {
            count: 1,
            took: ms(2),
        };
        assert_eq!(world.beside(&picture), light);
        // Nothing was due before this one, which stands beside those that waited.
        world.submitted();
        assert_eq!(world.beside(&picture), light);
        picture.world_threaded = true;
        assert_eq!(world.beside(&picture), Updates::default());
    }

    #[test]
    fn late_news_of_a_quick_picture_does_not_speak_against_the_chip() {
        let ms = Duration::from_millis;
        let finished = Finished::default();
        assert_eq!(finished.soonest(), None);
        for (order, elapsed) in (0..).zip([9, 3, 12, 11, 9, 14, 10, 9]) {
            finished.after(order, ms(elapsed));
        }
        assert_eq!(finished.soonest(), Some(ms(3)));
        // Eight slow ones in a row are the chip's own.
        for order in 8..16 {
            finished.after(order, ms(12));
        }
        assert_eq!(finished.soonest(), Some(ms(12)));
    }
}
