//! Receiving, sampling and expiring the controls a tool sends to one player.
use serde_json::Value;

#[cfg(feature = "multiplayer")]
use super::Access;
use crate::__derive::BoundField as _;
use crate::{
    Error, InputContext, Player, Result, TestGame,
    dev::{self, ActionEdit, LinkedAction},
    frame::{ViewerScreen, input::ScreenInput},
};

const MAX_PENDING_ACTIONS: usize = 1024;

/// A timed hold may spend one tick only after its sample was accepted.
/// Only this module can issue one. A paused or unlinked sample gets none.
pub(in crate::game) struct SampledActions(());

/// The primary screen keeps this machine's devices, including the other players' hands.
#[derive(Clone, Copy)]
struct LocalDevices<'a> {
    first: Player,
    primary: &'a ScreenInput,
}

impl<'a> LocalDevices<'a> {
    fn new(screen: &'a ViewerScreen) -> Self {
        Self {
            first: screen.seats.seating.people()[0].player,
            primary: &screen.input,
        }
    }

    fn hands(self, player: Player) -> Option<&'a ScreenInput> {
        self.primary.hands_of(self.first, player)
    }

    fn epoch(self, player: Player, context: Option<InputContext>) -> Option<u64> {
        // A tool can also drive a player without local devices. Only that player
        // borrows the shared context. A closed context on a local pad stays closed.
        self.hands(player)
            .unwrap_or(self.primary)
            .binding_epoch(context)
    }
}

impl LinkedAction {
    fn eligible(&self, devices: LocalDevices<'_>) -> bool {
        self.epoch.is_some() && self.epoch == devices.epoch(self.player, self.context)
    }
}

impl TestGame {
    pub(super) fn queue_dev_action(&mut self, mut action: dev::SeatAction) -> Result<Value> {
        #[cfg(feature = "multiplayer")]
        if !matches!(self.session.dev_access(), Access::Solo) {
            let local_seat = self.my_player().map(Player::seat).map_err(|_| {
                Error::invalid("dev input", "this screen has no player seat in the match")
            })?;
            if action.seat != local_seat {
                return Err(Error::invalid(
                    "dev input",
                    "in a match, dev input can only steer this machine's own seat",
                ));
            }
        }
        if action.seat >= crate::player::SEAT_COUNT {
            return Err(Error::invalid("dev input", "seat is out of range"));
        }
        let player = self
            .session
            .world()
            .state()
            .players
            .roster
            .occupant(action.seat)
            .ok_or_else(|| Error::invalid("dev input", "no player in that seat"))?
            .player;
        let (name, context, edit) = self
            .session
            .controls()
            .sampler
            .validate_dev_control(player, &action)?;
        crate::names::presented(name)
            .as_ref()
            .clone_into(&mut action.map);
        action.edit = edit;
        if let Some(ticks) = action.ticks
            && (!(1..=120).contains(&ticks)
                || matches!(edit, ActionEdit::Release)
                || (matches!(edit, ActionEdit::Press) && ticks != 1))
        {
            return Err(Error::invalid(
                "dev input",
                "hold or steer for 1 to 120 ticks, press for 1, or release without a duration",
            ));
        }
        // A key that goes down during a pause is never read as play. Without a duration this edit
        // would do nothing, and a hold would block the next one until its release.
        if !(matches!(edit, ActionEdit::Release) || edit.places_look())
            && action.ticks.is_none()
            && self
                .session
                .world()
                .state()
                .paused_after(&self.session.controls().inputs.pause)
        {
            return Err(Error::invalid(
                "dev input",
                "the game is paused, so give `ticks`: how many stepped ticks a hold or steer lasts, or 1 for a press. Without `ticks`, resume the game first",
            ));
        }
        let pending = &mut self
            .tools
            .link_mut()
            .as_mut()
            .expect("attached tool")
            .pending_actions;
        if pending.len() >= MAX_PENDING_ACTIONS {
            return Err(Error::invalid(
                "dev input",
                "too many events before the next sample",
            ));
        }
        let epoch = LocalDevices::new(self.screens.active().primary()).epoch(player, context);
        pending.push(LinkedAction {
            action,
            player,
            context,
            epoch,
        });
        Ok(Value::Null)
    }

