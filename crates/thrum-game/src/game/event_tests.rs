//! When a host's pictures read what a tick told, against where they draw what moved in it.
use std::sync::{Arc, Mutex};

use crate::{Result, TestGame, prelude::*};

#[derive(Component)]
struct Hammer;

/// The hammer reached the anvil.
#[derive(Event)]
struct Struck;

/// The button let the hammer go.
#[derive(Event)]
struct Pressed;

#[derive(Actions)]
struct Forge {
    #[bind(Key::Space)]
    drop: Button,
}

fn set_up(mut entities: Entities<'_>) {
    entities.spawn((Transform2d::ORIGIN, Hammer));
}

#[expect(clippy::needless_pass_by_value, reason = "rules do so too")]
fn swing(
    input: Inputs<'_, Forge>,
    mut hammers: Query<'_, &mut Transform2d, With<Hammer>>,
    mut pressed: Emit<'_, Pressed>,
) {
    if input.any(|forge| forge.drop.pressed) {
        pressed.send(Pressed);
        for at in &mut hammers {
            at.position.y = num(2.0);
        }
    }
}

/// It falls by one in each tick, and lands in the second after it was let go.
fn fall(mut hammers: Query<'_, &mut Transform2d, With<Hammer>>, mut struck: Emit<'_, Struck>) {
    for at in &mut hammers {
        if at.position.y > Num::ZERO {
            at.position.y -= num(1.0);
            if at.position.y == Num::ZERO {
                struck.send(Struck);
            }
        }
    }
}

/// What one picture read, and how high it drew the hammer.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Seen {
    pressed: usize,
    struck: usize,
    height: f32,
}

type Log = Arc<Mutex<Vec<Seen>>>;

fn forge(log: &Log) -> Game {
    let log = Arc::clone(log);
    let rules = crate::RulesModule::declared(
        module_path!(),
        "crate::game::event_tests",
        Some("forge"),
        None,
        (None, None, "thrum", None),
    );
    Game::new("Forge")
        .add(rules)
        .scene(move |scene: &mut Scene| {
            let log = Arc::clone(&log);
            scene.on_enter(set_up);
            scene.rules((swing, fall));
            scene.each_frame(
                move |hammers: Query<'_, &Pose2d, With<Hammer>>,
                      pressed: Events<'_, Pressed>,
                      struck: Events<'_, Struck>| {
                    log.lock().unwrap().push(Seen {
                        pressed: pressed.read().count(),
                        struck: struck.read().count(),
                        height: hammers.iter().next().unwrap().position[1],
                    });
                },
            );
        })
}

/// The pictures of a display that shows `alphas` of each tick, for four ticks from the press on.
fn pictures(game: &mut TestGame, alphas: &[f32]) -> Result {
    game.press(Forge::DROP);
    for _ in 0..4 {
        game.step()?;
        for &alpha in alphas {
            game.draw_sample(1.0 / 240.0, Some(alpha), None)?;
        }
    }
    Ok(())
}

#[cfg(any(
    feature = "multiplayer",
    all(feature = "dev", not(target_arch = "wasm32"))
))]
#[test]
fn every_viewer_reads_the_first_press_after_a_new_baseline() -> Result {
    let log = Log::default();
    let mut game = forge(&log).test()?;
    let mut other = crate::frame::ViewerScreen::default();
    other.viewer = 1;
    game.screens.active_mut().add_viewer(other);
    let mut presses = Vec::new();
    for branch in 0..2 {
        if branch != 0 {
            game.session.world_mut().rewind(3)?;
            game.session.resume_controls();
            game.screens
                .active_mut()
                .reset_events(game.session.world().tick(), game.definition.frames());
        }
        log.lock().unwrap().clear();
        game.press(Forge::DROP);
        for _ in 0..3 {
            game.step()?;
            assert!(game.publish_screen_page());
            let mut driver = game.driver();
            for viewer in 0..2 {
                driver.select(viewer);
                driver.render(1.0 / 240.0, Some(1.0), None, viewer == 0)?;
            }
        }
        let pictures = log.lock().unwrap();
        assert_eq!(pictures.len(), 6);
        for slot in 0..2 {
            presses.push(
                pictures
                    .iter()
                    .skip(slot)
                    .step_by(2)
                    .map(|frame| frame.pressed)
                    .sum::<usize>(),
            );
        }
    }
    assert_eq!(presses, [1, 1, 1, 1]);
    Ok(())
}

