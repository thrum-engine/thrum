//! The scene's authored objects and controls on a headless screen.
use thrum::prelude::*;

#[test]
fn the_picture_changes_without_moving_the_world() -> Result {
    let mut game = thrum_starter::game().test()?;
    game.screen().picture(true)?;
    assert_eq!(game.count::<With<Model>>(), 12);
    let settings = game.screen().settings_panel().expect("maker controls");
    assert!(settings.value("sun.elevation").is_some());
    let digest = game.digest();
    assert_eq!(game.count::<With<Light3d>>(), 1);
    assert!(!game.screen().lens().exposure_zones);
    game.screen().edit_setting("display.exposure_zones", true)?;
    game.screen().picture(true)?;
    assert!(game.screen().lens().exposure_zones);
    assert_eq!(game.digest(), digest);
    Ok(())
}
