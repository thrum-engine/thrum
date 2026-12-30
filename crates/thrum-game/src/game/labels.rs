#[cfg(test)]
mod tests {
    use crate::frame::shape::DEFAULT_VIEWPORT;
    use crate::{self as thrum, TestGame};
    use thrum::prelude::*;

    const WALLS: Layer = Layer::new("walls");

    #[derive(Component)]
    struct Moth;

    fn fly(mut moths: Query<'_, &mut Transform3d, With<Moth>>, tick: Tick) {
        for at in &mut moths {
            at.position.x += tick.dt() * 6;
        }
    }

    #[expect(
        clippy::needless_pass_by_value,
        reason = "frame functions take their parameters by value"
    )]
    fn names(mut ui: Ui<'_>, moths: Query<'_, Entity, With<Moth>>) {
        for moth in &moths {
            ui.over(moth, |ui| ui.text("Seen through walls"));
            ui.over(moth, |ui| ui.text("Hidden by them"))
                .hidden_by_walls();
            ui.over(moth, |ui| ui.text("Near ones only")).within(6.0);
        }
        ui.over([200.0, 0.0, -4.0], |ui| ui.text("The way out"))
            .kept_on_screen();
        ui.over([200.0, 0.0, -4.0], |ui| ui.text("Far aside"));
        ui.over([f32::NAN, 0.0, -4.0], |ui| ui.text("Nowhere"))
            .kept_on_screen();
    }

    /// A wall stands between the eye and the middle of the way the moth flies.
    fn hall(mut level: LevelMut3d<'_>, mut entities: Entities<'_>) {
        let wall = Model::cuboid(2, 6, 0.5).standing();
        level.add(wall, vec3(0, 0, 2), WALLS);
        entities.spawn((
            Transform3d::at(-4, 1, 0),
            Model::sphere(0.5),
            Collider3d::sphere(0.5),
            Moth,
        ));
    }

    fn game() -> TestGame {
        let game = Game::new("Labels").scene(|scene: &mut Scene| {
            scene.camera(Camera3d::looking_at([0.0, 1.0, 8.0], [0.0, 1.0, 0.0]));
            scene.on_enter(hall);
            scene.rules(fly);
            scene.each_frame(names);
        });
        game.test().expect("a game")
    }

    fn draw(game: &mut TestGame, dt: f32, alpha: f32) {
        game.draw_sample(dt, Some(alpha), None).expect("a picture");
        game.submit_screen_interface();
    }

    /// Where a label is, in shares of the picture, and how clear.
    fn label(game: &TestGame, words: &str) -> Option<([f32; 2], f32)> {
        let interface = game.screens.active().primary().interface.borrow();
        let mut groups = interface.submitted.iter();
        let group = groups.find(|group| group.elements.iter().any(|one| one.says(words)))?;
        let seen = group.over.as_ref()?.seen;
        Some((seen.at, seen.alpha))
    }

    #[test]
    fn a_label_goes_with_its_thing_in_every_picture_between_two_ticks() {
        let mut game = game();
        for _ in 0..4 {
            game.step().expect("a tick");
        }
        let moth = game.find::<With<Moth>>()[0];
        let mut shown = Vec::new();
        for alpha in [0.0, 0.25, 0.5, 0.75, 1.0] {
            draw(&mut game, 0.0, alpha);
            let ([x, y], _) = label(&game, "Seen through walls").expect("a label");
            // Its foot is on top of the moth's own body, where this picture shows it.
            let [across, up, deep] = game.screen().model_pose(moth).expect("a moth").position;
            let camera = game.screens.active().primary().view3d.expect("a camera");
            let foot = camera.pixel([across, up + 0.5, deep], DEFAULT_VIEWPORT);
            let [right, down] = foot.expect("in the picture");
            let [wide, high] = DEFAULT_VIEWPORT;
            let away = [x - right / wide, y - down / high];
            assert!(away.iter().all(|side| side.abs() < 1e-3), "{away:?}");
            shown.push(x);
        }
        let steps: Vec<_> = shown.windows(2).map(|two| two[1] - two[0]).collect();
        let even = steps.iter().all(|step| (step - steps[0]).abs() < 1e-3);
        assert!(even && steps[0] > 1e-3, "{steps:?}");
    }

    #[test]
    fn a_label_that_asks_to_be_hidden_fades_behind_a_wall_and_the_rest_stay() {
        let mut game = game();
        let mut least = 1.0_f32;
        let mut seen = [false; 3];
        for _ in 0..90 {
            game.step().expect("a tick");
            draw(&mut game, 1.0 / 60.0, 1.0);
            let (_, always) = label(&game, "Seen through walls").expect("over the wall too");
            assert_eq!(always.to_bits(), 1.0_f32.to_bits());
            let hidden = label(&game, "Hidden by them").map_or(0.0, |(_, alpha)| alpha);
            let phase = usize::from(seen[0]) + usize::from(seen[1]);
            seen[phase.min(2)] |= [hidden > 0.99, hidden <= 0.0, hidden > 0.99][phase.min(2)];
            // It goes and comes over a few pictures, and in none by more than a part of itself.
            least = least.min(hidden);
            assert!(label(&game, "Near ones only").is_none(), "eight metres off");
        }
        assert!(seen == [true; 3] && least <= 0.0, "{seen:?}");
    }

    #[test]
    fn a_place_off_the_picture_keeps_only_the_label_that_asks_for_it() {
        let mut game = game();
        game.step().expect("a tick");
        draw(&mut game, 0.0, 1.0);
        let ([x, _], _) = label(&game, "The way out").expect("at the edge");
        assert!(x >= 1.0, "to the right: {x}");
        assert!(label(&game, "Far aside").is_none());
        assert!(label(&game, "Nowhere").is_none());
    }

    #[test]
    fn the_label_of_a_thing_that_is_gone_goes_with_it() {
        let mut game = game();
        game.step().expect("a tick");
        draw(&mut game, 0.0, 1.0);
        assert!(label(&game, "Seen through walls").is_some());
        let moth = game.find::<With<Moth>>()[0];
        game.despawn(moth).expect("a moth");
        game.step().expect("a tick");
        draw(&mut game, 0.0, 1.0);
        assert!(label(&game, "Seen through walls").is_none());
    }
}
