//! A rule reads a snapshot of admitted controls or prepares writes for bot seats.
//! Only the parameter adapter borrows the candidate to transfer those values.

use crate::{
    Actions, Asked, Command, Commands, Data, Error, Offers, Player, Players, Result,
    execution::params::{Context, Param, ParameterList, ReadContext, ReadOnly},
    input::{
        command::{CommandRead, CommandReader},
        frame,
        offer::{OfferBook, OfferRead, OfferScratch},
    },
    player::{Roster, SEAT_COUNT},
    rule::access::Parameter,
};

/// The action map each player supplied for the current tick.
///
/// ```
/// use thrum::{Actions, Button, Inputs, Player};
/// #[derive(Actions)] struct Controls { #[bind(Key::Space)] jump: Button }
/// fn rule(input: Inputs<'_, Controls>) -> bool { input.of(Player::FIRST).jump.held }
/// ```
pub struct Inputs<'a, A: Actions> {
    roster: &'a Roster,
    values: &'a [A; SEAT_COUNT],
    idle: &'a A,
    #[cfg(feature = "dev")]
    read: Option<&'a std::sync::atomic::AtomicU16>,
}

impl<A: Actions> Inputs<'_, A> {
    /// Read this player's action fields. A player who has left reads as idle.
    ///
    /// ```
    /// use thrum::{Actions, Button, Inputs, Player};
    /// #[derive(Actions)] struct Controls { #[bind(Key::Space)] jump: Button }
    /// fn held(input: Inputs<'_, Controls>) -> bool { input.of(Player::FIRST).jump.held }
    /// ```
    pub fn of(&self, player: Player) -> &A {
        if self.roster.get(player).is_some() {
            #[cfg(feature = "dev")]
            if let Some(read) = self.read {
                read.fetch_or(1 << player.seat(), std::sync::atomic::Ordering::Relaxed);
            }
            &self.values[player.seat()]
        } else {
            self.idle
        }
    }

    /// Read the action maps in seat order.
    ///
    /// ```
    /// use thrum::{Actions, Button, Inputs, Player};
    /// #[derive(Actions)] struct Controls { #[bind(Key::Space)] jump: Button }
    /// fn occupied(input: Inputs<'_, Controls>) -> usize { input.iter().count() }
    /// ```
    pub fn iter(&self) -> impl Iterator<Item = (Player, &A)> {
        Players(self.roster)
            .iter()
            .map(|player| (player, self.of(player)))
    }

    /// Check whether any current player satisfies this input predicate.
    ///
    /// ```
    /// use thrum::{Actions, Button, Inputs, Player};
    /// #[derive(Actions)] struct Controls { #[bind(Key::Space)] jump: Button }
    /// fn jump(input: Inputs<'_, Controls>) -> bool { input.any(|map| map.jump.pressed) }
    /// ```
    pub fn any(&self, mut matches: impl FnMut(&A) -> bool) -> bool {
        self.iter().any(|(_, actions)| matches(actions))
    }
}

/// Scratch for the SDK's read-only input adapter.
#[doc(hidden)]
///
/// ```
/// use thrum::{Actions, Button, Inputs, Player};
/// #[derive(Actions)] struct Controls { #[bind(Key::Space)] jump: Button }
/// use thrum::__derive::Param;
/// let _: <Inputs<'static, Controls> as Param>::State = Default::default();
/// ```
pub struct InputRead<A> {
    #[cfg(feature = "dev")]
    read: Option<std::sync::atomic::AtomicU16>,
    values: [A; SEAT_COUNT],
    idle: A,
    roster: Roster,
}

impl<A: Default> Default for InputRead<A> {
    fn default() -> Self {
        Self {
            values: std::array::from_fn(|_| A::default()),
            idle: A::default(),
            #[cfg(feature = "dev")]
            read: None,
            roster: Roster::default(),
        }
    }
}

