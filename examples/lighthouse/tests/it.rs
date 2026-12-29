//! The scene's authored objects and controls on a headless screen.
use thrum::prelude::*;

#[test]
fn the_picture_changes_without_moving_the_world() -> Result {
    let mut game = thrum_lighthouse::game().test()?;
    game.screen().picture(true)?;
    assert_eq!(game.count::<With<Model>>(), 4);
    let settings = game.screen().settings_panel().expect("maker controls");
    assert!(settings.value("sun.elevation").is_some());
    let digest = game.digest();
    let before = game.screen().camera3d().eye();
    game.screen().edit_setting("camera.orbit", 80.0)?;
    game.screen().picture(true)?;
    let after = game.screen().camera3d().eye();
    assert!((before[0] - after[0]).abs() > 5.0);
    assert!((before[1] - after[1]).abs() < 0.001);
    assert_eq!(game.digest(), digest);
    Ok(())
}
