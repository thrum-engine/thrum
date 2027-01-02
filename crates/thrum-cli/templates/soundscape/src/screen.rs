//! Listen from the walker. The same distance shapes the air, the echo and the local sounds.
use super::{
    art::sounds as clips,
    rules::{Action, Walk},
};
use thrum::prelude::*;

pub fn bellhouse(scene: &mut Scene) {
    scene.sky(Sky::night().open());
    scene.camera(Camera3d::looking_at([0., 1.6, 8.], [0., 1.6, 0.]));
    scene.acoustics(Acoustics::open());
    scene.pause_menu(PauseMenu::new());
    scene.each_frame((air, actions, caption));
}

const AIR: [(f32, SoundAsset); 2] = [(0., clips::WIND), (1., clips::AIR)];
const CALLS: SoundCue =
    SoundCue::any("calls", &[clips::CALL_A, clips::CALL_B]).pitch_between(0.82, 1.12);
const DROPS: SoundCue = SoundCue::new("drops", clips::DROP).pitch_between(0.63, 1.31);

fn air(
    mut audio: Audio,
    frame: Frame,
    walk: Res<Walk>,
    mut focus: Screen<SoundEnvelope>,
    mut room: Screen<Acoustics>,
) {
    let z = walk.z.f32();
    let ear = [0., 1.6, z];
    audio.listen_from(ear, [1., 0., 0.]);
    let inside = SoundZone::from_corners([-5., 0., -9.], [5., 7., -0.8])
        .fade(2.4)
        .weight(ear);
    *room = Acoustics::hall().echo(inside * 0.85);

    // Make space for the bell, then let the room return gradually.
    let hush = focus.follow(
        if walk.pulling { 1. } else { 0. },
        seconds(0.13),
        seconds(1.6),
        frame,
    );
    let bed = SoundLayer::new("air")
        .volume((0.72 - 0.4 * inside) * (1. - 0.65 * hush))
        .muffled(inside * 0.43);
    audio.blend(bed, inside, &AIR);
    if inside < 0.9 {
        audio
            .scatter(CALLS, seconds(0.68), seconds(2.25))
            .around([0., 3.4, z - 2.], 6.)
            .volume(0.16 * (1. - inside))
            .radius(24.);
    }
    if inside > 0.6 {
        audio
            .scatter(DROPS, seconds(0.61), seconds(2.05))
            .around([0., 0.1, -4.], 3.7)
            .volume(0.096 * (1. - 0.9 * hush))
            .radius(17.);
    }
}

// One name follows the action across surfaces. An agent can solo all the steps together.
const GRASS: SoundCue = SoundCue::any("steps", &[clips::GRASS_A, clips::GRASS_B]);
const STONE: SoundCue = SoundCue::any("steps", &[clips::STONE_A, clips::STONE_B]);

fn actions(events: Events<Action>, mut audio: Audio) {
    for event in events.read() {
        match *event {
            Action::Step { right, stone, z } => {
                let foot = if right { 0.21 } else { -0.21 };
                audio
                    .cue(if stone { STONE } else { GRASS })
                    .at([foot, 0., z.f32() - 0.25])
                    .volume(0.61)
                    .pitch_between(0.93, 1.08);
            }
            Action::Unlatch => {
                audio
                    .cue(SoundCue::new("door", clips::LATCH))
                    .at([0.3, 1.2, 0.8])
                    .volume(0.53);
            }
            Action::Open => {
                audio
                    .cue(SoundCue::new("door", clips::HINGE))
                    .at([-0.8, 1.2, 0.7])
                    .volume(0.37);
            }
            Action::Pull => {
                audio
                    .cue(SoundCue::new("rope", clips::PULL))
                    .at([0.35, 1.1, -5.1])
                    .volume(0.31);
            }
            Action::Strike => {
                let at = [0., 3.7, -5.3];
                audio
                    .cue(SoundCue::new("bell", clips::HEART))
                    .at(at)
                    .volume(0.78);
                for (pitch, gain) in [(1., 0.44), (0.504, 0.14), (1.195, 0.094)] {
                    audio
                        .cue(SoundCue::new("bell", clips::BRONZE))
                        .at(at)
                        .volume(gain)
                        .pitch(pitch);
                }
            }
        }
    }
}

fn caption(mut ui: Ui, frame: Frame) {
    let t = frame.in_scene();
    let (place, sounds) = if t < 3.9 {
        ("The meadow", "Wind in the grass and birds overhead")
    } else if t < 5.4 {
        ("The door", "A latch and a creaking hinge")
    } else if t < 9.4 {
        ("Inside the tower", "Stone footsteps and falling drops")
    } else {
        ("The bell", "The rope pulls taut and bronze rings out")
    };
    ui.center(|ui| {
        ui.text("BELLHOUSE");
        ui.banner(place);
        ui.text(sounds);
        ui.bar((t / 14.).min(1.))
            .width(300.)
            .height(3.)
            .called("Walk");
    });
}
