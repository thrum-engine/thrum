use super::{Maps, OfferedFrame, Roster, SEAT_COUNT, Sampler, TestPlayer};
use crate::{Actions, Button, input::frame::Map};

#[derive(Actions)]
struct Buttons {
    #[bind(Key::Space)]
    jump: Button,
}

#[test]
fn a_single_frame_tracks_the_current_player_through_loss_and_replacement() {
    let mut roster = Roster::empty();
    let mut sampler = Sampler::new(Maps::layout(std::iter::once(Map::of::<Buttons>())).unwrap());
    let first = roster.enter(0, false);
    let far = SEAT_COUNT - 1;
    let last = roster.enter(far, false);
    let _bot = roster.enter(2, true);
    sampler.maps.sample::<Buttons>(last).unwrap().jump.held = true;
    let held = sampler.maps.capture(last).unwrap();
    let fresh = sampler.maps.capture(first).unwrap();
    assert!(held != fresh);
    let frames = sampler.frames(&roster).unwrap();
    assert!(matches!(frames[0], OfferedFrame::Sample(f) if f == fresh));
    assert!(matches!(frames[1], OfferedFrame::Neutral));
    assert!(matches!(frames[2], OfferedFrame::Sample(f) if f == fresh));
    assert!(matches!(frames[far], OfferedFrame::Sample(f) if f == held));

    TestPlayer::new(Some(&mut sampler), last).stall_input(3);
    assert!(matches!(
        sampler.frame(&roster, far).unwrap(),
        OfferedFrame::Repeat
    ));
    assert!(matches!(
        sampler.frames(&roster).unwrap()[far],
        OfferedFrame::Repeat
    ));
    sampler.finish();
    assert!(matches!(
        sampler.frame(&roster, far).unwrap(),
        OfferedFrame::Neutral
    ));
    assert!(matches!(sampler.frame(&roster, 0).unwrap(), OfferedFrame::Sample(f) if f == fresh));
    roster.leave(last).unwrap();
    assert!(matches!(
        sampler.frame(&roster, far).unwrap(),
        OfferedFrame::Neutral
    ));
    let next = roster.enter(far, false);
    assert_ne!(last, next);
    assert!(matches!(sampler.frame(&roster, far).unwrap(), OfferedFrame::Sample(f) if f == fresh));
    assert!(matches!(sampler.frames(&roster).unwrap()[far], OfferedFrame::Sample(f) if f == fresh));
}
