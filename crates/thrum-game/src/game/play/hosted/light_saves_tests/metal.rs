use std::time::Duration;

use thrum_app::offscreen::Offscreen;
use thrum_render::capabilities::{DeviceRecipe, OpenedDevice};

use super::super::{
    content, live::LiveHost, reload::install_program, sprite_looks_tests::readback,
};
use crate::{Edges, SoilAsset, game::assets::Assets, prelude::*};

pub(super) type Outcome<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;

/// What a save says that the first game does not, and the game that it makes.
type Saved = (&'static str, fn() -> Game);

const EXTENT: [u32; 2] = [192, 108];

struct Stage {
    host: Offscreen<LiveHost>,
    pictures: u32,
}

impl Stage {
    fn new(opened: &OpenedDevice, game: Game) -> Outcome<Self> {
        let mut host = Offscreen::new(
            LiveHost::new(game.test()?, Assets::default(), None)?.offscreen(),
            &opened.device,
            &opened.capabilities,
            &opened.queue,
            EXTENT,
        )?;
        host.enable_capture(1)?;
        Ok(Self { host, pictures: 0 })
    }

    /// Bring a save in as the running game does.
    fn save(&mut self, game: Game) -> Outcome {
        let running = &self.host.host().source().game;
        let handoff = running.borrow_mut().take_code_handoff()?;
        let (mut next, outcome) = content::start(&running.borrow_mut(), game, handoff)?;
        next.session.services_mut().hosted = true;
        let kept = outcome.kept_world;
        Ok(install_program(
            self.host.host_mut(),
            next,
            Assets::default(),
            kept,
        )?)
    }

    /// The last of a few pictures, once what builds up over them has.
    fn picture(&mut self, count: u32) -> Outcome<Vec<[u8; 4]>> {
        let mut last = Vec::new();
        for _ in 0..count {
            self.pictures += 1;
            let time = Duration::from_millis(20) * self.pictures;
            assert!(self.host.step_at(time)?.submitted);
            last = readback(&mut self.host)?.rgba.as_chunks::<4>().0.to_vec();
        }
        Ok(last)
    }
}

fn device() -> Outcome<OpenedDevice> {
    let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
    descriptor.backends = wgpu::Backends::METAL;
    let instance = wgpu::Instance::new(descriptor);
    Ok(pollster::block_on(
        DeviceRecipe::default().open(&instance, None),
    )?)
}

/// How far two pictures are apart, in steps of a channel on average.
fn apart(a: &[[u8; 4]], b: &[[u8; 4]]) -> f32 {
    let steps = |(a, b): (&[u8; 4], &[u8; 4])| -> u32 {
        a.iter()
            .zip(b)
            .map(|(a, b)| u32::from(a.abs_diff(*b)))
            .sum()
    };
    #[expect(clippy::cast_precision_loss, reason = "a small picture")]
    let mean = a.iter().zip(b).map(steps).sum::<u32>() as f32 / (a.len() * 3) as f32;
    mean
}

/// Save each game over the first and the first again, and hold each picture against that of the same
/// game started afresh.
fn walk(first: fn() -> Game, saves: &[Saved], pictures: u32, near: f32) -> Outcome {
    let opened = device()?;
    let mut stage = Stage::new(&opened, first())?;
    let plain = stage.picture(pictures)?;
    for (name, save) in saves {
        let fresh = Stage::new(&opened, save())?.picture(pictures)?;
        let change = apart(&fresh, &plain);
        assert!(change > 2.0 * near, "{name} shows nothing: {change}");
        stage
            .save(save())
            .map_err(|error| format!("{name}: {error}"))?;
        let saved = stage
            .picture(pictures)
            .map_err(|error| format!("{name}: {error}"))?;
        let off = apart(&saved, &fresh);
        assert!(off <= near, "{name} is {off} from a fresh start");
        stage
            .save(first())
            .map_err(|error| format!("without {name}: {error}"))?;
        let back = stage
            .picture(pictures)
            .map_err(|error| format!("without {name}: {error}"))?;
        let off = apart(&back, &plain);
        assert!(off <= near, "without {name}, {off} from a fresh start");
    }
    Ok(())
}

/// A pillar in a yard. What is said of its light comes after.
fn yard(look: Look, light: fn(&mut Scene)) -> Game {
    Game::new("Yard")
        .look(look)
        .scene(move |scene: &mut Scene| {
            scene.ground(Ground::flat().material(Color::rgb(0.3, 0.3, 0.3)));
            scene.camera(Camera3d::looking_at([0.0, 2.0, 7.0], [0.0, 1.8, 0.0]).fov(50.0));
            scene.on_enter(|mut level: LevelMut3d<'_>| {
                let pillar = Model::cuboid(1, 3, 1).material(Color::rgb(0.6, 0.1, 0.05));
                level.add(pillar, vec3(0, 1.5, 0), Layer::new("pillar"));
            });
            light(scene);
        })
}

