//! Admit one sample before the world sees it. Only successful commits settle
//! the queues and produce output warnings.

use crate::{
    Command, Delivery, Error, Result, input::command::Message, player::Roster,
    run::input::TickInputs,
};
use std::collections::VecDeque;
use thrum_core::noted::Work;
use {
    crate::TestGame,
    crate::game::{StepReport, recording},
    crate::runtime::CommitPolicy,
};

/// Session-side receipt for a single call to WorldRun::advance. The admission
/// is durable before dispatch. Screen queues stay here until that result arrives.
pub(in crate::game) struct Admission {
    pub(in crate::game) policy: CommitPolicy,
    recorded: Option<recording::Input>,
    poll: bool,
    screen_command: Option<Message>,
    replies: usize,
    #[cfg(feature = "dev")]
    samples_dev_actions: bool,
    #[cfg(all(feature = "dev", thrum_play))]
    tool_stepped: bool,
}

impl TestGame {
    /// Queue a command from the solo player for the next committed tick.
    /// Check for `Delivery::Queued` before stepping. A full queue or a command
    /// type with no reader in this game returns `Delivery::Closed`.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// #[derive(Command)] struct Buy(u16);
    /// fn buy(game: &mut thrum::TestGame) { let _ = game.send(Buy(12)); }
    /// ```
    pub fn send(&mut self, command: impl Command) -> Delivery {
        if self.screens.active().primary().submission.outbox_closed {
            return Delivery::Closed;
        }
        let readers = &self.definition.program().command_readers;
        self.session.controls_mut().queue_command(readers, command)
    }

    pub(in crate::game) fn report_notices(&mut self) {
        let warnings = self.session.take_output_warnings();
        self.show_notices(warnings);
    }

    fn show_notices(&mut self, warnings: impl IntoIterator<Item = String>) {
        if self.screens.get().is_none() {
            return;
        }
        #[cfg(feature = "multiplayer")]
        let serves = matches!(
            self.screens.active().primary().submission.match_saves.role,
            crate::save::params::ScreenSaveRole::WindowlessMatch
        );
        #[cfg(not(feature = "multiplayer"))]
        let serves = false;
        for notice in warnings {
            if self.session.services().hosted || serves || cfg!(not(thrum_play)) {
                crate::notice::say(&notice);
            }
            self.screens
                .active_mut()
                .primary_mut()
                .diagnostics
                .push(notice);
        }
    }

    /// Validate the full identity at admission. A new stay in the same chair
    /// does not inherit replies, scene changes or part of someone else's save.
    pub(in crate::game) fn retire_requests(&mut self, roster: &Roster) {
        let retired = |player| roster.get(player).is_none();
        let offers = &self.session.world().state().offers;
        let pending = &mut self.screens.active_mut().primary_mut().submission;
        pending
            .replies
            .get_mut()
            .retain(|reply| !retired(reply.player) && offers.accepts(reply));
        pending
            .requested_scene
            .get_mut()
            .take_if(|intent| intent.from.is_some_and(retired));
        if self.session.saves_mut().retire(retired) {
            self.session.controls_mut().inputs.cancel_restore = true;
        }
    }

    /// Retire the entire departed identity, even when the seat has been
    /// taken again. A current sender waiting for a fresh sample keeps order.
    pub(in crate::game) fn ready_command(
        outbox: &mut VecDeque<Message>,
        roster: &Roster,
        input: &TickInputs,
    ) -> Option<Message> {
        outbox.retain(|message| roster.get(message.player()).is_some());
        outbox
            .front()
            .filter(|message| input.frames[message.player().seat()].fresh())
            .cloned()
    }

    fn admit_controls(&mut self) -> Option<Message> {
        let roster = self.input_roster();
        *self.session.controls_mut().inputs.frames =
            self.session.controls_mut().sampler.frames(&roster);
        self.screens.get()?;
        self.retire_requests(&roster);
        let screen_command = Self::ready_command(
            self.screens
                .active_mut()
                .primary_mut()
                .submission
                .outbox
                .get_mut(),
            &roster,
            &self.session.controls().inputs,
        );
        self.session
            .controls_mut()
            .inputs
            .commands
            .extend(screen_command.iter().cloned());
        self.session.controls_mut().inputs.replies.clone_from(
            self.screens
                .active_mut()
                .primary_mut()
                .submission
                .replies
                .get_mut(),
        );
        #[cfg(feature = "dev")]
        self.session.controls_mut().stage_turn_replies(&roster);
        #[cfg(feature = "multiplayer")]
        self.admit_solo_lobby_setup();
        self.admit_save_input();
        screen_command
    }

