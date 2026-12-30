//! Roster loans and submission belong to the rule invocation.
use crate::execution::params::{Param, ParameterList, ReadContext, ReadOnly};
use crate::{
    Players, PlayersMut,
    player::{Roster, RosterWrites},
};

// SAFETY: This adapter only copies the roster into its own invocation scratch.
#[expect(unsafe_code, reason = "trusted SDK roster adapter")]
unsafe impl Param for Players<'_> {
    type State = Roster;
    type Item<'t> = Players<'t>;

    fn describe(_: &str, list: &mut ParameterList) {
        #[cfg(not(feature = "multiplayer"))]
        let _ = list;
        #[cfg(feature = "multiplayer")]
        list.confirmed_only("Players");
    }

    fn read(state: &mut Self::State, context: &ReadContext<'_>) -> crate::Result {
        state.clone_from(&context.candidate.state.players.roster);
        Ok(())
    }

    fn item<'t>(state: &'t mut Self::State, _: &ReadContext<'_>) -> Players<'t> {
        Players(state)
    }
}

impl ReadOnly for Players<'_> {}

// SAFETY: This writer only lends its own commands and roster scratch.
#[expect(unsafe_code, reason = "trusted SDK roster writer")]
unsafe impl Param for PlayersMut<'_> {
    type State = RosterWrites;
    type Item<'t> = PlayersMut<'t>;

    fn describe(name: &str, list: &mut ParameterList) {
        list.writer::<RosterWrites>(name);
    }

    fn read(state: &mut Self::State, context: &ReadContext<'_>) -> crate::Result {
        state.prepare(
            &context.candidate.state.players.roster,
            context.candidate.reserved_seats,
            context.candidate.seat_limit,
            context.entities,
        );
        Ok(())
    }

    fn item<'t>(state: &'t mut Self::State, _: &ReadContext<'_>) -> PlayersMut<'t> {
        state.writer()
    }

    fn journal(
        state: &mut Self::State,
        _: &mut crate::execution::params::Context<'_, '_>,
    ) -> crate::Result {
        state.end_loan();
        Ok(())
    }

    fn write(
        state: &mut Self::State,
        context: &mut crate::execution::params::Context<'_, '_>,
    ) -> crate::Result {
        state.commit_to(&mut context.candidate.player_edits);
        Ok(())
    }
}
