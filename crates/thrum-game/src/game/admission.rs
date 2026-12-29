//! Admit one sample before the world sees it. Only successful commits settle
//! the queues and produce output warnings.

use super::{CommitPolicy, StepReport, TestGame, recording};
use crate::{
    Error, Result,
    input::command::Message,
    player::{AdmittedInput, Roster, TickInputs},
};
use std::collections::VecDeque;
use thrum_core::noted::Work;

/// Session-side receipt for a single call to WorldRun::advance. The admission
/// is durable before dispatch. Screen queues stay here until that result arrives.
pub(super) struct Admission {
    pub(super) policy: CommitPolicy,
    recorded: Option<recording::Input>,
    poll: bool,
    screen_command: Option<Message>,
    replies: usize,
    #[cfg(feature = "dev")]
    samples_dev_actions: bool,
    #[cfg(all(feature = "dev", thrum_play))]
    tool_stepped: bool,
}

impl super::RunSession {
    /// File writes can complete between ticks. Give their notices and the
    /// other output failures to one consumer at a time.
    fn take_output_warnings(&mut self) -> Vec<String> {
        let mut warnings = self.saves.storage.take_notices();
        warnings.append(&mut self.warnings);
        warnings
    }
}

impl TestGame {
    pub(super) fn report_notices(&mut self) {
        let warnings = self.session.take_output_warnings();
        self.show_notices(warnings);
    }

    fn show_notices(&mut self, warnings: impl IntoIterator<Item = String>) {
        #[cfg(feature = "multiplayer")]
        let serves = matches!(
            self.presentation.primary().submission.match_saves.role,
            crate::save::params::ScreenSaveRole::WindowlessMatch
        );
        #[cfg(not(feature = "multiplayer"))]
        let serves = false;
        for notice in warnings {
            if self.session.hosted || serves || cfg!(not(thrum_play)) {
                crate::notice::say(&notice);
            }
            self.presentation.primary_mut().diagnostics.push(notice);
        }
    }

    /// Validate the full identity at admission. A new stay in the same chair
    /// does not inherit replies, scene changes or part of someone else's save.
    pub(super) fn retire_requests(&mut self, roster: &Roster) {
        let retired = |player| roster.get(player).is_none();
        let pending = &mut self.presentation.primary_mut().submission;
        pending
            .replies
            .get_mut()
            .retain(|reply| !retired(reply.player));
        pending
            .requested_scene
            .get_mut()
            .take_if(|intent| intent.from.is_some_and(retired));
        if self
            .session
            .saves
            .restore
            .as_ref()
            .is_some_and(|transfer| transfer.from.is_some_and(retired))
        {
            self.session.saves.restore = None;
            self.session.inputs.cancel_restore = true;
        }
    }

    /// Retire the entire departed identity, even when the seat has been
    /// taken again. A current sender waiting for a fresh sample keeps order.
    pub(super) fn ready_command(
        outbox: &mut VecDeque<Message>,
        roster: &Roster,
        input: &TickInputs,
    ) -> Option<Message> {
        outbox.retain(|message| roster.get(message.player).is_some());
        outbox
            .front()
            .filter(|message| input.frames[message.player.seat()].fresh())
            .cloned()
    }

    fn admit_screen(&mut self) -> Option<Message> {
        let roster = self.input_roster();
        self.retire_requests(&roster);
        *self.session.inputs.frames = self.session.sampler.frames(&roster);
        let screen_command = Self::ready_command(
            self.presentation.primary_mut().submission.outbox.get_mut(),
            &roster,
            &self.session.inputs,
        );
        self.session.inputs.commands.clear();
        self.session
            .inputs
            .commands
            .extend(self.session.pending_commands.iter().cloned());
        self.session
            .inputs
            .commands
            .extend(screen_command.iter().cloned());
        self.session
            .inputs
            .replies
            .clone_from(self.presentation.primary_mut().submission.replies.get_mut());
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
        let _listens = self
            .session
            .dev_link
            .as_ref()
            .map(|link| link.seen.listen());
        let stepped = self.session.world.advance(
            AdmittedInput::check(&self.session.inputs)?,
            true,
            admission.policy,
            &mut self.session.outputs,
        );
        self.settle_tick(admission, stepped)
    }