    pub(in crate::game) fn sample_dev_actions(
        &mut self,
        poll: bool,
    ) -> Result<Option<SampledActions>> {
        let Some(link) = self.tools.link_mut().as_deref_mut() else {
            if poll {
                self.poll_devices();
            }
            return Ok(None);
        };
        let (world, controls) = self.session.tool_controls();
        let devices = LocalDevices::new(self.screens.active().primary());
        let roster = &world.state().players.roster;
        link.actions.retain_mut(|hold| {
            if roster.get(hold.player).is_none() {
                return false;
            }
            // Sample idle when a context goes away, even without physical
            // device polling. Keys and axes need a release to re-arm.
            if hold.epoch.is_some() && !hold.eligible(devices) && !hold.action.edit.holds_still() {
                controls
                    .sampler
                    .neutralize_dev_control(hold, None)
                    .expect("validated dev action");
                hold.epoch = None;
            }
            true
        });
        if poll {
            if devices.primary.speaks() {
                controls
                    .sampler
                    .poll_devices(devices.first, devices.primary);
            }
            for friend in &devices.primary.friends {
                if friend.input.speaks() {
                    controls.sampler.poll_devices(friend.player, &friend.input);
                }
            }
        }
        if world.state().paused_after(&controls.inputs.pause) && !controls.inputs.time_step {
            return Ok(None);
        }
        let sampled = |player| {
            let hands = devices.hands(player);
            hands
                .filter(|hands| poll && hands.speaks())
                .map(|device| -> &dyn crate::input::device::DeviceSource { device })
        };
        for index in (0..link.actions.len()).rev() {
            if link.actions[index].action.ticks == Some(0) {
                let hold = link.actions.swap_remove(index);
                if hold.eligible(devices) || hold.action.edit.holds_still() {
                    controls
                        .sampler
                        .neutralize_dev_control(&hold, sampled(hold.player))?;
                }
            }
        }
        for hold in &mut link.actions {
            if hold.action.edit.places_look() {
                // Like the captured mouse, retain the last angle but only
                // offer it when the screen can sample this context again.
                hold.epoch = devices.epoch(hold.player, hold.context);
            }
            if hold.eligible(devices) || hold.action.edit.holds_still() {
                controls
                    .sampler
                    .dev_control(hold.player, &hold.action, None)?;
            }
        }
        for mut pending in link.pending_actions.drain(..) {
            if roster.get(pending.player).is_none() {
                continue;
            }
            let previous = link.actions.iter().position(|hold| {
                hold.player == pending.player && pending.action.same_control(&hold.action)
            });
            let eligible = pending.eligible(devices);
            if matches!(pending.action.edit, ActionEdit::Release) {
                if let Some(index) = previous {
                    let hold = link.actions.swap_remove(index);
                    if hold.eligible(devices) || hold.action.edit.holds_still() {
                        controls
                            .sampler
                            .neutralize_dev_control(&hold, sampled(hold.player))?;
                    }
                } else if eligible {
                    // A release can follow a one-sample press in the same
                    // batch without a persistent hold. Keep its edge, not its down.
                    let sampled = sampled(pending.player);
                    controls
                        .sampler
                        .dev_control(pending.player, &pending.action, sampled)?;
                }
                continue;
            }
            match pending.action.edit {
                ActionEdit::Press => {
                    let blocked =
                        previous.is_some_and(|index| !link.actions[index].eligible(devices));
                    if eligible && !blocked {
                        controls
                            .sampler
                            .dev_control(pending.player, &pending.action, None)?;
                    }
                    continue;
                }
                ActionEdit::Hold { .. } if previous.is_some() => {
                    let hold = &mut link.actions[previous.expect("existing hold")];
                    if eligible && hold.eligible(devices) && pending.action.ticks.is_some() {
                        hold.action.ticks = pending.action.ticks;
                    }
                    continue;
                }
                ActionEdit::Hold { .. } if eligible => {
                    pending.action.edit = ActionEdit::Hold { edge: true };
                    controls
                        .sampler
                        .dev_control(pending.player, &pending.action, None)?;
                    pending.action.edit = ActionEdit::Hold { edge: false };
                }
                ActionEdit::Heading { .. } | ActionEdit::Aim { .. } | ActionEdit::Zoom { .. } => {
                    if pending.epoch.is_none() {
                        continue;
                    }
                    // A turn made in context updates the device angle even
                    // if the next sample is in a different context.
                    pending.epoch = devices.epoch(pending.player, pending.context);
                    if pending.epoch.is_some() {
                        controls
                            .sampler
                            .dev_control(pending.player, &pending.action, None)?;
                    }
                    if let Some(index) = previous {
                        link.actions[index] = pending;
                    } else {
                        link.actions.push(pending);
                    }
                    continue;
                }
                ActionEdit::Steer { .. } => {
                    if let Some(index) = previous {
                        let hold = &mut link.actions[index];
                        if !hold.eligible(devices) {
                            continue;
                        }
                        if hold.action.edit == pending.action.edit {
                            if eligible && pending.action.ticks.is_some() {
                                hold.action.ticks = pending.action.ticks;
                            }
                            continue;
                        }
                        if !eligible {
                            controls
                                .sampler
                                .neutralize_dev_control(hold, sampled(hold.player))?;
                        }
                        link.actions.swap_remove(index);
                    }
                    if eligible {
                        controls
                            .sampler
                            .dev_control(pending.player, &pending.action, None)?;
                    }
                }
                ActionEdit::Hold { .. } => {}
                ActionEdit::Release => unreachable!("neutral action already handled"),
            }
            if !eligible {
                pending.epoch = None;
            }
            link.actions.push(pending);
        }
        Ok(Some(SampledActions(())))
    }

    /// Where a linked tool steered a player's look, if it did.
    pub(in crate::game) fn linked_look(
        &self,
        player: Player,
        map: &str,
        field: &str,
    ) -> Option<crate::Aim> {
        let link = self.tools.link()?;
        let devices = LocalDevices::new(self.screens.active().primary());
        let map = crate::names::presented(map);
        link.actions
            .iter()
            .filter(|hold| {
                hold.player == player && (hold.eligible(devices) || hold.action.edit.holds_still())
            })
            .find(|hold| hold.action.map == map && hold.action.field == field)
            .and_then(|hold| match hold.action.edit {
                ActionEdit::Heading { angle } => crate::Heading::of(angle).as_aim(),
                ActionEdit::Aim { aim } => Some(aim),
                _ => None,
            })
    }
}

impl SampledActions {
    pub(in crate::game) fn commit(self, game: &mut TestGame) {
        let Self(()) = self;
        if let Some(link) = game.tools.link_mut() {
            let devices = LocalDevices::new(game.screens.active().primary());
            for action in &mut link.actions {
                if action.eligible(devices)
                    && let Some(left) = &mut action.action.ticks
                {
                    *left = left.saturating_sub(1);
                }
            }
        }
    }
}