fn plain() -> Game {
    yard(Look::plain(), |_| {})
}

pub(super) fn sky() -> Outcome {
    let saves: [Saved; 4] = [
        ("a time of day", || {
            yard(Look::plain(), |scene| scene.sky(Sky::dusk()))
        }),
        ("a night of stars", || {
            yard(Look::plain(), |scene| scene.sky(Sky::night()))
        }),
        ("haze", || {
            yard(Look::plain(), |scene| scene.sky(Sky::clear().haze(1.0)))
        }),
        ("a lens", || {
            yard(Look::plain(), |scene| {
                scene.lens(Lens::clean().vignette(1.0).exposure(-1.0));
            })
        }),
    ];
    walk(plain, &saves, 3, 1.0)
}

/// A scene is prepared for a sky with weather or for one without, and takes no other light.
pub(super) fn weather() -> Outcome {
    let fair = || yard(Look::plain(), |scene| scene.weather(Weather::fair()));
    let storm = || yard(Look::plain(), |scene| scene.weather(Weather::storm()));
    let opened = device()?;
    let mut stage = Stage::new(&opened, plain())?;
    let clear = stage.picture(3)?;
    stage.save(fair())?;
    stage.picture(1)?;
    stage.save(storm())?;
    let saved = stage.picture(3)?;
    let fresh = Stage::new(&opened, storm())?.picture(3)?;
    let [shows, off] = [&clear, &saved].map(|picture| apart(picture, &fresh));
    // Raindrops fall at a later clock in `saved` than in `fresh`, moving a few pixels.
    assert!(shows > 20.0 && off < 3.0, "{shows}, {off}");
    stage.save(plain())?;
    let off = apart(&stage.picture(3)?, &clear);
    assert!(off < 1.0, "{off}");
    Ok(())
}

/// A block that hangs in the air, with nothing under it but what the sky has there.
fn block(sky: Sky) -> Game {
    Game::new("Block")
        .look(Look::plain())
        .scene(move |scene: &mut Scene| {
            scene.sky(sky);
            scene.camera(Camera3d::looking_at([0.0, 3.0, 7.0], [0.0, 0.0, 0.0]).fov(50.0));
            scene.on_enter(|mut level: LevelMut3d<'_>| {
                let block = Model::cuboid(3, 3, 1).material(Color::RED);
                level.add(block, vec3(0, 0, 0), Layer::new("block"));
            });
        })
}

fn over(clouds: f32) -> Game {
    block(Sky::clear().over_clouds(clouds))
}

pub(super) fn sea_of_cloud() -> Outcome {
    let open = || block(Sky::clear().open());
    walk(open, &[("a sea of cloud", || over(-30.0))], 3, 2.0)?;
    let saves: [Saved; 2] = [
        ("a higher sea", || over(-3.0)),
        ("no sea", || block(Sky::clear().open())),
    ];
    walk(|| over(-30.0), &saves, 3, 2.0)
}

/// The pictures that lie on shapes are in the scene, which a save of the ground alone leaves as it is.
pub(super) fn ground() -> Outcome {
    fn made_of(material: Material) -> Game {
        Game::new("Ground")
            .look(Look::plain())
            .scene(move |scene: &mut Scene| {
                scene.ground(Ground::flat().material(material));
                scene.camera(Camera3d::looking_at([0.0, 2.0, 4.0], [0.0, 0.0, 0.0]).fov(50.0));
            })
    }
    let saves: [Saved; 2] = [
        ("grass", || made_of(SoilAsset::GRASS.into())),
        ("paint", || made_of(Color::RED.into())),
    ];
    walk(|| made_of(SoilAsset::ROCK.into()), &saves, 3, 0.5)
}

