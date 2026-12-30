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
        let held = self.tools.link().into_iter().flat_map(|link| &link.actions);
        held.filter_map(|hold| Held::of(&hold.action, hold.player, hold.epoch))
            .collect()
    }

    /// Give a tool that has attached what it held in the game before this one. An action that the new code
    /// no longer has is dropped.
    pub(super) fn hold_again(&mut self) {
        if self.tools.link().is_none() {
            return;
        }
        for held in std::mem::take(&mut self.session.services_mut().held_before) {
            let (player, action, epoch) = held.into_action();
            let known = self
                .session
                .controls()
                .sampler
                .validate_dev_control(player, &action);
            if let (Ok((_, context, _)), Some(link)) = (known, self.tools.link_mut()) {
                link.actions.push(LinkedAction {
                    action,
                    player,
                    context,
                    epoch,
                });
            }
        }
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

    /// Hold for so many ticks, run two of them, reload onto a new page with a link of its own, and run on.
    fn steps(ticks: Option<u32>) -> Result<(u32, u32)> {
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
        let (mut after, kept, ..) = yard().__start_for_reload(&handoff)?;
        assert!(kept);
        let _tool = attach(&mut after)?;
        after.step_ticks(6)?;
        let steps = after.resource::<Steps>()?;
        Ok((steps.0, steps.1))
    }

    #[test]
    fn a_hold_that_runs_out_as_the_code_reloads_is_let_go_on_the_new_page() -> Result {
        assert_eq!(steps(Some(2))?, (2, 2));
        assert_eq!(steps(Some(5))?, (5, 5));
        assert_eq!(steps(None)?, (8, 8));
        Ok(())
    }
}
