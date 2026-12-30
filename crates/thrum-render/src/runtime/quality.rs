//! Schedule the display policy and apply its decisions at the frame boundary.

use super::{
    FrameError, FrameWorld, GovernorFrame, RenderWorld, SceneSource,
    governor::{Finished, GovernorHost},
};
use crate::{
    governor::{DisplayRecord, GivesWay, Limit, Order, QualityState},
    resources::quality::QualityKnob,
};
use std::time::Duration;

impl<W: FrameWorld, V: SceneSource<W::Page>> RenderWorld<W, V> {
    /// Report whether the last submitted 3D frame retained view, soft-Sun and ambient histories.
    #[cfg(feature = "creation-counters")]
    #[must_use]
    pub fn ray_history_valid_for_probe(&self) -> (bool, bool, bool) {
        self.prepared.ray_history_valid_for_probe()
    }

    /// List contribution quality controls with committed values and declared invalidations.
    #[must_use]
    pub fn quality_knobs(&self) -> Vec<QualityKnob> {
        self.knobs_by_part().map(|(_, knob)| knob).collect()
    }

    /// Every quality control beside the part of the picture it belongs to.
    fn knobs_by_part(&self) -> impl Iterator<Item = (GivesWay, QualityKnob)> {
        let own = self
            .contribution
            .as_ref()
            .map_or_else(Vec::new, |entry| entry.quality_knobs());
        let effects = own
            .into_iter()
            .map(|knob| (GivesWay::of_effect(&knob.name), knob));
        effects.chain(self.prepared.quality_by_part())
    }

    /// The parts of the prepared scene that have something to give.
    fn offered(&self) -> Vec<GivesWay> {
        let mut parts = vec![GivesWay::Size];
        if self.prepared.has_monitors() {
            parts.push(GivesWay::Views);
        }
        for (part, knob) in self.knobs_by_part() {
            if knob.governor_steps.is_some() && !parts.contains(&part) {
                parts.push(part);
            }
        }
        parts
    }

    /// Stage a quality value for the next frame boundary.
    /// # Errors
    /// Refuses an absent contribution, unknown name or out-of-range value.
    pub fn set_quality_knob(
        &mut self,
        name: &str,
        value: u32,
    ) -> Result<(), crate::resources::quality::QualityError> {
        self.stage_quality_knob(name, value)?;
        if let Some(governor) = &mut self.governor {
            governor.dirty_knobs();
        }
        Ok(())
    }

    fn stage_quality_knob(
        &mut self,
        name: &str,
        value: u32,
    ) -> Result<(), crate::resources::quality::QualityError> {
        if let Some(result) = self
            .prepared
            .stage_quality_knob(name, value, self.governor.is_some())
        {
            return result;
        }
        self.contribution
            .as_mut()
            .ok_or(crate::resources::quality::QualityError::NoContribution)?
            .set_quality_knob(name, value)
    }
    /// Enable dynamic quality on a prepared 3D scene with render-scale support, giving way in the
    /// standard order. Returns whether the scene admitted it.
    pub fn enable_governor(&mut self, display: DisplayRecord) -> bool {
        self.govern(display, Order::STANDARD)
    }

    /// Enable dynamic quality as [`Self::enable_governor`] does, giving way in this order.
    pub fn govern(&mut self, display: DisplayRecord, order: Order) -> bool {
        if !self.prepared.supports_render_scale() {
            return false;
        }
        self.governor = Some(GovernorHost::new(
            self.active.render_scale,
            display,
            order,
            &self.offered(),
            (self.generation, self.presenter_generation),
        ));
        true
    }

    /// Let nothing give way any more. The picture keeps the scale it had until
    /// [`Self::set_render_scale`] sets another, and [`Self::govern`] begins again.
    pub fn stop_governing(&mut self) {
        self.governor = None;
    }

    /// Feed current platform facts and whether an extent candidate is being prepared or deferred.
    pub fn governor_display(&mut self, mut display: DisplayRecord, preparing: bool) {
        // What is made up between two pictures takes the chip from the next one.
        display.interval = display.interval.saturating_sub(self.making_up.took());
        if let Some(governor) = &mut self.governor {
            governor.set_display(display, preparing);
        }
    }

    /// Say what share of the display's size in each direction the picture is shown at, which sets
    /// how far its drawn size may give way.
    pub fn governor_shown_at(&mut self, output_percent: u32) {
        if let Some(governor) = &mut self.governor {
            governor.shown_at(output_percent);
        }
    }

    /// Whether the picture gives way to hold the display's rate.
    #[must_use]
    pub const fn is_governed(&self) -> bool {
        self.governor.is_some()
    }