/// Every part of a look, by a lamp at night, which is what most of them work on.
pub(super) fn look() -> Outcome {
    fn lamplit(look: Look) -> Game {
        yard(look, |scene| {
            scene.sky(Sky::night());
            scene.on_enter(|mut entities: Entities<'_>| {
                let lamp = Light3d::point(Color::rgb(1.0, 0.7, 0.4), 9).lumens(1600);
                entities.spawn((Transform3d::at(1.6, 2.2, 1.4), lamp));
            });
        })
    }
    let saves: [Saved; 4] = [
        ("no lamps", || lamplit(Look::plain().lamps(0))),
        ("a lamp's shadow", || {
            lamplit(Look::plain().lamp_shadows(true))
        }),
        ("smooth edges and a glow", || {
            lamplit(Look::plain().edges(Edges::Smooth).bloom(8.0))
        }),
        ("everything", || lamplit(Look::standard().exposure(0.5))),
    ];
    walk(|| lamplit(Look::plain()), &saves, 6, 1.0)
}

/// A square under a dark sky with one light, in 2D.
fn fill_square(mut entities: Entities<'_>) {
    let square = Shape2d::rect(4, 4).color(Color::rgb(0.6, 0.1, 0.05));
    entities.spawn((Transform2d::at(0, 0), square));
    entities.spawn((
        Transform2d::at(1, 1),
        Light2d::point(Color::rgb(1.0, 0.7, 0.4), 4),
    ));
}
fn square(lighting: Option<Lighting2d>) -> Game {
    Game::new("Square").scene(move |scene: &mut Scene| {
        scene.background(Color::rgb(0.4, 0.4, 0.4));
        scene.camera(Camera2d::fit(16.0, 9.0));
        if let Some(lighting) = lighting {
            scene.lighting(lighting);
        }
        scene.on_enter(fill_square);
    })
}

pub(super) fn flat() -> Outcome {
    let saves: [Saved; 3] = [
        ("a dark scene", || {
            square(Some(Lighting2d::ambient(Color::NIGHT)))
        }),
        ("sharp light", || {
            square(Some(Lighting2d::ambient(Color::NIGHT).sharp()))
        }),
        ("room for no light", || {
            square(Some(Lighting2d::ambient(Color::NIGHT).lights(0)))
        }),
    ];
    walk(|| square(None), &saves, 2, 0.1)
}

fn together(flat: bool) -> Game {
    let game = Game::new("Together");
    let game = if flat { game } else { game.look(Look::plain()) };
    game.local_players(LocalPlayers::up_to(2))
        .scene(move |scene: &mut Scene| {
            if flat {
                scene.players().spawn(|| (Transform2d::at(0, 0),));
            } else {
                scene.players().spawn(|| (Transform3d::ORIGIN,));
            }
            scene.split(Split::per_player());
            if flat {
                scene.camera(Camera2d::fit(8.0, 8.0));
                scene.on_enter(|mut entities: Entities<'_>| {
                    for (x, color) in [(0, Color::RED), (20, Color::BLUE)] {
                        entities.spawn((Transform2d::at(x, 0), Shape2d::rect(4, 4).color(color)));
                    }
                });
                scene.each_frame(|me: Me, mut camera: Screen<'_, Camera2d>| {
                    *camera = Camera2d::fit(8.0, 8.0)
                        .centered_on(vec2(if me.player() == Player::FIRST { 0 } else { 20 }, 0));
                });
            } else {
                scene.camera(Camera3d::looking_at([0.0, 3.0, 7.0], [0.0, 0.0, 0.0]).fov(50.0));
                scene.on_enter(|mut level: LevelMut3d<'_>| {
                    for (x, color) in [(0, Color::RED), (20, Color::BLUE)] {
                        let block = Model::cuboid(3, 3, 1).material(color);
                        level.add(block, vec3(x, 0, 0), Layer::new("block"));
                    }
                });
                scene.each_frame(|me: Me, mut camera: Screen<'_, Camera3d>| {
                    let x = if me.player() == Player::FIRST {
                        0.0
                    } else {
                        20.0
                    };
                    *camera = Camera3d::looking_at([x, 3.0, 7.0], [x, 0.0, 0.0]).fov(50.0);
                });
            }
        })
}