    /// Advance once and distinguish a refused tick from an output failure
    /// that happened after the tick was already committed.
    ///
    /// # Errors
    /// The input, rule or transition was refused before commit.
    ///
    /// ```
    /// let mut game = thrum::Game::new("Clock").scene(|_: &mut thrum::Scene| {}).test()?;
    /// let report = game.step_report()?;
    /// assert_eq!(report.committed, 1);
    /// assert!(report.output_warnings.is_empty());
    /// # Ok::<(), thrum::Error>(())
    /// ```
    pub fn step_report(&mut self) -> Result<StepReport> {
        let admission = self.admit_tick()?;
        #[cfg(feature = "dev")]
        let _listens = self.tools.link().map(|link| link.seen.listen());
        let stepped = self.session.step(admission.policy);
        self.settle_tick(admission, stepped)
    }

    pub(in crate::game) fn admit_tick(&mut self) -> Result<Admission> {
        self.session.require_live_input("live step")?;
        if self.session.controls().inputs.pause.len() > TickInputs::MAX_PAUSES {
            self.session.controls_mut().inputs.pause.clear();
            return Err(Error::invalid(
                "pause",
                "at most 64 requests fit in one tick",
            ));
        }
        // The picture may have asked too, since the last tick.
        #[cfg(not(thrum_flat))]
        if let Some(fault) = self.session.world().state().environment.level3d.fault() {
            return Err(fault);
        }
        #[cfg(all(feature = "dev", thrum_play))]
        if self.screens.get().is_some() {
            self.finish_unseen_tick()?;
        }
        let admitted = self.sample_tick();
        #[cfg(feature = "dev")]
        if admitted.is_err() {
            self.session.controls_mut().end_turn_attempt();
        }
        admitted
    }

    fn sample_tick(&mut self) -> Result<Admission> {
        #[cfg(all(feature = "dev", thrum_play))]
        let tool_stepped = self.session.controls().inputs.time_step;
        self.session.controls_mut().stage_commands();
        #[cfg(feature = "dev")]
        let carried = self.admit_carried()?;
        #[cfg(feature = "dev")]
        let samples_dev_actions = self.session.controls().inputs.time_step
            || !self
                .session
                .world()
                .state()
                .paused_after(&self.session.controls().inputs.pause);
        let played = self
            .screens
            .get()
            .is_some_and(|view| view.primary().input.anybody_played());
        let poll = played
            && !self
                .session
                .world()
                .state()
                .paused_after(&self.session.controls().inputs.pause);
        #[cfg(feature = "dev")]
        let poll = !carried && (poll || (played && self.session.controls().inputs.time_step));
        #[cfg(not(feature = "dev"))]
        if poll {
            self.poll_devices();
        }
        #[cfg(feature = "dev")]
        if self.screens.get().is_some() {
            self.sample_dev_actions(poll)?;
        }
        let screen_command = self.admit_controls();
        let recording = self.session.record().recording.is_some();
        let recorded_attempt = if recording {
            Some(recording::Input::capture(&self.session.controls().inputs)?)
        } else {
            None
        };
        if let Some(input) = &recorded_attempt {
            self.write_admission(Some(input));
        }
        Ok(Admission {
            policy: CommitPolicy {
                checkpoints: true,
                digest: recording,
            },
            recorded: recorded_attempt,
            poll,
            screen_command,
            replies: self
                .screens
                .get()
                .map_or(0, |view| view.primary().submission.replies.borrow().len()),
            #[cfg(feature = "dev")]
            samples_dev_actions,
            #[cfg(all(feature = "dev", thrum_play))]
            tool_stepped,
        })
    }