#[test]
fn a_blow_is_told_when_the_picture_lands_it_and_a_press_at_once() -> Result {
    // A display in step with the ticks, faster ones, and one whose pictures fall between.
    for alphas in [&[0.0_f32][..], &[0.0, 0.5], &[0.1, 0.35, 0.6, 0.85], &[0.7]] {
        let log = Log::default();
        let mut game = forge(&log).test()?;
        pictures(&mut game, alphas)?;
        let seen = log.lock().unwrap().clone();
        assert_eq!(seen[0].pressed, 1, "{alphas:?}: {seen:?}");
        let told = seen.iter().position(|picture| picture.struck > 0).unwrap();
        // The first picture that has it on the anvil, and not the one before.
        assert!(seen[told].height.abs() < 1e-6, "{alphas:?}: {seen:?}");
        assert!(seen[told - 1].height > 0.0, "{alphas:?}: {seen:?}");
        let all: (usize, usize) = seen.iter().fold((0, 0), |(pressed, struck), picture| {
            (pressed + picture.pressed, struck + picture.struck)
        });
        assert_eq!(all, (1, 1), "{alphas:?}: {seen:?}");
    }
    Ok(())
}

/// A replay's pictures are its own, and each tells what it shows as the window's did.
#[test]
fn a_replay_tells_them_as_the_game_did() -> Result {
    let (played, again) = (Log::default(), Log::default());
    let mut game = forge(&played).test()?;
    game.start_recording()?;
    pictures(&mut game, &[0.0, 0.5])?;
    let run = game.finish_recording().expect("four ticks");
    let mut replay = forge(&again).open_recording(run)?;
    while replay.session.replaying() {
        replay.replay_commit()?;
        for alpha in [0.0, 0.5] {
            replay.draw_sample(1.0 / 240.0, Some(alpha), None)?;
        }
    }
    let played = played.lock().unwrap();
    assert!(played.iter().any(|picture| picture.struck == 1));
    assert_eq!(*played, *again.lock().unwrap());
    Ok(())
}

/// A pause shows the end of its tick, and the clock goes on from where it was.
#[test]
fn a_pause_part_way_through_a_tick_tells_it_once() -> Result {
    let log = Log::default();
    let mut game = forge(&log).test()?;
    game.press(Forge::DROP);
    game.step_ticks(2)?;
    for alpha in [0.4, 1.0, 0.4, 0.9] {
        game.draw_sample(0.0, Some(alpha), None)?;
    }
    game.step()?;
    game.draw_sample(0.0, Some(0.0), None)?;
    let struck: Vec<_> = log.lock().unwrap().iter().map(|seen| seen.struck).collect();
    assert_eq!(struck, [0, 1, 0, 0, 0]);
    Ok(())
}

const YELL: SoundAsset = SoundAsset::new("yell");

#[derive(Event)]
struct Died;

#[derive(crate::Scene, Default)]
struct Yard;

#[derive(crate::Scene, Default)]
struct Over;

/// How many ticks in somebody dies, and how many in the game goes on elsewhere.
#[derive(Resource)]
struct Fate {
    dies: u64,
    goes: u64,
    again: bool,
}

#[derive(LocalActions)]
struct Hands {
    #[bind(Key::Space)]
    wave: Button,
}

fn stand(mut entities: Entities<'_>) {
    let cart = entities.spawn((Transform2d::at(5, 0),));
    let hammer = entities.spawn((Transform2d::ORIGIN, Hammer));
    let place = Transform2d::at(1, 0);
    entities.attach(hammer).to(cart).keep_local(place);
}

