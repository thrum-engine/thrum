//! A frame reads the phase and its clock from the same publication.
use crate::prelude::*;
use std::sync::{Arc, Mutex};

#[derive(Phase)]
enum Round {
    Ready,
    Running,
}

#[derive(Phase)]
enum Unrelated {
    Waiting,
}

#[test]
fn required_and_optional_phase_arguments_follow_publication_through_rewind() -> Result {
    let seen = Arc::new(Mutex::new(None));
    let observed = Arc::clone(&seen);
    let mut game = Game::new("Published phase")
        .tick_rate(4)
        .scene(move |scene: &mut Scene| {
            scene.phases(Round::Ready);
            scene
                .phase(Round::Ready)
                .lasts(seconds(0.5))
                .then(Round::Running);
            scene.phase(Round::Running);
            scene.each_frame(
                move |required: Phase<'_, Round>,
                      optional: Option<Phase<'_, Round>>,
                      other: Option<Phase<'_, Unrelated>>| {
                    let optional = optional.expect("the phase is present");
                    assert_eq!(required.get(), optional.get());
                    assert_eq!(required.clock(), optional.clock());
                    assert!(other.is_none());
                    *observed.lock().unwrap() =
                        Some((required.get(), required.time(), required.clock().left()));
                },
            );
        })
        .test()?;

    let show = |game: &mut crate::TestGame| -> Result<_> {
        let before = game.digest();
        game.screen().advance(Seconds::ZERO)?;
        assert_eq!(game.digest(), before);
        Ok(seen.lock().unwrap().take().expect("frame ran"))
    };
    assert_eq!(
        show(&mut game)?,
        (Round::Ready, Seconds::ZERO, Some(seconds(0.5)))
    );
    game.step()?;
    let first = show(&mut game)?;
    assert_eq!(first, (Round::Ready, seconds(0.25), Some(seconds(0.25))));
    game.step()?;
    let changed = show(&mut game)?;
    assert_eq!(changed, (Round::Running, Seconds::ZERO, None));
    game.step()?;
    let latest = show(&mut game)?;
    assert_eq!(latest, (Round::Running, seconds(0.25), None));
    game.rewind(2)?;
    assert_eq!(show(&mut game)?, first);
    for expected in [changed, latest] {
        assert!(game.replay_next()?);
        assert_eq!(show(&mut game)?, expected);
    }
    Ok(())
}