    pub(super) fn admit_tick(&mut self) -> Result<Admission> {
        if self.session.inputs.pause.len() > TickInputs::MAX_PAUSES {
            self.session.inputs.pause.clear();
            return Err(Error::invalid(
                "pause",
                "at most 64 requests fit in one tick",
            ));
        }
        // The picture may have asked too, since the last tick.
        #[cfg(not(thrum_flat))]
        if let Some(fault) = self
            .session
            .world
            .authority
            .state
            .environment
            .level3d
            .fault()
        {
            return Err(fault);
        }
        #[cfg(all(feature = "dev", thrum_play))]
        self.finish_unseen_tick()?;
        #[cfg(all(feature = "dev", thrum_play))]
        let tool_stepped = self.session.inputs.time_step;
        #[cfg(feature = "dev")]
        let carried = self.admit_carried()?;
        #[cfg(feature = "dev")]
        let samples_dev_actions = self.session.inputs.time_step
            || !self
                .session
                .world
                .authority
                .state
                .paused_after(&self.session.inputs.pause);
        let played = self.presentation.primary().input.anybody_played();
        let poll = played
            && !self
                .session
                .world
                .authority
                .state
                .paused_after(&self.session.inputs.pause);
        #[cfg(feature = "dev")]
        let poll = !carried && (poll || (played && self.session.inputs.time_step));
        #[cfg(not(feature = "dev"))]
        if poll {
            self.poll_devices();
        }
        #[cfg(feature = "dev")]
        self.sample_dev_actions(poll)?;
        let screen_command = self.admit_screen();
        let recording = self.session.record.recording.is_some();
        let recorded_attempt = if recording {
            Some(recording::Input::capture(&self.session.inputs)?)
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
                .presentation
                .primary()
                .submission
                .replies
                .borrow()
                .len(),
            #[cfg(feature = "dev")]
            samples_dev_actions,
            #[cfg(all(feature = "dev", thrum_play))]
            tool_stepped,
        })
    }

    pub(super) fn settle_tick(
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
            && let Some(piece) = self.session.inputs.restore.take()
        {
            if let Err(error) = stepped {
                self.session
                    .saves
                    .storage
                    .fail(&piece.slot, error.to_string());
            }
            self.session.saves.restore = None;
            self.session.inputs.scene = None;
            self.session.inputs.cancel_restore = true;
            if policy.digest {
                let retry = recording::Input::capture(&self.session.inputs)?;
                self.write_admission(Some(&retry));
                recorded = Some(retry);
            }
            stepped = self.session.world.advance(
                AdmittedInput::check(&self.session.inputs)?,
                true,
                policy,
                &mut self.session.outputs,
            );
        }
        self.session.inputs.cancel_restore = false;
        self.session.inputs.restore = None;
        // History has its own copy when a request commits. Do not retry a refusal.
        self.session.inputs.scene = None;
        self.session.inputs.settings.clear();
        #[cfg(feature = "dev")]
        {
            self.session.inputs.edit = None;
            self.session.inputs.recorded_edit = None;
            self.session.inputs.time_step = false;
        }
        if stepped.is_err() && recorded.is_some() {
            self.write_admission(None);
        }
        #[cfg(feature = "dev")]
        self.finish_carried_settings(stepped.as_ref().err());
        let endpoint = stepped?;
        debug_assert_eq!(self.session.outputs.pending(), 1);
        let mut committed = self.session.outputs.take();
        debug_assert_eq!(endpoint, committed.endpoint);
        self.session.record.displaced.clear();
        #[cfg(feature = "dev")]
        self.worked();
        #[cfg(feature = "dev")]
        if samples_dev_actions {
            self.count_dev_action_tick();
            #[cfg(thrum_play)]
            if let Some(link) = &mut self.session.dev_link
                && (link.has_no_display()
                    || self.presentation.primary().tool_hold.is_some() && tool_stepped)
            {
                link.pending_screen_dt =
                    crate::Num::ratio(1, u64::from(self.definition.program.rate())).float();
            }
        }
        self.session.inputs.commands.clear();
        self.session.pending_commands.clear();
        if screen_command.is_some() {
            self.presentation
                .primary_mut()
                .submission
                .outbox
                .get_mut()
                .pop_front();
        }
        self.presentation
            .primary_mut()
            .submission
            .replies
            .get_mut()
            .drain(..replies);
        self.session.inputs.replies.clear();
        self.collect_step_events(&mut committed);
        self.session.inputs.roster.clear();
        self.session.inputs.pause.clear();
        self.session.inputs.scene = None;
        self.session.sampler.finish();
        self.settle_seats();
        self.sync_input_state();
        if poll {
            self.presentation.primary_mut().input.finish_tick();
        }
        #[cfg(feature = "dev")]
        {
            self.follow_carried();
            self.publish_dev_tick();
        }
        self.settle_saves(&committed.save_requests);
        if let Some(input) = recorded {
            // A tool goes back to any tick by it, and every ten seconds it holds the whole world.
            let name = || "the recording that only a tool has".into();
            self.presentation
                .primary()
                .notes
                .clone()
                .time(Work::Load, name, || {
                    self.record_known(input, committed.digest);
                });
        }
        self.session.outputs.recycle(committed);
        // Hearing this tick can draw a picture. Take this commit's warnings
        // before that picture polls file writes and reports its own notices.
        let mut output_warnings = self.session.take_output_warnings();
        #[cfg(feature = "sound")]
        if let Err(error) = self.hear_tick() {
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
