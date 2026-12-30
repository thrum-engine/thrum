//! What a tool holds of the controls, across a code reload that makes a new page or a new app.
//!
//! The world comes with the input that its last tick read, so a key that was down is down. Only the link knows
//! that a tool holds it, and for how many ticks more.

use super::TestGame;
use crate::dev::LinkedAction;
pub(in crate::game) use crate::game::session::held::Held;
impl TestGame {
    /// What the attached tool holds now.
    pub(in crate::game) fn held_by_the_tool(&self) -> Vec<Held> {
        // Attaching moves these to the link. A second reload
        // can arrive before a new link attaches.
        let waiting = &self.session.services().held_before;
        if !waiting.is_empty() {
            return waiting.clone();
        }
        let held = self.tools.link().into_iter().flat_map(|link| &link.actions);
        held.filter_map(|hold| Held::of(&hold.action, hold.player, hold.epoch))
            .collect()
    }

    /// Rebuild the controls once, when either a new page or the existing
    /// transport attaches. The saved world owns the remaining durations.
    pub(super) fn restore_tool_controls(&mut self, link: &mut crate::dev::Connection) {
        let waiting = std::mem::take(&mut self.session.services_mut().held_before);
        link.actions.clear();
        // A structural restart creates fresh players even if the seat numbers match.
        if self.session.record().initial_image.is_none() {
            link.pending_actions.clear();
            return;
        }
        let roster = &self.session.world().state().players.roster;
        let sampler = &self.session.controls().sampler;
        let restore = |player, mut action: crate::dev::SeatAction, epoch| {
            roster.get(player)?;
            let (name, context, edit) = sampler.validate_dev_control(player, &action).ok()?;
            crate::names::presented(name)
                .as_ref()
                .clone_into(&mut action.map);
            action.edit = edit;
            Some(LinkedAction {
                action,
                player,
                context,
                epoch,
            })
        };
        link.actions.extend(waiting.into_iter().filter_map(|held| {
            let (player, action, epoch) = held.into_action();
            restore(player, action, epoch)
        }));
        // A live link can also have edits that no sample has read yet.
        link.pending_actions = std::mem::take(&mut link.pending_actions)
            .into_iter()
            .filter_map(|edit| restore(edit.player, edit.action, edit.epoch))
            .collect();
    }
}

#[cfg(test)]
mod tests {
    use std::net::TcpListener;

    use serde_json::json;

    use crate::{TestGame, prelude::*};

    #[derive(Actions)]
    struct Walk {
        #[bind(Key::D)]
        right: Button,
        #[bind(Keys::A_D)]
        go: Axis,
    }

    #[derive(Resource, Default)]
    struct Steps(u32, u32);

    #[expect(clippy::needless_pass_by_value, reason = "rules do so too")]
    fn walk(input: Inputs<'_, Walk>, mut steps: ResMut<'_, Steps>) {
        let walk = input.of(Player::FIRST);
        steps.0 += u32::from(walk.right.held);
        steps.1 += u32::from(walk.go > Num::ZERO);
    }

    fn yard() -> Game {
        Game::new("Yard")
            .resource(Steps::default())
            .scene(|scene: &mut Scene| scene.rules(walk))
    }

    fn attach(game: &mut TestGame) -> Result<TcpListener> {
        let tool = TcpListener::bind("127.0.0.1:0").expect("a socket");
        game.__dev_connect(tool.local_addr().expect("its address"))?;
        Ok(tool)
    }

