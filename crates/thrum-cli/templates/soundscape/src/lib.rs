// A walk to a bell tower. Run `thrum listen --for 14` and try `--only cue:steps`.
// Keep the names under assets/sounds when replacing a stand-in with a recording.
// Studio can render audio.json for a player with seven solos and a spectrogram.

mod art;
mod rules;
mod screen;

use thrum::prelude::*;

pub fn game() -> Game {
    Game::new("Bellhouse")
        .add(rules_module!(crate::rules))
        .theme(
            Theme::new()
                .ink(Color::hex(0xfaf2d9))
                .accent(Color::hex(0xf9bd68)),
        )
        .scene((rules::path, screen::bellhouse))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fifteen_steps_across_two_surfaces_and_one_strike() -> Result {
        let mut game = game().test()?;
        let mut steps = 0;
        let mut stone = 0;
        let mut strikes = 0;
        for _ in 0..840 {
            game.step()?;
            let mut view = game.screen();
            view.advance(seconds(1.0 / 60.0))?;
            for play in view.sounds() {
                if play.cue == Some(("steps", 0)) {
                    steps += 1;
                    if [art::sounds::STONE_A, art::sounds::STONE_B].contains(&play.sound) {
                        stone += 1;
                    }
                }
                if play.sound == art::sounds::HEART {
                    strikes += 1;
                }
            }
        }
        assert_eq!((steps, stone, strikes), (15, 6, 1));
        Ok(())
    }
}
