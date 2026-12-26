//! The yard as its rules find it, with no window.

use storm::rules::{FIRES, Fire};
use thrum::prelude::*;

fn heats(game: &mut thrum::TestGame) -> Result<Vec<Num>> {
    game.run(|fires: Query<'_, (&Transform3d, &Fire)>| {
        // The one in the shed is on the left of the other.
        let mut heats: Vec<_> = fires
            .iter()
            .map(|(at, fire)| (at.position.x, fire.heat))
            .collect();
        heats.sort_by(|(one, _), (other, _)| one.partial_cmp(other).expect("numbers"));
        heats.into_iter().map(|(_, heat)| heat).collect()
    })
}

#[test]
fn the_storm_puts_out_the_fire_in_the_open_and_not_the_one_in_the_shed() -> Result {
    let mut game = storm::game().test()?;
    let level = game.level3d();
    assert!(!level.open_sky(FIRES[0]) && level.open_sky(FIRES[1]));
    game.step_for(seconds(6))?;
    assert_eq!(heats(&mut game)?, [Num::ONE, Num::ONE], "it is dry yet");
    game.step_for(seconds(19))?;
    assert_eq!(heats(&mut game)?, [Num::ONE, Num::ZERO]);
    let wet = |game: &thrum::TestGame| game.resource::<Weather>().map(|now| now.wetness_now());
    assert!(wet(&game)? > num(0.5));
    game.step_for(seconds(30))?;
    assert_eq!(game.resource::<Weather>()?.rain_now(), 0);
    assert!(wet(&game)? > num(0.5), "it shines long after the rain");
    Ok(())
}