#[expect(clippy::needless_pass_by_value, reason = "rules do so too")]
fn end(tick: Tick, fate: Res<'_, Fate>, mut died: Emit<'_, Died>, mut scenes: Scenes<'_>) {
    if tick.number() == TickNumber(fate.dies) {
        died.send(Died);
    }
    if tick.number() == TickNumber(fate.goes) {
        if fate.again {
            scenes.go_to(Yard);
        } else {
            scenes.go_to(Over);
        }
    }
}

/// Which scene's function ran, how many deaths it read, where it found the hammer, and whether the
/// player had just pressed the button.
type Told = Arc<Mutex<Vec<(&'static str, usize, Option<f32>, bool)>>>;

fn tell<S: crate::SceneType>(scene: &mut Scene<S>, told: &Told, name: &'static str) {
    let told = Arc::clone(told);
    scene.each_frame(
        move |died: Events<'_, Died>,
              hammers: Query<'_, &Pose2d, With<Hammer>>,
              hands: MyInput<'_, Hands>,
              mut audio: Audio<'_>,
              mut request: Request<'_>| {
            let count = died.read().count();
            if count > 0 {
                audio.play(YELL);
                let _ = request.scene(Yard);
            }
            let at = hammers.iter().next().map(|at| at.position[0]);
            let mut told = told.lock().unwrap();
            told.push((name, count, at, hands.wave.pressed));
        },
    );
}

fn ending(told: &Told, fate: Fate) -> Game {
    let (yard, over) = (Arc::clone(told), Arc::clone(told));
    Game::new("Ending")
        .resource(fate)
        .scene(move |scene: &mut Scene<Yard>| {
            scene.accepts::<Yard>();
            scene.on_enter(stand);
            scene.rules(end);
            tell(scene, &yard, "yard");
        })
        .scene(move |scene: &mut Scene<Over>| tell(scene, &over, "over"))
}

/// The scene that is left reads what its last tick told, wherever in the tick its last picture was, and
/// finds its world as that tick left it.
#[test]
fn the_last_tick_of_a_scene_is_told_once_by_that_scene() -> Result {
    for again in [false, true] {
        for alphas in [&[0.0_f32][..], &[0.0, 0.5], &[0.3], &[0.1, 0.6], &[1.0]] {
            let told = Told::default();
            let fate = Fate {
                dies: 3,
                goes: 4,
                again,
            };
            let mut game = ending(&told, fate).test()?;
            for tick in 1..=4 {
                if tick == 4 {
                    game.screen().key(Key::Space, true);
                }
                game.step()?;
                for &alpha in alphas {
                    game.draw_sample(1.0 / 240.0, Some(alpha), None)?;
                }
            }
            let told = told.lock().unwrap().clone();
            // The new scene is not asked for a second time.
            assert_eq!(game.session.world().authority().state.stage.scene_entry, 2);
            let deaths: Vec<_> = told.iter().filter(|(_, died, ..)| *died > 0).collect();
            assert_eq!(
                deaths,
                [&("yard", 1, Some(6.0), false)],
                "{alphas:?}: {told:?}"
            );
            // The press after that scene's last picture is for the new one's first.
            let waved: Vec<_> = told.iter().filter(|(.., waved)| *waved).collect();
            assert_eq!(waved.len(), 1, "{alphas:?}: {told:?}");
            assert_eq!(game.screen().sounds().len(), 1, "{alphas:?}");
            // Where the game goes is no longer the old scene's to say.
            assert!(
                game.screens
                    .active_mut()
                    .primary_mut()
                    .submission
                    .requested_scene
                    .get_mut()
                    .is_none()
            );
        }
    }
    Ok(())
}

