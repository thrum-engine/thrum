//! Admit a recorded turn against the current rules and the current player's devices.
use crate::{
    Error, Game, Players, Result, TestGame,
    game::{
        recording::{
            Committed, Recording, Terms,
            carried::{Carried, Setting, Turn},
            unchecked,
        },
        reload::ReloadHandoff,
    },
    input::frame::carry::Carry,
};
use serde_json::{Value, json};
impl Game {
    /// Start this game in the world of a recorded turn, with the turn's inputs still to be played.
    /// The world waits for a tool, which steps it.
    #[cfg_attr(
        not(any(test, all(thrum_play, target_os = "macos"))),
        expect(
            dead_code,
            reason = "a tool starts such a game on the Mac, with no window"
        )
    )]
    pub(in crate::game) fn carry(self, Recording(run): Recording) -> Result<TestGame> {
        let same_rules = self.__rules_digest().ok_or_else(unchecked)? == run.rules;
        let recorded = run.initial_tick();
        let root = run.image.as_ref().and_then(|image| image.input.clone());
        let (mut game, world) = match (run.start, run.image) {
            (None, Some(image)) if !same_rules => {
                let handoff = ReloadHandoff::of_turn(image, run.restart);
                let (mut game, outcome) = self.start_for_reload(handoff)?;
                let why = outcome.diagnostic.unwrap_or_default();
                let stepped = run.ticks.first().is_some_and(|tick| tick.input.time_step);
                if !outcome.kept_world && stepped {
                    // The turn's world stood paused and was stepped, and a scene begins unpaused.
                    // It would take a tick of its own to pause once the turn has ended.
                    game.pause();
                    game.step()?;
                }
                (game, (!outcome.kept_world).then_some(why))
            }
            (start, image) => (
                self.recording_root(start, image, same_rules, run.initial_digest)?,
                None,
            ),
        };
        game.screens.active_mut().primary_mut().tool_hold = run.tool_hold;
        let current = game.definition.program().input.frame_layout();
        let actions = if run.actions.is_empty() {
            &current
        } else {
            &run.actions
        };
        let carry = Carry::between(actions, &current)
            .ok_or_else(|| Error::invalid("recording", "its actions do not fit an input frame"))?;
        let settings = game
            .settings_moved()?
            .into_iter()
            .map(|(key, [turn, rules])| {
                let anew = run
                    .moved
                    .as_ref()
                    .is_some_and(|moved| !moved.contains(&key));
                Setting {
                    key,
                    turn,
                    rules,
                    anew,
                }
            });
        let settings: Vec<_> = settings.collect();
        game.session.record_mut().carried = Some(Carried::new(Turn {
            started: game.session.world().tick(),
            entries: run.ticks,
            recorded,
            same_rules,
            world,
            carry,
            root,
            names_actions: same_rules || !run.actions.is_empty(),
            settings,
        }));
        game.start_settings_anew()?;
        Ok(game)
    }
}

impl TestGame {
    /// Whether a recorded turn still has inputs for the next tick.
    pub(in crate::game) fn is_carrying(&self) -> bool {
        self.session
            .record()
            .carried
            .as_ref()
            .is_some_and(|carried| carried.at(self.session.world().tick()).is_some())
    }

    /// Whether the world stands before a tick of a recorded turn, or at its end, until a tool steps
    /// it. It takes no tick to stand there, not even one to pause in.
    pub(in crate::game) fn carry_waits(&self) -> bool {
        let tick = self.session.world().tick();
        self.session
            .record()
            .carried
            .as_ref()
            .is_some_and(|carried| {
                carried.held() && (carried.at(tick).is_some() || carried.end() == tick)
            })
    }

    /// Whether the tick just made was made before, by the same input and with the same world.
    pub(in crate::game) fn went_as_it_did(&self) -> bool {
        let before = self.session.world().tick().checked_sub(1);
        before.is_some_and(|before| self.goes_over(before))
    }

    /// Whether what this game made of its last tick is known already, and what comes next too.
    pub(in crate::game) fn stands_in_the_past(&self) -> bool {
        self.goes_over(self.session.world().tick())
    }

    /// Whether the input after `tick` is one that was played already, under these rules.
    fn goes_over(&self, tick: u64) -> bool {
        self.session
            .record()
            .carried
            .as_ref()
            .is_some_and(|carried| {
                carried.same_rules() && !carried.strayed() && carried.at(tick).is_some()
            })
    }

    /// Whether the world stands at the end of a recorded turn, with nothing more to play.
    pub(in crate::game) fn stands_at_the_end(&self) -> bool {
        self.carry_waits() && !self.is_carrying()
    }

    /// Stand here until a tool says otherwise, before inputs that were played already.
    #[cfg(any(test, not(target_os = "ios")))]
    pub(in crate::game) fn stand_before(&mut self, entries: Vec<Committed>) -> Result {
        let layout = self.definition.program().input.frame_layout();
        let carry = Carry::between(&layout, &layout)
            .ok_or_else(|| Error::invalid("recording", "its actions do not fit an input frame"))?;
        let root = Some(crate::input::frame::carry::Part::of(
            &self.session.world().state().players.input,
            &self.session.world().state().players.roster,
        ));
        let tick = self.session.world().tick();
        self.session.record_mut().carried = Some(Carried::new(Turn {
            entries,
            started: tick,
            recorded: tick,
            same_rules: true,
            world: None,
            carry,
            root,
            names_actions: true,
            settings: Vec::new(),
        }));
        Ok(())
    }

    /// What this game is still to play of a turn that these same rules made.
    pub(in crate::game) fn carried_entries(&self) -> Option<Vec<Committed>> {
        let carried = self
            .session
            .record()
            .carried
            .as_ref()
            .filter(|carried| carried.same_rules())?;
        let at = carried.at(self.session.world().tick())?;
        Some(carried.remaining(at))
    }