    #[cfg(thrum_play)]
    #[test]
    fn a_tool_reads_the_context_of_the_player_it_steers() -> Result {
        use std::sync::{Arc, Mutex};

        fn player_pawn() -> impl Spawn {
            (Transform2d::ORIGIN,)
        }

        let mut totals = Vec::new();
        for shopping in [0, 1] {
            let at_shop = Arc::new(Mutex::new(None));
            let shop = Arc::clone(&at_shop);
            let mut game = Game::new("A shop on one screen")
                .local_players(LocalPlayers::up_to(2))
                .resource(Steps::default())
                .scene(move |scene: &mut Scene| {
                    scene.players().spawn(player_pawn);
                    scene.split(Split::per_player());
                    scene.rules(
                        |players: Players<'_>,
                         input: Inputs<'_, Walk>,
                         mut steps: ResMut<'_, Steps>| {
                            if let Some(second) = players.iter().nth(1) {
                                let walk = input.of(second);
                                steps.0 += u32::from(walk.right.held);
                                steps.1 += u32::from(walk.go > Num::ZERO);
                            }
                        },
                    );
                    let shop = Arc::clone(&shop);
                    scene.each_frame(move |me: Me, mut context: Screen<'_, InputContext>| {
                        if *shop.lock().unwrap() == Some(me.player()) {
                            *context = InputContext::new("shop");
                        }
                    });
                })
                .test()?;
            game.screen().key(Key::D, true);
            game.step()?;
            game.screen().advance(seconds(0.016))?;
            let pad = game.plug_in_pad();
            for button in [Pad::START, Pad::SOUTH] {
                game.pad(pad).press(button);
                game.step()?;
                game.screen().advance(seconds(0.016))?;
            }
            let players: Vec<_> = game.players().iter().collect();
            assert_eq!(players.len(), 2);
            *at_shop.lock().unwrap() = Some(players[shopping]);
            game.screen().advance(seconds(0.016))?;
            let screen = &game.screens.active().primary().input;
            for (index, &player) in players.iter().enumerate() {
                let input = screen.hands_of(players[0], player).expect("a local player");
                assert_eq!(
                    input.binding_epoch(Some(InputContext::PLAY)).is_none(),
                    index == shopping
                );
            }
            let _tool = attach(&mut game)?;
            for (field, edit) in [
                ("right", json!({"kind": "hold"})),
                ("go", json!({"kind": "steer", "x": 1})),
            ] {
                let edit =
                    json!({"seat": 1, "map": "Walk", "field": field, "edit": edit, "ticks": 2});
                game.queue_dev_action(serde_json::from_value(edit).expect("an edit"))?;
            }
            game.step_ticks(4)?;
            let steps = game.resource::<Steps>()?;
            totals.push((steps.0, steps.1));
        }
        assert_eq!(totals, [(2, 2), (0, 0)]);
        Ok(())
    }

    fn moving(game: Game) -> Result<(TestGame, TcpListener)> {
        let mut game = game.test()?;
        let tool = attach(&mut game)?;
        let edit = json!({"seat": 0, "map": "Walk", "field": "right",
                          "edit": {"kind": "hold"}, "ticks": 5});
        game.queue_dev_action(serde_json::from_value(edit).expect("a held key"))?;
        game.step_ticks(2)?;
        Ok((game, tool))
    }

    #[test]
    fn a_reused_link_drops_controls_removed_from_the_next_game() -> Result {
        let mut outcomes = Vec::new();
        for queued in [false, true] {
            let (mut current, _tool) = if queued {
                let mut game = yard().test()?;
                let tool = attach(&mut game)?;
                (game, tool)
            } else {
                moving(yard())?
            };
            if queued {
                let edit = json!({"seat": 0, "map": "Walk", "field": "go",
                                  "edit": {"kind": "steer", "x": 1}, "ticks": 2});
                current.queue_dev_action(serde_json::from_value(edit).expect("a queued edit"))?;
            }
            let handoff = current.__take_reload_handoff()?;
            let (mut next, ..) = Game::new("Yard")
                .resource(Steps::default())
                .scene(|_: &mut Scene| {})
                .__start_for_reload(&handoff)?;
            next.set_link(current.tools.link_mut().take());
            assert!(current.tools.link().is_none());
            assert!(next.tools.link().is_some());
            outcomes.push(next.step_ticks(6).map_err(|error| error.to_string()));
        }
        assert_eq!(outcomes, [Ok(()), Ok(())]);
        Ok(())
    }

    #[test]
    fn a_reconnected_tool_cannot_mark_a_hold_before_the_first_sample() -> Result {
        let checked = || {
            yard().add(crate::RulesModule::declared(
                module_path!(),
                "crate::game::dev::holds::tests",
                Some("yard"),
                None,
                (None, None, "thrum", None),
            ))
        };
        let (mut current, _tool) = moving(checked())?;
        current.pause();
        current.step()?;
        let handoff = current.__take_reload_handoff()?;
        let (mut next, kept, ..) = checked().__start_for_reload(&handoff)?;
        assert!(kept);
        next.retain_inputs()?;
        let _next_tool = attach(&mut next)?;
        let error = next.dev_mark().expect_err("release before marking");
        assert!(error.to_string().contains("release controls"), "{error}");
        Ok(())
    }

    #[test]
    fn a_reused_link_keeps_remaining_ticks_and_a_valid_queued_edit() -> Result {
        let (mut current, _tool) = moving(yard())?;
        let edit = json!({"seat": 0, "map": "Walk", "field": "go",
                          "edit": {"kind": "steer", "x": 1}, "ticks": 2});
        current.queue_dev_action(serde_json::from_value(edit).expect("a queued edit"))?;
        let handoff = current.__take_reload_handoff()?;
        let (mut next, kept, ..) = yard().__start_for_reload(&handoff)?;
        assert!(kept);
        next.set_link(current.tools.link_mut().take());
        next.step_ticks(6)?;
        let steps = next.resource::<Steps>()?;
        assert_eq!((steps.0, steps.1), (5, 2));
        Ok(())
    }

    #[test]
    fn a_reused_link_before_the_first_sample_carries_the_waiting_hold() -> Result {
        let (current, _tool) = moving(yard())?;
        let handoff = current.__take_reload_handoff()?;
        let (mut middle, kept, ..) = yard().__start_for_reload(&handoff)?;
        assert!(kept);
        let _middle_tool = attach(&mut middle)?;
        let handoff = middle.__take_reload_handoff()?;
        let (mut next, kept, ..) = yard().__start_for_reload(&handoff)?;
        assert!(kept);
        next.set_link(middle.tools.link_mut().take());
        next.step_ticks(6)?;
        let steps = next.resource::<Steps>()?;
        assert_eq!(steps.0, 5);
        Ok(())
    }

    /// Hold for so many ticks, run two of them, reload onto a new page with a link of its own, and run on.
    fn steps(ticks: Option<u32>) -> Result<(u32, u32)> {
        steps_across_reloads(ticks, None)
    }

    fn steps_across_reloads(
        ticks: Option<u32>,
        intermediate_link: Option<bool>,
    ) -> Result<(u32, u32)> {
        let mut before = yard().test()?;
        let tool = attach(&mut before)?;
        for (field, edit) in [
            ("right", json!({"kind": "hold"})),
            ("go", json!({"kind": "steer", "x": 1})),
        ] {
            let edit =
                json!({"seat": 0, "map": "Walk", "field": field, "edit": edit, "ticks": ticks});
            before.queue_dev_action(serde_json::from_value(edit).expect("an edit"))?;
        }
        before.step_ticks(2)?;
        let handoff = before.__take_reload_handoff()?;
        drop(tool);
        let handoff = if let Some(connected) = intermediate_link {
            let (mut middle, kept, ..) = yard().__start_for_reload(&handoff)?;
            assert!(kept);
            let _tool = connected.then(|| attach(&mut middle)).transpose()?;
            // A second code edit arrives before any input sample on this page.
            middle.__take_reload_handoff()?
        } else {
            handoff
        };
        let (mut after, kept, ..) = yard().__start_for_reload(&handoff)?;
        assert!(kept);
        let _tool = attach(&mut after)?;
        after.step_ticks(6)?;
        let steps = after.resource::<Steps>()?;
        Ok((steps.0, steps.1))
    }

    #[test]
    fn two_reloads_before_the_next_sample_preserve_the_remaining_hold() -> Result {
        let mut totals = Vec::new();
        for connected in [false, true] {
            for ticks in [Some(2), Some(5), None] {
                totals.push(steps_across_reloads(ticks, Some(connected))?);
            }
        }
        assert_eq!(totals, [(2, 2), (5, 5), (8, 8), (2, 2), (5, 5), (8, 8)]);
        Ok(())
    }

    #[test]
    fn a_hold_that_runs_out_as_the_code_reloads_is_let_go_on_the_new_page() -> Result {
        assert_eq!(steps(Some(2))?, (2, 2));
        assert_eq!(steps(Some(5))?, (5, 5));
        assert_eq!(steps(None)?, (8, 8));
        Ok(())
    }
}