// Two viewers at the exact same camera. One sees a dressed red body
// brought into view, and the other sees the blue wall behind that body.
fn first_person() -> Game {
    Game::new("In the same place")
        .look(Look::plain())
        .local_players(LocalPlayers::up_to(2))
        .scene(|scene: &mut Scene| {
            scene.players().spawn(|| (Transform3d::ORIGIN,));
            scene.split(Split::per_player());
            scene.camera(Camera3d::looking_at([0.0, 0.0, 7.0], [0.0, 0.0, 0.0]).fov(50.0));
            scene.on_enter(|mut level: LevelMut3d<'_>, mut entities: Entities<'_>| {
                level.add(
                    Model::cuboid(5, 5, 1).material(Color::BLUE),
                    vec3(0, 0, -2),
                    Layer::new("wall"),
                );
                entities.spawn((
                    Transform3d::ORIGIN,
                    Model::capsule(1, 3).material(Color::RED),
                ));
            });
            scene.each_frame(
                |me: Me, bodies: Query<'_, Entity, With<Model>>, mut shown: Shown<'_, Model>| {
                    for body in &bodies {
                        let mut look = shown.of(body);
                        if me.player() == Player::FIRST {
                            look.offset([0.25, 0.0, 0.0]);
                        } else {
                            look.hide_from_own_eyes();
                        }
                    }
                },
            );
        })
}

pub(super) fn split() -> Outcome {
    let opened = device()?;
    for (scene, setup) in [
        ("sprites", together(true)),
        ("cameras", together(false)),
        ("dressed", first_person()),
    ] {
        let mut game = setup.test()?;
        for down in [true, false] {
            game.screen().key(Key::D, down);
            game.step()?;
            game.screen().advance(seconds(0.016))?;
        }
        let pad = game.plug_in_pad();
        for button in [Pad::START, Pad::SOUTH] {
            game.pad(pad).press(button);
            game.step()?;
            game.screen().advance(seconds(0.016))?;
        }
        assert_eq!(game.players().count(), 2);
        let mut host = Offscreen::new(
            LiveHost::new(game, Assets::default(), None)?.offscreen(),
            &opened.device,
            &opened.capabilities,
            &opened.queue,
            EXTENT,
        )?;
        host.enable_capture(1)?;
        let mut stage = Stage { host, pictures: 0 };
        let pixels = stage.picture(3)?;
        let [left, right] = [48, 144].map(|x| pixels[54 * 192 + x]);
        assert!(
            left[0] > left[2] && right[2] > right[0],
            "scene {scene} left {left:?} right {right:?}"
        );
    }
    Ok(())
}

pub(super) fn idle() -> Outcome {
    let opened = device()?;
    for clock in 0..3 {
        let game = Game::new("Paused").scene(move |scene: &mut Scene| {
            scene.camera(Camera2d::fit(16.0, 9.0));
            scene.each_frame(move |frame: Frame<'_>| {
                let _ = match clock {
                    1 => frame.seconds(),
                    2 => frame.dt(),
                    _ => frame.in_scene(),
                };
            });
        });
        let mut game = game.test()?;
        game.pause();
        let mut off = Offscreen::new(
            LiveHost::new(game, Assets::default(), None)?.offscreen(),
            &opened.device,
            &opened.capabilities,
            &opened.queue,
            EXTENT,
        )?;
        let step = Duration::from_millis(20);
        for picture in 1..=4 {
            off.wait_for_slot()?;
            assert!(off.step_at(step * picture)?.submitted);
        }
        let host = off.host_mut();
        let prior = host.last_submission();
        {
            let frame = host.advance(step * 5)?;
            assert!(!frame.can_sleep(true));
            assert_eq!(frame.can_sleep(false), clock == 0, "clock {clock}");
            let report = frame.skip()?;
            assert!(!report.submitted && !report.dropped_view);
        }
        assert_eq!(host.last_submission(), prior);
        host.world()
            .input
            .pending()
            .push(super::super::DeviceEvent::Key(Key::D, true));
        let frame = host.advance(step * 6)?;
        assert!(!frame.can_sleep(false));
        frame.skip()?;
    }
    Ok(())
}