    /// Leave out what is still to come of a recorded turn, and stand here if the turn did.
    pub(in crate::game) fn leave_turn(&mut self) {
        let tick = self.session.world().tick();
        if let Some(carried) = &mut self.session.record_mut().carried
            && let Some(at) = carried.at(tick)
        {
            carried.leave_at(at);
        }
    }

    /// Hold or let go of a recorded turn. False when there is none to play.
    pub(in crate::game) fn hold_carried(&mut self, held: bool) -> bool {
        let carrying = self.is_carrying();
        if let Some(carried) = &mut self.session.record_mut().carried {
            carried.hold(held);
        }
        carrying
    }

    pub(in crate::game) fn carried_status(&self) -> Option<Value> {
        let carried = self.session.record().carried.as_ref()?;
        Some(carried.status(self.session.world().tick()))
    }

    /// Queue the starts that were edited since the turn, for its first tick to admit.
    fn start_settings_anew(&mut self) -> Result {
        let settings = self
            .session
            .record()
            .carried
            .iter()
            .flat_map(Carried::settings);
        let anew = settings.filter(|setting| setting.anew);
        let anew: Vec<_> = anew
            .map(|setting| (setting.key.clone(), setting.rules.clone()))
            .collect();
        for (key, value) in anew {
            self.panel_edit(&key, &value)?;
        }
        Ok(())
    }

    /// Commit what a tool changed. A recorded turn that waits has no tick to spare for it, so there
    /// it comes with the turn's next one. Says whether it waits.
    pub(in crate::game) fn commit_change(&mut self) -> Result<Value> {
        if self.carry_waits() {
            return Ok(json!({"waits_for_the_next_tick": true}));
        }
        self.step()?;
        Ok(Value::Null)
    }

    /// Add the recorded turn's next inputs to what the coming tick admits. Its hands stand in for
    /// the devices of this machine, and a tool's own actions come on top.
    pub(in crate::game) fn admit_carried(&mut self) -> Result<bool> {
        // Resolve against this tick's world, before moving the recording
        // cursor. A refusal consumes only the bad edit. The turn can retry.
        if let Some(edit) = self
            .session
            .record_mut()
            .carried
            .as_mut()
            .and_then(Carried::next_edit)
        {
            self.session.controls_mut().inputs.edit = Some(self.prepare_recorded_edit(&edit)?);
            if self.session.record().recording.is_some() {
                self.session.controls_mut().inputs.recorded_edit = Some(edit);
            }
        }
        let tick = self.session.world().tick();
        let Some(mut carried) = self.session.record_mut().carried.take() else {
            return Ok(false);
        };
        let at = carried.at(tick);
        let from_the_start_again = at == Some(0) && carried.started();
        let admitted = at.map(|at| self.admit_recorded(&mut carried, at));
        self.session.record_mut().carried = Some(carried);
        if from_the_start_again {
            self.start_settings_anew()?;
        }
        admitted.transpose().map(|admitted| admitted.is_some())
    }

    fn admit_recorded(&mut self, carried: &mut Carried, at: usize) -> Result {
        let tick = self.session.world().tick() + 1;
        let (sample, edit) = carried.sample(at, tick, &self.session.world().state().players.input);
        let mut left = Vec::new();
        let input = sample.decode_on(self, Terms(Some(&mut left)))?;
        carried.leave(tick, left);

        // A new rule may have let go of the pause that the turn was stepped under.
        self.session.controls_mut().inputs.time_step =
            input.time_step && self.session.world().state().paused();
        self.session.controls_mut().inputs.pause.extend(input.pause);
        self.session
            .controls_mut()
            .inputs
            .roster
            .extend(input.roster);
        self.session
            .controls_mut()
            .inputs
            .settings
            .extend(input.settings);
        self.session.controls_mut().inputs.cancel_restore |= input.cancel_restore;
        #[cfg(feature = "multiplayer")]
        {
            self.session.controls_mut().inputs.lobby_continue |= input.lobby_continue;
        }
        if input.restore.is_some() {
            self.session.controls_mut().inputs.restore = input.restore;
        }
        let asked = self
            .screens
            .active_mut()
            .primary_mut()
            .submission
            .requested_scene
            .get_mut();
        if asked.is_none() {
            *asked = input.scene.map(Into::into);
        }
        if input.edit.is_some() && self.session.controls().inputs.edit.is_none() {
            self.session.controls_mut().inputs.edit = input.edit;
            self.session.controls_mut().inputs.recorded_edit = edit;
        }
        self.session
            .controls_mut()
            .pending_commands
            .extend(input.commands);
        self.screens
            .active_mut()
            .primary_mut()
            .submission
            .replies
            .get_mut()
            .extend(input.replies);
        let roster = self.input_roster();
        for player in Players(&roster).iter() {
            self.session
                .controls_mut()
                .sampler
                .stand_in(player, &input.frames[player.seat()]);
        }
        Ok(())
    }

    /// Note where the world that a recorded input made is not the one that was recorded.
    pub(in crate::game) fn follow_carried(&mut self, known: Option<u64>) {
        let tick = self.session.world().tick();
        let at = |carried: &Carried| tick.checked_sub(1).and_then(|tick| carried.at(tick));
        let Some(at) = self.session.record().carried.as_ref().and_then(at) else {
            return;
        };
        let digest = known.unwrap_or_else(|| self.digest());
        if let Some(carried) = &mut self.session.record_mut().carried {
            // The screen shows the player's own pause, and not that of a tool that stepped the turn.
            self.screens.active_mut().primary_mut().tool_hold = carried.observe(at, tick, digest);
        }
    }
}