// SAFETY: The borrowed map comes from the adapter's own typed scratch.
#[expect(unsafe_code, reason = "trusted SDK input adapter")]
unsafe impl<A: Actions> Param for Inputs<'_, A> {
    type State = InputRead<A>;
    type Item<'t> = Inputs<'t, A>;

    fn describe(name: &str, list: &mut ParameterList) {
        list.0.0.push(Parameter::Input(
            name.to_owned(),
            frame::Map::of::<A>(),
            false,
        ));
    }

    fn read(state: &mut Self::State, context: &ReadContext<'_>) -> Result {
        #[cfg(feature = "dev")]
        {
            state.read = context
                .candidate
                .trace
                .as_ref()
                .filter(|_| !context.candidate.state.paused())
                .map(|_| std::sync::atomic::AtomicU16::new(0));
        }
        state
            .roster
            .clone_from(&context.candidate.state.players.roster);
        // Nobody reads a seat past the last that is taken.
        let seated = state.roster.seated();
        for (seat, value) in state.values[..seated].iter_mut().enumerate() {
            if context.candidate.state.paused() {
                value.clone_from(&state.idle);
            } else if let Some(input) = context.candidate.state.players.input.read::<A>(seat) {
                value.clone_from(input);
                if input.changed_by_a_press() {
                    context.candidate.hear_a_hand();
                }
            }
        }
        Ok(())
    }

    fn item<'t>(state: &'t mut Self::State, _: &ReadContext<'_>) -> Inputs<'t, A> {
        Inputs {
            roster: &state.roster,
            values: &state.values,
            idle: &state.idle,
            #[cfg(feature = "dev")]
            read: state.read.as_ref(),
        }
    }

    #[cfg(feature = "dev")]
    fn write(state: &mut Self::State, context: &mut Context<'_, '_>) -> Result {
        if let (Some(read), Some(trace)) = (state.read.take(), &mut context.candidate.trace) {
            for seat in 0..SEAT_COUNT {
                if read.load(std::sync::atomic::Ordering::Relaxed) & (1 << seat) != 0 {
                    trace.read(crate::names::registered::<A>(), seat);
                }
            }
        }
        Ok(())
    }
}

impl<A: Actions> ReadOnly for Inputs<'_, A> {}

/// Set the action map of a player controlled by a rule.
///
/// ```
/// use thrum::{Actions, Button, Inputs, Player};
/// #[derive(Actions)] struct Controls { #[bind(Key::Space)] jump: Button }
/// fn rule(input: thrum::BotInputs<'_, Controls>, p: Player) -> bool { input.is_bot(p) }
/// ```
pub struct BotInputs<'a, A: Actions>(&'a mut BotInputWrites<A>);

impl<A: Actions> BotInputs<'_, A> {
    /// Whether a rule is responsible for supplying this player's input.
    ///
    /// ```
    /// use thrum::{Actions, Button, Inputs, Player};
    /// #[derive(Actions)] struct Controls { #[bind(Key::Space)] jump: Button }
    /// fn driven(input: thrum::BotInputs<'_, Controls>, p: Player) -> bool { input.is_bot(p) }
    /// ```
    pub fn is_bot(&self, player: Player) -> bool {
        self.0.away.is_bot(Players(&self.0.roster).status(player))
    }

    /// Supply a bot's action map for this tick.
    ///
    /// ```
    /// use thrum::{Actions, Button, Inputs, Player};
    /// #[derive(Actions)] struct Controls { #[bind(Key::Space)] jump: Button }
    /// fn jump(mut input: thrum::BotInputs<'_, Controls>, p: Player) {
    ///     input.set(p, Controls { jump: Button::held(true) });
    /// }
    /// ```
    pub fn set(&mut self, player: Player, input: A) {
        if self.is_bot(player) {
            self.0.values[player.seat()] = Some((player, input));
        }
    }
}

/// Scratch for the SDK's bot input adapter.
#[doc(hidden)]
///
/// ```
/// use thrum::{Actions, Button, Inputs, Player};
/// #[derive(Actions)] struct Controls { #[bind(Key::Space)] jump: Button }
/// use thrum::__derive::Param;
/// let _: <thrum::BotInputs<'static, Controls> as Param>::State = Default::default();
/// ```
pub struct BotInputWrites<A> {
    roster: Roster,
    away: crate::Away,
    values: [Option<(Player, A)>; SEAT_COUNT],
}

impl<A> Default for BotInputWrites<A> {
    fn default() -> Self {
        Self {
            roster: Roster::default(),
            away: crate::Away::default(),
            values: std::array::from_fn(|_| None),
        }
    }
}