/// A test that changes the scene between two ticks leaves nothing unsaid either.
#[test]
fn a_scene_left_between_ticks_tells_its_last_tick() -> Result {
    let told = Told::default();
    let fate = Fate {
        dies: 3,
        goes: 99,
        again: false,
    };
    let mut game = ending(&told, fate).test()?;
    for _ in 0..3 {
        game.step()?;
        game.draw_sample(1.0 / 240.0, Some(0.5), None)?;
    }
    game.go_to(Over)?;
    assert!(game.publish_screen_page(), "a host does so before it draws");
    game.draw_sample(1.0 / 240.0, Some(0.5), None)?;
    let told = told.lock().unwrap().clone();
    assert_eq!(told[told.len() - 2], ("yard", 1, Some(6.0), false));
    assert_eq!(told[told.len() - 1], ("over", 0, None, false));
    Ok(())
}

/// Redrawing the same endpoint cannot take an event from another viewer.
#[test]
fn four_screens_read_the_same_press_and_landing_once_each() -> Result {
    let log = Log::default();
    let mut game = forge(&log).test()?;
    for slot in 1..4 {
        let mut screen = crate::frame::ViewerScreen::default();
        screen.viewer = slot;
        game.screens.active_mut().add_viewer(screen);
    }
    game.press(Forge::DROP);
    for _ in 0..3 {
        game.step()?;
        assert!(game.publish_screen_page());
        let mut driver = game.driver();
        for alpha in [0.0, 0.5, 1.0] {
            for viewer in 0..4 {
                driver.select(viewer);
                driver.render(1.0 / 240.0, Some(alpha), None, viewer == 0)?;
            }
        }
    }
    let pictures = log.lock().unwrap();
    assert_eq!(pictures.len(), 36);
    for slot in 0..4 {
        let own = pictures.iter().skip(slot).step_by(4);
        assert_eq!(own.clone().map(|frame| frame.pressed).sum::<usize>(), 1);
        assert_eq!(own.map(|frame| frame.struck).sum::<usize>(), 1);
    }
    Ok(())
}

#[test]
fn frame_columns_resolved_depend_on_the_signature_not_the_population() -> Result {
    #[derive(Component)]
    struct Active;
    #[derive(Component)]
    struct Aside;
    #[derive(Component)]
    struct Extra;
    type Markers = (With<Active>, Without<Aside>);
    type Items<'a> = (&'a Hammer, Option<&'a Extra>, &'a Pose2d);
    fn look(size: u32) -> Result<Option<usize>> {
        let mut game = Game::new("Published columns")
            .max_entities(size + 1)
            .scene(move |scene: &mut Scene| {
                scene.on_enter(move |mut entities: Entities<'_>| {
                    for _ in 0..size {
                        entities.spawn((Hammer, Active, Transform2d::ORIGIN));
                    }
                    entities.spawn((Hammer, Active, Aside, Extra, Transform2d::ORIGIN));
                });
                scene.each_frame(
                    move |all: Query<'_, Items<'_>, Markers>,
                          one: Single<'_, &Hammer, With<Aside>>| {
                        assert_eq!(all.count(), size);
                        assert!(all.iter().all(|(_, extra, _)| extra.is_none()));
                        let Hammer = *one;
                    },
                );
            })
            .test()?;
        #[cfg(debug_assertions)]
        let page = game.session.world().latest().unwrap();
        #[cfg(debug_assertions)]
        let before = page.columns_resolved();
        game.screen().picture(true)?;
        #[cfg(debug_assertions)]
        let resolved = Some(page.columns_resolved() - before);
        #[cfg(not(debug_assertions))]
        let resolved = None;
        Ok(resolved)
    }
    let small = look(1)?;
    let large = look(2048)?;
    assert_eq!(
        small, large,
        "every reader including lights, poses and sound"
    );
    if let Some(resolved) = large {
        println!("columns_resolved {resolved} for both 2 and 2049 entities");
        assert!(
            resolved <= 32,
            "resolved {resolved} columns for a whole picture"
        );
    }
    Ok(())
}

#[derive(Resource)]
struct Hue(u32);