pub(super) fn shader_slots() -> Outcome {
    #[derive(Scene)]
    struct Other;
    let build = |second: &'static str| {
        Game::new("Shade")
            .scene(|scene: &mut Scene| {
                scene.camera(Camera2d::fit(16.0, 9.0));
                scene.shader(ShaderAsset::new("tint"));
            })
            .scene(move |scene: &mut Scene<Other>| {
                scene.camera(Camera2d::fit(16.0, 9.0));
                scene.shader(ShaderAsset::new(second));
            })
    };
    let opened = device()?;
    let text = "fn shade_sprite(s:SpriteSample)->vec4f {return s.color;}";
    let mut assets = Assets::default();
    assets.shaders.insert("tint".to_owned(), text.to_owned());
    let mut host = Offscreen::new(
        LiveHost::new(build("tint").test()?, assets, None)?.offscreen(),
        &opened.device,
        &opened.capabilities,
        &opened.queue,
        EXTENT,
    )?;
    let newer = "fn shade_sprite(s:SpriteSample)->vec4f {return s.color * 0.9;}";
    let mut next = Assets::default();
    next.shaders.insert("tint".to_owned(), newer.to_owned());
    next.shaders.insert("spare".to_owned(), text.to_owned());
    let mut link = crate::dev::Connection::new(thrum_link::Link::default());
    link.pending_shader = Some((17, next.shaders.clone()));
    *host.host().source().game.borrow_mut().tools.link_mut() = Some(Box::new(link));
    for _ in 0..10 {
        super::super::shaders::apply(host.host_mut());
        if host.host().source().assets.pending_shader.is_none() {
            break;
        }
        opened.device.poll(wgpu::PollType::wait_indefinitely())?;
    }
    let prepared = &host.host().source().assets;
    assert_eq!(prepared.catalog.shaders["tint"], newer);
    assert!(!prepared.catalog.shaders.contains_key("spare"));
    assert_eq!(prepared.shader_names, ["tint"]);
    let running = &host.host().source().game;
    let handoff = running.borrow_mut().take_code_handoff()?;
    let (mut game, outcome) = content::start(&running.borrow_mut(), build("spare"), handoff)?;
    assert!(outcome.kept_world);
    game.session.services_mut().hosted = true;
    next.keep_shaders(&game);
    install_program(host.host_mut(), game, next, true)?;
    assert_eq!(host.host().source().assets.shader_names, ["spare", "tint"]);
    assert!(host.step_at(Duration::from_millis(16))?.submitted);
    Ok(())
}