// SAFETY: The adapter lends only the pending bot writes belonging to this parameter.
#[expect(unsafe_code, reason = "trusted SDK bot input adapter")]
unsafe impl<A: Actions> Param for BotInputs<'_, A> {
    type State = BotInputWrites<A>;
    type Item<'a> = BotInputs<'a, A>;

    fn describe(name: &str, list: &mut ParameterList) {
        list.0.0.push(Parameter::Input(
            name.to_owned(),
            frame::Map::of::<A>(),
            false,
        ));
        list.writer::<BotInputWrites<A>>(name);
    }

    fn read(state: &mut Self::State, context: &ReadContext<'_>) -> Result {
        state
            .roster
            .clone_from(&context.candidate.state.players.roster);
        state.away = context.candidate.state.players.away;
        state.values.fill(None);
        Ok(())
    }

    fn item<'t>(state: &'t mut Self::State, _: &ReadContext<'_>) -> BotInputs<'t, A> {
        BotInputs(state)
    }

    fn write(state: &mut Self::State, context: &mut Context<'_, '_>) -> Result {
        for (player, input) in state.values.iter_mut().filter_map(Option::take) {
            context.candidate.state.players.input.bot(player, &input);
        }
        Ok(())
    }
}

// SAFETY: Commands lend an owned copy of only this type and finish consumption at the rule boundary.
#[expect(unsafe_code, reason = "trusted SDK command adapter")]
unsafe impl<T: Command> Param for Commands<'_, T> {
    type State = CommandRead<T>;
    type Item<'a> = Commands<'a, T>;

    fn describe(name: &str, list: &mut ParameterList) {
        list.0.include_data::<T>();
        list.writer::<CommandRead<T>>(name);
        list.0.2.push(crate::data::image::ValueReader::of::<T>(
            crate::data::image::ValueKind::Command,
        ));
        list.0.1.push(CommandReader::of::<T>());
    }

    fn read(state: &mut Self::State, context: &ReadContext<'_>) -> Result {
        if state.begin(&context.candidate.state.commands) {
            context.candidate.hear_a_hand();
        }
        Ok(())
    }

    fn item<'a>(state: &'a mut Self::State, _: &ReadContext<'_>) -> Self::Item<'a> {
        state.lend()
    }

    fn write(state: &mut Self::State, context: &mut Context<'_, '_>) -> Result {
        state.finish(&mut context.candidate.state.commands);
        Ok(())
    }
}

// SAFETY: Copies the identity prepared by the deal step.
#[expect(unsafe_code, reason = "trusted SDK offer adapter")]
unsafe impl Param for Asked {
    type State = ();
    type Item<'a> = Self;
    fn describe(_: &str, list: &mut ParameterList) {
        #[cfg(not(feature = "multiplayer"))]
        let _ = list;
        #[cfg(feature = "multiplayer")]
        list.confirmed_only("Asked");
    }
    fn read((): &mut (), context: &ReadContext<'_>) -> Result {
        if context.candidate.asked.is_none() {
            return Err(Error::invalid(
                context.name,
                "Asked is only available to a function in scene.deals.",
            ));
        }
        Ok(())
    }
    fn item((): &mut (), context: &ReadContext<'_>) -> Self {
        context.candidate.asked.expect("checked deal")
    }
}

impl ReadOnly for Asked {}

// SAFETY: All offer access goes through invocation scratch and is published at the rule boundary.
#[expect(unsafe_code, reason = "trusted SDK offer adapter")]
unsafe impl<T: Data> Param for Offers<'_, T> {
    type State = OfferScratch<T>;
    type Item<'a> = Offers<'a, T>;
    fn describe(name: &str, list: &mut ParameterList) {
        list.0.include_data::<T>();
        list.writer::<OfferBook>(name);
        list.0.2.push(crate::data::image::ValueReader::of::<T>(
            crate::data::image::ValueKind::Offer,
        ));
    }
    fn read(state: &mut Self::State, context: &ReadContext<'_>) -> Result {
        let world = &context.candidate.state;
        state.begin(&OfferRead {
            epoch: world.resources.epoch(),
            book: &world.offers,
            read: context.read_answers,
            allowed: &context.candidate.deal_names,
            roster: &world.players.roster,
            away: world.players.away,
            entry: world.stage.scene_entry,
            tick: context.tick.number(),
        });
        Ok(())
    }
    fn item<'a>(state: &'a mut Self::State, _: &ReadContext<'_>) -> Self::Item<'a> {
        state.lend()
    }
    fn write(state: &mut Self::State, context: &mut Context<'_, '_>) -> Result {
        state.finish(&mut context.candidate.state.offers)
    }
}