    /// What the picture gives up now, or `None` when nothing governs it.
    #[must_use]
    pub fn governor_state(&self) -> Option<QualityState> {
        Some(self.governor.as_ref()?.policy().state())
    }

    /// The refresh of the display that the governor works to.
    #[must_use]
    pub fn governor_interval(&self) -> Option<Duration> {
        Some(self.governor.as_ref()?.interval())
    }

    /// What keeps frames from the display's rate, as far as the governor can tell.
    #[must_use]
    pub fn governor_limit(&self) -> Limit {
        self.governor
            .as_ref()
            .map_or(Limit::Nothing, |governor| governor.policy().state().limit)
    }

    /// How many refreshes of the display each picture should stay for: one, or two when a fast
    /// display cannot be held and nothing is left to give.
    #[must_use]
    pub fn governor_refreshes(&self) -> u8 {
        self.governor
            .as_ref()
            .map_or(1, |governor| governor.policy().state().refreshes)
    }

    /// A new numbered display-link opportunity. Sequence gaps and opportunities with no
    /// present call are counted as a render-side proxy.
    pub fn governor_display_tick(&mut self, now: Duration, number: u64) {
        self.display_history.begin(
            number,
            now,
            (self.generation, self.presenter_generation),
            self.governor.as_mut(),
        );
    }

    /// A present call for the current numbered display opportunity.
    pub fn governor_present_called(&mut self) {
        self.display_history.presented();
    }

    /// Total observed display-link ticks without a present call, a render-side proxy.
    #[must_use]
    pub fn governor_missed_ticks(&self) -> u64 {
        self.display_history.missed()
    }

    #[cfg(all(test, target_os = "macos"))]
    pub(super) fn last_governor_order(&self) -> Option<u64> {
        self.governor.as_ref()?.policy().last_observed_order()
    }

    /// Feed an elapsed RAF interval when the browser device cannot report GPU timestamps, how long
    /// the page itself worked in it and how soon the graphics chip had finished its picture, as
    /// [`finished_in`](Self::finished_in) says it.
    pub fn governor_animation_frame(
        &mut self,
        order: u64,
        interval: Duration,
        page: Duration,
        finished: Option<Duration>,
    ) {
        if let Some(governor) = &mut self.governor {
            governor.observe_animation(order, interval, page, finished);
        }
    }

    /// How soon after its submission the graphics chip has lately finished a picture. `None` when it
    /// is still at the one before the last, or when nothing governs the picture.
    #[must_use]
    pub fn finished_in(&self) -> Option<Duration> {
        let governor = self.governor.as_ref()?;
        governor.finished_in(self.pending_frames())
    }

    /// Where a submission's completion tells the governor how long it took.
    pub(super) fn governor_finished(&self) -> Option<Finished> {
        Some(self.governor.as_ref()?.finished())
    }

    pub(super) fn governor_boundary(&mut self, now: Duration) {
        let Some(governor) = &mut self.governor else {
            return;
        };
        governor.boundary(now, (self.generation, self.presenter_generation));
    }

    pub(super) fn commit_governor(&mut self, now: Duration) -> Result<(), FrameError> {
        let offered = match &self.governor {
            None => return Ok(()),
            Some(governor) => governor.needs_offer().then(|| self.offered()),
        };
        let Some(governor) = &mut self.governor else {
            return Ok(());
        };
        let (state, apply_knobs) = governor.commit(now, offered, &mut self.display_history);
        self.active.render_scale = state.scale;
        if !apply_knobs {
            return Ok(());
        }
        let staged: Vec<_> = self
            .knobs_by_part()
            .filter_map(|(part, knob)| {
                let steps = knob.governor_steps?;
                let value = steps[usize::from(state.level(part)).min(steps.len() - 1)];
                (value != knob.value).then_some((knob.name, value))
            })
            .collect();
        for (name, value) in staged {
            self.set_quality_knob(&name, value)
                .map_err(|error| FrameError::Scene(error.to_string()))?;
        }
        if let Some(governor) = &mut self.governor {
            governor.applied();
        }
        Ok(())
    }

    pub(super) fn record_committed_governor_knobs(&mut self) {
        if !self
            .governor
            .as_ref()
            .is_some_and(GovernorHost::needs_snapshot)
        {
            return;
        }
        let knobs = self.quality_knobs();
        if let Some(governor) = &mut self.governor {
            governor.record_knobs(knobs);
        }
    }

    /// Current governor values, also attached to encoded frames.
    #[must_use]
    pub fn governor_frame(&self) -> Option<GovernorFrame> {
        let governor = self.governor.as_ref()?;
        let mut frame = governor.frame();
        self.prepared.annotate_quality(&mut frame);
        Some(frame)
    }
}