    pub(in crate::game) fn settle_tick(
        &mut self,
        admission: Admission,
        mut stepped: Result<thrum_core::sim::RuntimeEndpoint>,
    ) -> Result<StepReport> {
        let Admission {
            policy,
            mut recorded,
            poll,
            screen_command,
            replies,
            #[cfg(feature = "dev")]
            samples_dev_actions,
            #[cfg(all(feature = "dev", thrum_play))]
            tool_stepped,
        } = admission;
        if stepped.is_err()
            && let Some(piece) = self.session.controls_mut().inputs.restore.take()
        {
            if let Err(error) = stepped {
                self.session
                    .saves_mut()
                    .storage
                    .fail(&piece.slot, error.to_string());
            }
            self.session.saves_mut().cancel();
            self.session.controls_mut().inputs.scene = None;
            self.session.controls_mut().inputs.cancel_restore = true;
            if policy.digest {
                let retry = recording::Input::capture(&self.session.controls().inputs)?;
                self.write_admission(Some(&retry));
                recorded = Some(retry);
            }
            stepped = self.session.step(policy);
        }
        self.session.controls_mut().inputs.cancel_restore = false;
        self.session.controls_mut().inputs.restore = None;
        // History has its own copy when a request commits. Do not retry a refusal.
        self.session.controls_mut().inputs.scene = None;
        self.session.controls_mut().inputs.settings.clear();
        #[cfg(feature = "dev")]
        {
            self.session.controls_mut().inputs.edit = None;
            self.session.controls_mut().inputs.recorded_edit = None;
            self.session.controls_mut().inputs.time_step = false;
        }
        if stepped.is_err() && recorded.is_some() {
            self.write_admission(None);
        }
        #[cfg(feature = "dev")]
        self.finish_carried_settings(stepped.as_ref().err());
        #[cfg(feature = "dev")]
        self.session.controls_mut().end_turn_attempt();
        let endpoint = stepped?;
        debug_assert_eq!(self.session.outputs().pending(), 1);
        let mut committed = self.session.outputs().take();
        debug_assert_eq!(endpoint, committed.endpoint);
        self.session.record_mut().displaced.clear();
        #[cfg(feature = "dev")]
        if self.screens.get().is_some() {
            self.worked();
        }
        #[cfg(feature = "dev")]
        if self.screens.get().is_some() && samples_dev_actions {
            self.count_dev_action_tick();
            #[cfg(thrum_play)]
            if let Some(link) = self.tools.link_mut()
                && (link.has_no_display()
                    || self.screens.active().primary().tool_hold.is_some() && tool_stepped)
            {
                link.pending_screen_dt =
                    crate::Num::ratio(1, u64::from(self.definition.program().rate())).float();
            }
        }
        self.session.controls_mut().inputs.commands.clear();
        self.session.controls_mut().clear_commands();
        if screen_command.is_some() {
            self.screens
                .active_mut()
                .primary_mut()
                .submission
                .outbox
                .get_mut()
                .pop_front();
        }
        if let Some(view) = self.screens.get_mut() {
            view.primary_mut()
                .submission
                .replies
                .get_mut()
                .drain(..replies);
        }
        self.session.controls_mut().inputs.replies.clear();
        self.collect_step_events(&mut committed);
        self.session.controls_mut().inputs.roster.clear();
        self.session.controls_mut().inputs.pause.clear();
        self.session.controls_mut().inputs.scene = None;
        self.session.controls_mut().sampler.finish();
        if self.screens.get().is_some() {
            self.settle_seats();
            self.sync_input_state();
        }
        if poll {
            self.screens.active_mut().primary_mut().input.finish_tick();
        }
        #[cfg(feature = "dev")]
        {
            self.follow_carried(committed.digest);
            self.publish_dev_tick();
        }
        self.settle_saves(&committed.save_requests);
        if let Some(input) = recorded {
            // A tool goes back to any tick by it, and every ten seconds it holds the whole world.
            let name = || "the recording that only a tool has".into();
            self.screens
                .active()
                .primary()
                .notes
                .clone()
                .time(Work::Load, name, || {
                    self.record_known(input, committed.digest);
                });
        }
        self.session.outputs().recycle(committed);
        // Hearing this tick can draw a picture. Take this commit's warnings
        // before that picture polls file writes and reports its own notices.
        let mut output_warnings = self.session.take_output_warnings();
        #[cfg(feature = "sound")]
        if self.screens.get().is_some()
            && let Err(error) = self.hear_tick()
        {
            output_warnings.push(error.to_string());
        }
        output_warnings.extend(self.session.take_output_warnings());
        self.show_notices(output_warnings.iter().cloned());
        Ok(StepReport {
            committed: endpoint.tick(),
            output_warnings,
        })
    }
}