pub(super) fn rejected_assembly() -> Outcome {
    fn program(dark: bool) -> Game {
        square(dark.then(|| Lighting2d::ambient(Color::NIGHT))).add(crate::RulesModule::declared(
            module_path!(),
            "crate::game::play::hosted::light_saves_tests::metal",
            Some("reload-scene"),
            None,
            (None, None, "thrum", None),
        ))
    }
    let opened = device()?;
    // Even before the first display, a scene larger than any device allowance
    // must return a frame error without asking the GPU for the texture.
    let mut cold = LiveHost::new(program(false).test()?, Assets::default(), None)?.offscreen();
    let gpu = thrum_app::Gpu {
        device: &opened.device,
        queue: &opened.queue,
        capabilities: &opened.capabilities,
        surface: thrum_render::present::SurfaceProfile {
            format: wgpu::TextureFormat::Bgra8UnormSrgb,
            extent: [u32::MAX; 2],
        },
    };
    assert!(matches!(
        pollster::block_on(thrum_app::Game::prepare(&mut cold, gpu, Box::new(|| {}))),
        Err(thrum_app::GameError::Frame(
            thrum_render::runtime::FrameError::InvalidState(
                "scene exceeds the available device memory"
            )
        ))
    ));
    let mut stage = Stage::new(&opened, program(false))?;
    let old_picture = stage.picture(2)?;
    let host = stage.host.host_mut();
    let (definition, digest, mut next) = {
        let mut current = host.source().game.borrow_mut();
        current.start_recording()?;
        let mut link = crate::dev::Connection::new(thrum_link::Link::default());
        link.pending_go = Some((23, 700));
        *current.tools.link_mut() = Some(Box::new(link));
        let handoff = current.take_code_handoff()?;
        let (next, _) = content::start(&current, program(true), handoff)?;
        (
            std::sync::Arc::clone(&current.definition),
            current.digest(),
            next,
        )
    };
    next.session.services_mut().hosted = true;
    // Admit the new scene only after parking the old targets. Force a late
    // rejection, then compare the old recording, session and actual pixels.
    let budget = super::super::prepare::SceneRequirements::of(&next, &Assets::default())?
        .budget(&next, host.scene_extent());
    let refused = super::super::reload::install_checked(
        host,
        next,
        Assets::default(),
        false,
        Some(budget.estimated - 1),
        |candidate| {
            assert!(!std::sync::Arc::ptr_eq(
                &candidate.source().game.borrow_mut().definition,
                &definition
            ));
            Err(super::super::rejected(
                "a pipeline was rejected after preparing the candidate",
            ))
        },
    );
    assert!(
        refused
            .expect_err("fault-injected pipeline")
            .to_string()
            .contains("a pipeline was rejected")
    );
    assert_eq!(host.source().reload_generation, 0);
    {
        let mut current = host.source().game.borrow_mut();
        assert_eq!(current.digest(), digest);
        assert!(std::sync::Arc::ptr_eq(&definition, &current.definition));
        assert_eq!(
            current
                .tools
                .link_mut()
                .as_mut()
                .expect("old connection")
                .pending_go
                .take(),
            Some((23, 700))
        );
        assert!(current.finish_recording().is_some());
    }
    let unchanged = stage.picture(1)?;
    assert_eq!(old_picture, unchanged);
    stage.save(program(true))?;
    assert_eq!(stage.host.host().source().reload_generation, 1);
    let new_picture = stage.picture(2)?;
    assert!(apart(&unchanged, &new_picture) > 0.1);
    Ok(())
}

/// Keep a real tick on the rules lane while two later pictures finish on
/// Metal. The primary and every secondary must keep reading the old page.
pub(super) fn working() -> Outcome {
    use super::super::rules::{Pace, RulesWorker};
    use std::sync::{Arc, Mutex, mpsc};
    use thrum_app::InlineWorld;
    use thrum_render::runtime::FrameWorld;

    #[derive(Resource)]
    struct Count(u32);

    let opened = device()?;
    let (begin, begun) = mpsc::channel();
    let (go, gate) = mpsc::channel();
    let gate = Arc::new(Mutex::new(gate));
    let observed = Arc::new(Mutex::new(Vec::new()));
    let record = Arc::clone(&observed);
    let game = Game::new("In flight")
        .resource(Count(0))
        .scene(move |scene: &mut Scene| {
            scene.camera(Camera2d::fit(16.0, 9.0));
            let begin = begin.clone();
            let gate = Arc::clone(&gate);
            scene.rules(move |mut count: ResMut<'_, Count>| {
                count.0 += 1;
                if count.0 == 1 {
                    begin
                        .send(std::thread::current().name().map(str::to_owned))
                        .expect("host awaits this tick");
                    // Dropping the host after any failed assertion releases the sender.
                    let _ = gate
                        .lock()
                        .expect("test gate")
                        .recv_timeout(Duration::from_secs(30));
                }
            });
            let record = Arc::clone(&record);
            scene.each_frame(move |count: Res<'_, Count>| {
                record.lock().expect("tick samples").push(count.0);
            });
        });
    let mut off = Offscreen::new(
        LiveHost::new(game.test()?, Assets::default(), None)?.offscreen(),
        &opened.device,
        &opened.capabilities,
        &opened.queue,
        EXTENT,
    )?;
    off.host_mut().world_mut().pace = Pace::Threaded(Box::new(RulesWorker::open()?));
    for millis in [0, 17] {
        off.wait_for_slot()?;
        assert!(off.step_at(Duration::from_millis(millis))?.submitted);
    }
    assert_eq!(
        begun.recv_timeout(Duration::from_secs(10))?.as_deref(),
        Some("thrum-rules")
    );
    for millis in [18, 19] {
        off.wait_for_slot()?;
        assert!(off.step_at(Duration::from_millis(millis))?.submitted);
        assert_eq!(off.host().world().source().tick, 0);
    }
    assert_eq!(*observed.lock().expect("tick samples"), [0; 4]);
    off.host_mut().world_mut().pause()?;
    off.host_mut()
        .world_mut()
        .resume(Duration::from_millis(20))?;
    go.send(())?;
    for _ in 0..100 {
        off.wait_for_slot()?;
        off.step_at(Duration::from_millis(20))?;
        if off.host().world().source().tick == 1 {
            break;
        }
    }
    assert_eq!(off.host().world().source().tick, 1);
    let pictures = observed.lock().expect("tick samples");
    assert_eq!(pictures.last(), Some(&1));
    assert!(
        pictures[..pictures.len() - 1]
            .iter()
            .all(|count| *count == 0)
    );
    Ok(())
}