#[test]
fn a_frame_cannot_see_a_rule_owners_unpublished_change() -> Result {
    let samples = Arc::new(Mutex::new(Vec::new()));
    let record = Arc::clone(&samples);
    let mut game = Game::new("Published hue")
        .resource(Hue(1))
        .scene(move |scene: &mut Scene| {
            let record = Arc::clone(&record);
            scene.each_frame(move |tint: Res<'_, Hue>| record.lock().unwrap().push(tint.0));
        })
        .test()?;
    game.step()?;
    // The writer is between the preparation of two adjacent publications.
    game.session.world_mut().replace_unpublished(Hue(91));
    game.screen().picture(true)?;
    game.screen().picture(false)?;
    assert_eq!(&*samples.lock().unwrap(), &[1, 1]);
    Ok(())
}

#[test]
fn detached_readers_do_not_pin_the_recycled_resource_slots() -> Result {
    let mut game = Game::new("Published hue")
        .resource(Hue(1))
        .scene(|scene: &mut Scene| {
            scene.rules(|mut tint: ResMut<'_, Hue>| tint.0 += 1);
        })
        .test()?;
    let mut held = Vec::new();
    for _ in 0..24 {
        game.step()?;
        let current = game.screens.active().published().current();
        let copy = current.detach_owned();
        assert!(!std::ptr::eq(
            current.context.resource::<Hue>().unwrap(),
            copy.context.resource::<Hue>().unwrap()
        ));
        held.push(copy);
    }
    for (n, held) in held.iter().enumerate() {
        assert_eq!(held.page.id().tick, n as u64 + 1);
        assert_eq!(
            held.context.resource::<Hue>().unwrap().0,
            u32::try_from(n).unwrap() + 2
        );
    }
    Ok(())
}

#[cfg(feature = "multiplayer")]
#[test]
fn the_match_callback_belongs_to_the_primary_view_only() -> Result {
    #[derive(Params)]
    struct LobbyRead<'t> {
        session: Session<'t>,
    }
    let log = Arc::new(Mutex::new(Vec::new()));
    let record = Arc::clone(&log);
    let mut game = Game::new("One lobby")
        .scene(move |scene: &mut Scene| {
            let record = Arc::clone(&record);
            scene.each_frame(move |nested: LobbyRead<'_>| {
                record.lock().unwrap().push(nested.session.state().clone());
            });
        })
        .test()?;
    game.screen().picture(true)?;
    let mut screen = crate::frame::ViewerScreen::default();
    screen.viewer = 1;
    game.screens.active_mut().add_viewer(screen);
    let mut driver = game.driver();
    driver.select(1);
    driver.render(0.0, Some(1.0), None, false)?;
    assert_eq!(&*log.lock().unwrap(), &[SessionState::Alone]);
    Ok(())
}

#[test]
fn the_screen_can_render_both_ends_after_the_entire_session_is_dropped() -> Result {
    let log = Log::default();
    let mut game = forge(&log).test()?;
    game.press(Forge::DROP);
    game.step()?;
    let TestGame {
        #[cfg(feature = "dev")]
            tools: _,
        definition,
        session,
        mut screens,
    } = game;
    drop(session);
    let mut driver = crate::presentation::driver::FrameDriver::new(
        definition.recipe(),
        screens.active_mut(),
        false,
    );
    for alpha in [0.0, 0.5, 1.0] {
        driver.draw_all(1.0 / 240.0, Some(alpha), Some([860.0, 640.0]), true)?;
    }
    let frames = log.lock().unwrap();
    assert_eq!(frames.len(), 3);
    assert_eq!(frames.iter().map(|frame| frame.pressed).sum::<usize>(), 1);
    assert!(frames.iter().all(|frame| frame.height.is_finite()));
    Ok(())
}

#[test]
fn odd_drawable_sizes_are_owned_once_in_every_layout() {
    for size in [[31, 17], [17, 31], [32, 18]] {
        for count in 1..=4 {
            let [w, h] = size;
            let mut used = std::collections::BTreeSet::new();
            for viewer in 0..count {
                let area = crate::frame::ViewRect::for_player(size, count, viewer);
                let [left, top] = area.origin;
                let [wide, high] = area.extent;
                assert!(wide > 0 && high > 0);
                for y in top..top + high {
                    for x in left..left + wide {
                        assert!(x < w && y < h && used.insert([x, y]));
                    }
                }
            }
            assert_eq!(used.len(), (w * h) as usize);
        }
    }
}

