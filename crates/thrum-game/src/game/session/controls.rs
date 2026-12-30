//! Keep live requests until commit. A recorded turn belongs to one attempt.
use crate::{
    Command, Delivery, Player,
    game::input::Sampler,
    input::command::{CommandReaders, Message},
    run::input::TickInputs,
};

#[cfg(feature = "dev")]
struct TurnRequests {
    pauses: std::ops::Range<usize>,
    roster: std::ops::Range<usize>,
    commands: Vec<Message>,
    replies: Vec<crate::input::offer::Reply>,
}

/// Events and controls staged for the next admission.
pub(in crate::game) struct InputQueue {
    #[cfg(feature = "dev")]
    turn: Option<TurnRequests>,
    pending_commands: Vec<Message>,
    /// The player who turned on the game's switch while a tool held time.
    held_switch: Option<Player>,
    pub(in crate::game) inputs: TickInputs,
    pub(in crate::game) sampler: Sampler,
    pub(in crate::game) input_scene: Option<u64>,
    /// The pads a test or a tool plugged in, beside those of the machine.
    pub(in crate::game) pretended: Vec<(crate::PadId, crate::input::pad::PadReading)>,
    pub(in crate::game) pads_made: u64,
}

impl InputQueue {
    pub(super) fn new(sampler: Sampler) -> Self {
        Self {
            #[cfg(feature = "dev")]
            turn: None,
            pending_commands: Vec::new(),
            held_switch: None,
            inputs: TickInputs::default(),
            sampler,
            input_scene: None,
            pretended: Vec::new(),
            pads_made: 0,
        }
    }

    /// Leave devices and the sampler connected. A restored branch inherits
    /// neither a partly admitted turn nor anything waiting for its next tick.
    pub(super) fn discard_staged(&mut self) {
        let Self {
            #[cfg(feature = "dev")]
            turn,
            pending_commands,
            held_switch,
            inputs,
            sampler: _,
            input_scene: _,
            pretended: _,
            pads_made: _,
        } = self;
        #[cfg(feature = "dev")]
        {
            *turn = None;
        }
        pending_commands.clear();
        *held_switch = None;
        inputs.discard_staged();
    }

    pub(super) fn queue_command(
        &mut self,
        readers: &CommandReaders,
        sender: Player,
        command: impl Command,
        reserved: usize,
    ) -> Delivery {
        const LIMIT: usize = 8;
        if self.pending_commands.len()
            >= LIMIT.min(TickInputs::MAX_COMMANDS.saturating_sub(reserved))
        {
            return Delivery::Closed;
        }
        let Some(message) = readers.message(sender, command) else {
            return Delivery::Closed;
        };
        self.pending_commands.push(message);
        Delivery::Queued
    }

    pub(in crate::game) fn switch_while_held(&mut self, player: Option<Player>) {
        self.held_switch = player;
    }

    /// The switch holding the clock can belong to a different player.
    /// After the tool decides whether to step, release and reclaim that
    /// switch in one tick. Replay needs only the two ordinary requests.
    pub(in crate::game) fn admit_held_switch(&mut self, current: Option<Player>) -> crate::Result {
        use crate::input::orders::{PauseAsk, PauseRequest};
        if let Some(player) = self.held_switch
            && current != Some(player)
        {
            self.check_pause_limit(2)?;
            let switch = |on| PauseRequest {
                player,
                ask: PauseAsk::Switch(on),
            };
            self.inputs.pause.splice(..0, [switch(false), switch(true)]);
        }
        self.held_switch = None;
        Ok(())
    }

    /// A rejected batch of local pause requests cannot fit on a retry either.
    /// Drop only that batch. The recorded turn still belongs to this tick.
    pub(in crate::game) fn check_pause_limit(&mut self, recorded: usize) -> crate::Result {
        if self.inputs.pause.len().saturating_add(recorded) > TickInputs::MAX_PAUSES {
            self.inputs.pause.clear();
            return Err(crate::Error::invalid(
                "pause",
                format!(
                    "at most {} requests fit in one tick",
                    TickInputs::MAX_PAUSES
                ),
            ));
        }
        Ok(())
    }

    /// Test and screen commands use the same incoming roster. Filter only
    /// this attempt, before adding the turn's already recorded commands.
    pub(in crate::game) fn stage_commands(&mut self, roster: &crate::player::Roster) {
        self.inputs.commands.clear();
        self.inputs.commands.extend(
            self.pending_commands
                .iter()
                .filter(|message| roster.get(message.player()).is_some())
                .cloned(),
        );
        #[cfg(feature = "dev")]
        if let Some(turn) = &mut self.turn {
            self.inputs.commands.append(&mut turn.commands);
        }
    }

    /// A screen command may wait in the outbox until a turn has room.
    pub(in crate::game) fn add_screen_command(&mut self, command: Message) -> bool {
        if self.inputs.commands.len() >= TickInputs::MAX_COMMANDS {
            return false;
        }
        self.inputs.commands.push(command);
        true
    }

    /// The roster and pause switch must see the combination during sampling.
    /// Keep the recorded part separate from requests the player can retry.
    #[cfg(feature = "dev")]
    pub(in crate::game) fn add_turn(&mut self, input: &mut TickInputs) -> crate::Result {
        debug_assert!(self.turn.is_none());
        self.check_pause_limit(input.pause.len())?;
        let pauses = self.inputs.pause.len();
        let roster = self.inputs.roster.len();
        self.inputs.pause.append(&mut input.pause);
        self.inputs.roster.append(&mut input.roster);
        self.turn = Some(TurnRequests {
            pauses: pauses..self.inputs.pause.len(),
            roster: roster..self.inputs.roster.len(),
            commands: std::mem::take(&mut input.commands),
            replies: std::mem::take(&mut input.replies),
        });
        Ok(())
    }

    /// Retire recorded replies by the same full player identity as live replies.
    #[cfg(feature = "dev")]
    pub(in crate::game) fn stage_turn_replies(&mut self, roster: &crate::player::Roster) {
        if let Some(turn) = &mut self.turn {
            self.inputs.replies.extend(
                turn.replies
                    .drain(..)
                    .filter(|reply| roster.get(reply.player).is_some()),
            );
        }
    }

    /// A refusal can occur while sampling or after dispatch. In either case,
    /// keep the live requests on both sides of the recorded ones.
    #[cfg(feature = "dev")]
    pub(in crate::game) fn end_turn_attempt(&mut self) {
        if let Some(turn) = self.turn.take() {
            self.inputs.pause.drain(turn.pauses);
            self.inputs.roster.drain(turn.roster);
        }
    }

    #[cfg(feature = "multiplayer")]
    pub(in crate::game) fn next_match_command(&mut self) -> Option<Message> {
        (!self.pending_commands.is_empty()).then(|| self.pending_commands.remove(0))
    }

    #[cfg(feature = "dev")]
    pub(in crate::game) fn has_commands(&self) -> bool {
        !self.pending_commands.is_empty()
    }

    pub(in crate::game) fn clear_commands(&mut self) {
        self.pending_commands.clear();
    }
}
