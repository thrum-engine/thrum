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
    replies: Vec<crate::input::offer::Reply>,
}

/// Events and controls staged for the next admission.
pub(in crate::game) struct InputQueue {
    #[cfg(feature = "dev")]
    turn: Option<TurnRequests>,
    pending_commands: Vec<Message>,
    pub(in crate::game) inputs: TickInputs,
    pub(in crate::game) sampler: Sampler,
    pub(in crate::game) input_scene: Option<u64>,
    /// The pads a test or a tool plugged in, beside those of the machine.
    pub(in crate::game) pretended: Vec<(crate::PadId, crate::__derive::PadReading)>,
    pub(in crate::game) pads_made: u64,
}

impl InputQueue {
    pub(super) fn new(sampler: Sampler) -> Self {
        Self {
            #[cfg(feature = "dev")]
            turn: None,
            pending_commands: Vec::new(),
            inputs: TickInputs::default(),
            sampler,
            input_scene: None,
            pretended: Vec::new(),
            pads_made: 0,
        }
    }

    pub(in crate::game) fn queue_command(
        &mut self,
        readers: &CommandReaders,
        command: impl Command,
    ) -> Delivery {
        const LIMIT: usize = 8;
        if self.pending_commands.len() >= LIMIT {
            return Delivery::Closed;
        }
        let Some(message) = readers.message(Player::FIRST, command) else {
            return Delivery::Closed;
        };
        self.pending_commands.push(message);
        Delivery::Queued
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

    /// Retain the player's requests until a commit. Each attempt adds the
    /// turn's recorded commands and the screen's ready command to this copy.
    pub(in crate::game) fn stage_commands(&mut self) {
        self.inputs.commands.clone_from(&self.pending_commands);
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
        self.inputs.commands.append(&mut input.commands);
        self.turn = Some(TurnRequests {
            pauses: pauses..self.inputs.pause.len(),
            roster: roster..self.inputs.roster.len(),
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