#[cfg(all(debug_assertions, not(thrum_flat)))]
#[test]
fn the_number_of_viewers_does_not_change_raw_figure_work() -> Result {
    fn sample(size: u32, figures: bool) -> Result<(usize, usize)> {
        let mut game = Game::new("One casting")
            .max_entities(size + 8)
            .component::<Collider3d>()
            .scene(move |scene: &mut Scene| {
                scene.camera(Camera3d::default());
                scene.on_enter(move |mut entities: Entities<'_>| {
                    for _ in 0..size {
                        entities.spawn((Transform3d::ORIGIN,));
                    }
                    if figures {
                        entities.spawn((Transform3d::ORIGIN, Figure::new()));
                    }
                });
            })
            .test()?;
        for slot in 1..4 {
            let mut screen = crate::frame::ViewerScreen::default();
            screen.viewer = slot;
            game.screens.active_mut().add_viewer(screen);
        }
        let current = game.session.world().latest().unwrap();
        let before = current.columns_resolved();
        game.sample_figures();
        let once = current.columns_resolved();
        game.sample_figures();
        let twice = current.columns_resolved();
        let visits = game.screens.active().published().figure_visits();
        println!("membership visits {visits:?}");
        if figures {
            assert_eq!(visits, [1025, 1025, 1025]);
        } else {
            assert_eq!(visits, [1024, 0, 0]);
        }
        let retained = game.driver().figure_inputs();
        assert_eq!(retained.figures().len(), usize::from(figures));
        game.step()?;
        assert_eq!(
            visits,
            game.screens.active().published().figure_visits(),
            "steady world"
        );
        Ok((once - before, twice - once))
    }
    let empty = sample(1024, false)?;
    let sparse = sample(1024, true)?;
    println!("four eyes, 1024 other rows, zero figures {empty:?}, one figure {sparse:?}");
    assert!(
        empty.0 <= 1 && sparse.0 <= 15,
        "three shared column bindings and three standing lookups per eye"
    );
    assert_eq!((empty.1, sparse.1), (0, 0), "no binding on a redraw");
    Ok(())
}

#[cfg(not(thrum_flat))]
#[test]
fn figure_membership_follows_retirement_rewind_and_another_world() -> Result {
    fn new_game() -> Result<TestGame> {
        Game::new("Follow")
            .scene(|scene: &mut Scene| {
                scene.camera(Camera3d::default());
            })
            .test()
    }
    let mut game = new_game()?;
    let first = game.spawn((Figure::new(), Transform3d::ORIGIN))?;
    assert!(game.publish_screen_page());
    let retained = game.driver().figure_inputs();
    assert_eq!(retained.figures()[0].1, first);
    assert!(game.despawn(first)?);
    assert!(game.publish_screen_page());
    assert_eq!(game.driver().figure_inputs().figures(), []);
    let second = game.spawn((Figure::new(), Transform3d::ORIGIN))?;
    assert!(game.publish_screen_page());
    assert!(game.despawn(second)?);
    let third = game.spawn((Figure::new(), Transform3d::ORIGIN))?;
    assert!(game.publish_screen_page());
    assert_eq!(game.driver().figure_inputs().figures()[0].1, third);
    assert_eq!(
        retained.figures()[0].1,
        first,
        "held samples stay immutable"
    );
    game.step_ticks(3)?;
    game.rewind(2)?;
    assert!(game.publish_screen_page());
    assert_eq!(game.driver().figure_inputs().figures()[0].1, third);
    let mut other = new_game()?;
    other.step()?;
    let other_world = other.screens.active().published().current().clone();
    assert_eq!(
        other_world.page.id(),
        game.screens.active().published().current().page.id()
    );
    game.screens.active_mut().accept_publication(other_world);
    assert_eq!(game.driver().figure_inputs().figures(), []);
    assert_ne!(game.screens.active().published().figure_visits(), [0; 3]);
    Ok(())
}