fn guard_room(turn: std::sync::Arc<std::sync::atomic::AtomicUsize>, mirror: bool) -> Game {
    const GATE: ViewName = ViewName::new("gate");
    Game::new("Guard room")
        .look(Look::plain())
        .component::<View3d>()
        .scene(move |scene: &mut Scene| {
            scene.camera(Camera3d::looking_at([0.0, 0.0, 6.0], [0.0; 3]).fov(50.0));
            scene.on_enter(move |mut entities: Entities<'_>| {
                let view = View3d::new(GATE).size(128, 72);
                let (camera, glass) = if mirror {
                    (
                        view.every(Seconds::ZERO).mirrored(),
                        Material::window_onto(GATE),
                    )
                } else {
                    (view.every(seconds(0.10)), Material::monitor(GATE))
                };
                entities.spawn((Transform3d::at(24, 0, 4), camera));
                entities.spawn((Transform3d::ORIGIN, Model::cuboid(5, 3, 1).material(glass)));
                for (x, color) in [(22, Color::RED), (26, Color::BLUE)] {
                    let model = Model::cuboid(4, 6, 1).material(color);
                    entities.spawn((Transform3d::at(x, 0, 0), model));
                }
            });
            scene.each_frame(move |mut camera: Screen<'_, Camera3d>| {
                let n = turn.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let x = if (2..=3).contains(&n) { -20.0 } else { 0.0 };
                *camera = Camera3d::looking_at([x, 0.0, 6.0], [x, 0.0, 0.0]).fov(50.0);
            });
        })
}

pub(super) fn monitor() -> Outcome {
    let opened = device()?;
    let mut before = None;
    for mirror in [false, true] {
        let turn = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let mut stage = Stage::new(&opened, guard_room(std::sync::Arc::clone(&turn), mirror))?;
        let first = stage.picture(1)?;
        let last = |stage: &Stage| {
            stage
                .host
                .host()
                .camera_view(0)
                .and_then(thrum_render::runtime::RenderView::last_submitted_frame_id)
                .expect("camera submitted")
        };
        let start = last(&stage);
        let sample = |pixels: &[[u8; 4]], x: usize| pixels[54 * 192 + x];
        let (left, right) = (sample(&first, 76), sample(&first, 116));
        let red = |[r, _, b, _]: [u8; 4]| i16::from(r) - i16::from(b);
        assert!(
            red(left).abs() > 48
                && red(right).abs() > 48
                && red(left).signum() != red(right).signum(),
            "the only colour comes through the screen, mirror={mirror}, {left:?} and {right:?}"
        );
        if let Some(previous) = before {
            assert_ne!(red(left) > 0, previous);
        }
        before = Some(red(left) > 0);
        stage.picture(1)?;
        let visible = last(&stage);
        assert_eq!(visible > start, mirror);
        stage.picture(2)?;
        assert_eq!(last(&stage), visible);
        stage.picture(3)?;
        assert!(last(&stage) > visible);
        assert_eq!(turn.load(std::sync::atomic::Ordering::Relaxed), 7);
    }
    Ok(())
}
