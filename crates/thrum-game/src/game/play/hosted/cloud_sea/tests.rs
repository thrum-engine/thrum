use super::*;
use crate::{Game, Scene};

#[test]
fn only_a_game_that_starts_over_clouds_draws_them_and_another_is_told() {
    let game = |sky: Sky| {
        let game = Game::new("Sky").scene(move |scene: &mut Scene| scene.sky(sky));
        game.test().expect("a game")
    };
    let over = Sky::clear().over_clouds(-40.0);
    let sea = CloudSea::of(game(over).definition.art().bank);
    assert!(sea.drawer().is_some());
    sea.show(&over, 0, 60);
    assert_eq!(sea.bank.as_ref().expect("a sea").height(), Some(-40.0));
    assert_eq!(sea.take_notice(), None);
    sea.show(&Sky::clear().open(), 0, 60);
    assert!(sea.bank.as_ref().expect("a bank").height().is_none());

    let land = game(Sky::clear());
    let none = CloudSea::of(land.definition.art().bank);
    assert!(none.drawer().is_none());
    none.show(&over, 0, 60);
    let told = none.take_notice().expect("a notice");
    assert!(told.contains("over_clouds"), "{told}");
    none.show(&over, 0, 60);
    assert_eq!(none.take_notice(), None, "it is told once");
}

#[cfg(target_os = "macos")]
mod metal;

#[cfg(target_os = "macos")]
#[test]
fn the_sky_goes_on_below_and_clouds_swallow_a_pillar() -> metal::Outcome {
    metal::below_the_horizon()
}

#[cfg(all(target_os = "macos", feature = "weather"))]
#[test]
fn an_open_sky_has_no_line_at_its_horizon_under_a_weather() -> metal::Outcome {
    metal::weather_below_the_horizon()
}
