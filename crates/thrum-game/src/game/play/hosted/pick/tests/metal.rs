use std::{
    io::{BufRead as _, BufReader, Write as _},
    net::{TcpListener, TcpStream},
    time::Duration,
};

use serde_json::{Value, json};
use thrum_app::offscreen::Offscreen;
use thrum_render::{
    capabilities::{DeviceRecipe, OpenedDevice},
    history::RenderViewId,
};

use thrum_ui::{Contact, Event};

use super::super::super::{
    content, live::LiveHost, reload::install_program, sprite_looks_tests::cooked,
};
use crate::{TestGame, game::assets::Assets, prelude::*, test_id};

pub(super) type Outcome<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;

const EXTENT: [u32; 2] = [320, 180];
const FILE: &str = file!();

/// The line this is written on, as an answer gives it.
macro_rules! here {
    () => {
        line!()
    };
}

/// A game with a tool at its link, whose pictures are drawn off the screen.
struct Shown {
    host: Offscreen<LiveHost>,
    tool: BufReader<TcpStream>,
    now: Duration,
    asked: u64,
    /// What the game said that nobody asked for just now.
    heard: Vec<Value>,
}

impl Shown {
    /// What the game hands to the one that a save has made of it.
    fn handoff(&self) -> Outcome<String> {
        let source = self.host.host().source();
        let handoff = source.game.borrow_mut().take_code_handoff()?;
        Ok(serde_json::to_string(&handoff)?)
    }

    fn new(game: TestGame, device: &OpenedDevice) -> Outcome<Self> {
        Self::with(game, cooked()?, device)
    }

    fn with(game: TestGame, assets: Assets, device: &OpenedDevice) -> Outcome<Self> {
        Self::open(game, assets, device, false)
    }

    fn open(
        mut game: TestGame,
        assets: Assets,
        device: &OpenedDevice,
        inspector: bool,
    ) -> Outcome<Self> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        game.__dev_connect(listener.local_addr()?)?;
        let (tool, _) = listener.accept()?;
        tool.set_read_timeout(Some(Duration::from_millis(1)))?;
        let store = assets.store.clone().map(Into::into);
        let live = LiveHost::new(game, assets, store)?;
        let host = Offscreen::new(
            if inspector { live.inspector() } else { live },
            &device.device,
            &device.capabilities,
            &device.queue,
            EXTENT,
        )?;
        let expected = if inspector {
            RenderViewId::AGENT
        } else {
            RenderViewId::PRIMARY
        };
        assert_eq!(host.host().render_view().id(), expected);
        let mut shown = Self {
            host,
            tool: BufReader::new(tool),
            now: Duration::ZERO,
            asked: 0,
            heard: Vec::new(),
        };
        // Sheets, models and pipelines arrive over the first pictures.
        for _ in 0..12 {
            shown.picture()?;
        }
        Ok(shown)
    }

    fn draw(&mut self) -> Outcome {
        self.now += Duration::from_millis(25);
        assert!(self.host.step_at(self.now)?.submitted);
        Ok(())
    }

    fn picture(&mut self) -> Outcome {
        self.draw()?;
        super::super::super::super::mac::wait_frames(&mut self.host)?;
        self.host.completed()?;
        if let Some(pixel) = self.host.host().world().asked_pixel() {
            let digest = self.host.host().world().digest();
            let view = self.host.host().render_view();
            let before = view.last_submitted_frame_id();
            let inspector = view.id() == RenderViewId::AGENT;
            pixel.answer(&mut self.host, self.now)?;
            let after = self.host.host().render_view().last_submitted_frame_id();
            assert_eq!(
                before != after,
                inspector,
                "only the inspector drew extra pictures"
            );
            assert_eq!(
                self.host.host().world().digest(),
                digest,
                "the world stayed held"
            );
        }
        loop {
            let mut line = String::new();
            match self.tool.read_line(&mut line) {
                Ok(0) => return Ok(()),
                Ok(_) => self.heard.push(serde_json::from_str(&line)?),
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => return Ok(()),
                Err(error) => return Err(error.into()),
            }
        }
    }

    /// Send a request, and draw until its answer is there.
    fn ask(&mut self, request: Value) -> Outcome<Value> {
        let asked = request.to_string();
        let id = self.send(request)?;
        self.answer(id)
            .map_err(|error| format!("{asked}: {error}").into())
    }

    fn send(&mut self, mut request: Value) -> Outcome<u64> {
        self.asked += 1;
        request["id"] = self.asked.into();
        writeln!(self.tool.get_mut(), "{request}")?;
        Ok(self.asked)
    }

    fn answer(&mut self, id: u64) -> Outcome<Value> {
        for _ in 0..60 {
            self.picture()?;
            let of = |message: &Value| {
                message["id"] == id && message["event"].is_null() && message["progress"].is_null()
            };
            if let Some(at) = self.heard.iter().position(of) {
                return Ok(self.heard.remove(at));
            }
        }
        Err("no answer".into())
    }

    fn offscreen_link(&self) {
        self.host
            .host()
            .source()
            .game
            .borrow_mut()
            .tools
            .link_mut()
            .as_mut()
            .expect("the tool")
            .offscreen_extent = Some(EXTENT);
    }

    /// Go on in the code of a save.
    fn save(&mut self, game: Game) -> Outcome {
        let host = self.host.host_mut();
        let running = &host.source().game;
        let handoff = running.borrow_mut().take_code_handoff()?;
        let (mut next, outcome) = content::start(&running.borrow_mut(), game, handoff)?;
        next.session.services_mut().hosted = true;
        Ok(install_program(
            host,
            next,
            Assets::default(),
            outcome.kept_world,
        )?)
    }

    fn pixel(&mut self, [x, y]: [u32; 2]) -> Outcome<Value> {
        let answer = self.ask(json!({"request": "pixel", "x": x, "y": y}))?;
        let answer = answer["result"]["identity"].clone();
        assert!(answer.is_object(), "[{x}, {y}]");
        Ok(answer)
    }

    /// What a pixel's things are, the front one first.
    fn things(&mut self, at: [u32; 2]) -> Outcome<Vec<Value>> {
        Ok(self.pixel(at)?["things"]
            .as_array()
            .cloned()
            .unwrap_or_default())
    }

    fn pointer(&mut self, event: Event<thrum_app::KeyCode>) -> Outcome {
        Ok(self.host.interface_input(event)?)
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

/// Whether a thing says it was made on a line of this file.
fn made_at(thing: &Value, line: u32) -> bool {
    let file = thing["made"]["file"].as_str();
    file.is_some_and(|file| FILE.ends_with(file)) && thing["made"]["line"] == line
}

#[derive(Content)]
struct Floor(Tilemap);

#[derive(Component)]
struct Mover;

const DOT: SpriteAsset = SpriteAsset::new("looks/dot");
const MOVER: u32 = here!() + 5;
const PANEL: u32 = here!() + 6;

fn enter_flat(floor: Content<'_, Floor>, mut level: LevelMut2d<'_>, mut entities: Entities<'_>) {
    level.add_tiles(&floor.get(test_id("floor")).0, vec2(-7, -4));
    entities.spawn((Transform2d::at(-4, -1), Mover, Sprite::new(DOT).layer(2)));
    let glass = Color::rgba(0.2, 0.4, 0.9, 0.5);
    entities.spawn((Transform2d::at(4, 2), Shape2d::rect(3, 2).color(glass)));
    entities.spawn((
        Transform2d::at(4, 2.5),
        Shape2d::rect(1, 1).color(Color::RED),
    ));
}

const RING: u32 = here!() + 3;
const SCORE: u32 = here!() + 4;
fn hud(mut draw: Draw2d<'_>, mut ui: Ui<'_>) {
    let _ = draw.ring(vec2(0, 0), 1.0).color(Color::WHITE);
    ui.top_left(|ui| {
        ui.title("Score 12");
    });
}

fn move_on(mut movers: Query<'_, &mut Transform2d, With<Mover>>) {
    for at in &mut movers {
        at.position.x = (at.position.x + num(0.05)).min(num(6.0));
    }
}

/// The pixel of a place of the 16 by 9 units that the 2D pictures show.
fn at(x: f32, y: f32) -> [u32; 2] {
    let pixels = [160.0 + x * 20.0, 90.0 - y * 20.0];
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a place in the picture"
    )]
    pixels.map(|axis| axis as u32)
}

fn flat_description() -> Game {
    Game::new("Flat")
        .component::<Mover>()
        .scene(|scene: &mut Scene| {
            scene.background(Color::BLACK);
            scene.camera(Camera2d::exactly(16.0, 9.0));
            scene.tiles(Tileset::new("looks").draws('#', "white"));
            scene.on_enter(enter_flat);
            scene.rules(move_on);
            scene.each_frame(hud);
        })
}

fn flat_game() -> crate::TestSetup {
    flat_description()
        .test_setup()
        .with_content("floor", Floor(Tilemap::from_rows(["###", "###"])))
}

/// Two pictures are asked for at once, and a save comes in as one of the next frames is under way. The
/// second has to wait for the first, whichever frame the save takes from it.
pub(super) fn saves() -> Outcome {
    let block = || {
        Game::new("Block").scene(|scene: &mut Scene| {
            scene.camera(Camera3d::default());
            scene.on_enter(|mut level: LevelMut3d<'_>| {
                level.add(Model::cuboid(1, 1, 1), vec3(0, 0, -5), LAID);
            });
        })
    };
    let opened = device()?;
    let mut shown = Shown::open(block().test()?, Assets::default(), &opened, true)?;
    shown.offscreen_link();
    for later in 0..4 {
        let asked = [(); 2].map(|()| shown.send(json!({"request": "picture"})));
        for _ in 0..later {
            shown.picture()?;
        }
        shown.draw()?;
        shown.save(block())?;
        assert_eq!(shown.host.host().render_view().id(), RenderViewId::AGENT);
        for id in asked {
            let answer = shown.answer(id?)?;
            assert!(answer["result"]["png"].is_string(), "{later}: {answer}");
        }
    }
    // A changed capacity forces a new renderer. The plain look still
    // exercises the omission and restoration without a temporal settling wait.
    let plain = || block().max_entities(64).look(Look::plain());
    shown.save(plain())?;
    let view = shown.host.host().render_view();
    assert_eq!(view.id(), RenderViewId::AGENT);
    assert_eq!(view.last_submitted_frame_id(), None);
    shown.ask(json!({"request": "pause"}))?;
    let light = || json!({"request": "pixel", "x": 160, "y": 90, "parts": true});
    let answer = shown.ask(light())?;
    let pixel = &answer["result"];
    assert!(pixel["identity"]["known"].is_boolean(), "{answer}");
    assert!(pixel["light"]["luminance"].is_number(), "{answer}");
    assert!(pixel["exposure"]["gain"].is_number(), "{answer}");
    assert!(pixel["drift"].is_number(), "{answer}");
    assert_eq!(shown.host.host().render_view().id(), RenderViewId::AGENT);
    drop(shown);

    // Link metadata alone cannot turn an ordinary display into an inspector.
    let mut player = Shown::with(plain().test()?, Assets::default(), &opened)?;
    player.offscreen_link();
    player.ask(json!({"request": "pause"}))?;
    let refused = player.ask(light())?;
    assert!(
        refused["error"]
            .as_str()
            .is_some_and(|why| why.contains("only the inspector")),
        "{refused}"
    );
    Ok(())
}

pub(super) fn flat() -> Outcome {
    let device = device()?;
    let mut shown = Shown::new(flat_game().start()?, &device)?;

    let tile = shown.things(at(-6.5, -3.5))?;
    assert_eq!(tile[0]["kind"], "tile", "{tile:?}");
    assert_eq!(tile[0]["cell"], json!([0, 1]), "{tile:?}");
    // The clear pane shows what it hides, and both name the line that spawned them.
    let pane = shown.things(at(4.2, 2.3))?;
    assert!(made_at(&pane[0], PANEL), "{pane:?}");
    assert!(made_at(&pane[1], PANEL + 1), "{pane:?}");
    assert_eq!([&pane[0]["kind"], &pane[1]["kind"]], ["shape", "shape"]);
    assert_eq!(pane[0]["shows"], 0.5);
    let ring = shown.things(at(1.0, 0.0))?;
    assert_eq!(ring[0]["shape"], "ring", "{ring:?}");
    assert!(made_at(&ring[0], RING), "{ring:?}");
    // The hole of the ring belongs to nothing but the background.
    let hole = shown.things(at(0.0, 0.0))?;
    assert!(
        hole.iter().all(|thing| thing["shape"] != "ring"),
        "{hole:?}"
    );

    // The sprite goes on, and is the one under the pixel where it was drawn.
    let mover = mover(&shown)?;
    let sprite = shown.things(at(mover.1, -1.0))?;
    assert_eq!(sprite[0]["kind"], "sprite", "{sprite:?}");
    assert_eq!(sprite[0]["asset"], "looks/dot");
    assert_eq!(sprite[0]["entity"], format!("{:032x}", mover.0.0));
    assert!(made_at(&sprite[0], MOVER), "{sprite:?}");

    // It is all known in the game that goes on with other code, and that the lines are old.
    let handoff = shown.handoff()?;
    let mut again = Shown::new(flat_game().__start_for_reload(&handoff)?.0, &device)?;
    assert_eq!(again.things(at(-6.5, -3.5))?, carried(&tile));
    let (_, x) = self::mover(&again)?;
    let sprite = again.things(at(x, -1.0))?;
    assert_eq!(sprite[0]["asset"], "looks/dot", "{sprite:?}");
    assert!(made_at(&sprite[0], MOVER), "{sprite:?}");
    assert_eq!(sprite[0]["made"]["before_reload"], true, "{sprite:?}");
    drop(again);

    the_score_and_a_mark(&mut shown)?;
    a_mark_is_looked_through(&mut shown)?;
    a_person_points(&mut shown)
}

/// What was there before a reload, as it is told after one: a frame function runs again, and what
/// stands in the world is from before.
fn carried(things: &[Value]) -> Vec<Value> {
    let mut things = things.to_vec();
    for thing in &mut things {
        if thing["made"].is_object() && thing["kind"] != "line" {
            thing["made"]["before_reload"] = true.into();
        }
    }
    things
}

/// The pixels under the letters and the frame of a mark, and under the words that say how to point,
/// answer as they do without them.
fn a_mark_is_looked_through(shown: &mut Shown) -> Outcome {
    let pane = at(5.2, 2.0);
    let look = |shown: &mut Shown, bounds: [f32; 4]| -> Outcome<Vec<Vec<Value>>> {
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a place in the picture"
        )]
        let [left, top, right, bottom] = bounds.map(|side| side as u32);
        let mut places: Vec<_> = (0..10)
            .map(|step| [left + 4 + step * 5, top - 12])
            .collect();
        places.extend([left - 1, left, right, right + 1].map(|x| [x, top.midpoint(bottom)]));
        places.extend((0..10).map(|step| [100 + step * 12, 6]));
        places.into_iter().map(|at| shown.things(at)).collect()
    };
    let [x, y] = pane;
    shown.ask(json!({"request": "pixel", "x": x, "y": y, "show": true}))?;
    let bounds = {
        let source = shown.host.host().source();
        let game = source.game.borrow_mut();
        let marks = &game.tools.link().expect("the tool").pointing.marks;
        marks[0].bounds.expect("a frame round the pane")
    };
    let watch = shown.ask(json!({"request": "watch_pointing"}))?["id"].clone();
    let under = look(shown, bounds)?;
    shown.ask(json!({"request": "stop", "subscription": watch}))?;
    shown.ask(json!({"request": "pixel", "show": true}))?;
    let without = look(shown, bounds)?;
    assert!(
        without.iter().all(|things| !things.is_empty()),
        "{without:?}"
    );
    assert_eq!(under, without);
    Ok(())
}

/// The sprite that goes across the picture, and how far it is.
fn mover(shown: &Shown) -> Outcome<(Entity, f32)> {
    let source = shown.host.host().source();
    let mover = |movers: Query<'_, (Entity, &Transform2d), With<Mover>>| {
        let (entity, at) = movers.iter().next().expect("the mover");
        (entity, at.position.x.f32())
    };
    Ok(source.game.borrow_mut().run(mover)?)
}

fn the_score_and_a_mark(shown: &mut Shown) -> Outcome {
    let mut score = None;
    'found: for y in (8..40).step_by(2) {
        for x in (8..60).step_by(4) {
            let things = shown.things([x, y])?;
            if things[0]["what"] == "title" {
                score = Some(([x, y], things));
                break 'found;
            }
        }
    }
    let (at, things) = score.expect("a letter of the title");
    assert_eq!(things[0]["text"], "Score 12", "{things:?}");
    assert!(made_at(&things[0], SCORE), "{things:?}");
    // A mark in the window is not what the next question finds.
    let [x, y] = at;
    shown.ask(json!({"request": "pixel", "x": x, "y": y, "show": true}))?;
    assert_eq!(shown.things(at)?, things);
    let source = shown.host.host().source();
    let game = source.game.borrow_mut();
    let marks = &game.tools.link().expect("the tool").pointing.marks;
    assert_eq!(marks.len(), 1);
    assert!(marks[0].bounds.is_some(), "{marks:?}");
    Ok(())
}

/// The person's pointer picks and does not play, and the tool can ask what it found.
fn a_person_points(shown: &mut Shown) -> Outcome {
    // By now it stands at the end of its way.
    let (_, x) = mover(shown)?;
    let watch = shown.ask(json!({"request": "watch_pointing"}))?["id"].clone();
    let [px, py] = at(x + 0.1, -1.0).map(f64::from);
    shown.pointer(Event::Hover([px, py]))?;
    for _ in 0..12 {
        shown.picture()?;
    }
    shown.pointer(Event::Press {
        contact: Contact::Pointer(0),
        position: Some([px, py]),
        intent: None,
    })?;
    for _ in 0..6 {
        shown.picture()?;
    }
    let told: Vec<_> = shown
        .heard
        .iter()
        .filter(|said| said["id"] == watch)
        .collect();
    let kind = |said: &Value| said["answer"]["things"][0]["kind"].clone();
    assert!(told.iter().any(|said| said["chosen"] == false), "{told:?}");
    let chosen = told.iter().find(|said| said["chosen"] == true);
    assert_eq!(
        chosen.map(|said| kind(said)),
        Some(json!("sprite")),
        "{told:?}"
    );
    let asked = shown.ask(json!({"request": "pixel"}))?;
    let asked = &asked["result"];
    assert_eq!(
        asked["chosen"]["things"][0]["asset"], "looks/dot",
        "{asked}"
    );
    assert_eq!(asked["pointing"], true, "{asked}");
    shown.ask(json!({"request": "stop", "subscription": watch}))?;
    assert_eq!(
        shown.ask(json!({"request": "pixel"}))?["result"]["pointing"],
        false
    );
    Ok(())
}

const POST_FILE: ModelAsset = ModelAsset::new("looks/post", [-0.5, 0.0, -0.5], [0.5, 2.0, 0.5]);
const LAID: Layer = Layer::new("laid");

const BALL: u32 = here!() + 2;
fn enter_solid(mut entities: Entities<'_>, mut level: LevelMut3d<'_>) {
    entities.spawn((
        Transform3d::at(-3, 1, 0),
        Model::sphere(1).material(Color::RED),
    ));
    let lamp = Light3d::point(Color::WHITE, 8).lumens(2_000);
    entities.spawn((Transform3d::at(-3, 3, 1), lamp));
    entities.spawn((Transform3d::ORIGIN, Model::new(POST_FILE)));
    level.add(Model::cuboid(1, 2, 1), vec3(3, 1, 0), LAID);
    level.place(Model::new(POST_FILE), vec3(5, 0, 0));
}

const GROUND: u32 = here!() + 5;
const TRACE: u32 = here!() + 7;
fn scene_solid(scene: &mut Scene) {
    scene.sky(Sky::clear().sun(50.0, 160.0));
    scene.camera(Camera3d::looking_at([0.0, 1.0, 10.0], [0.0, 1.0, 0.0]).fov(40.0));
    scene.ground(Ground::flat().material(Color::GREEN));
    scene.on_enter(enter_solid);
    scene.each_frame(|mut draw: Draw3d<'_>| {
        draw.line([-2.0, 2.6, 0.5], [2.0, 2.6, 0.5]).width(0.2);
    });
}

/// The pixel of a place before the camera of `scene_solid`.
fn seen(x: f32, y: f32, z: f32) -> [u32; 2] {
    let scale = 90.0 / 20.0_f32.to_radians().tan() / (10.0 - z);
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a place in the picture"
    )]
    [160.0 + x * scale, 90.0 - (y - 1.0) * scale].map(|axis| axis as u32)
}

const PLANTED: u32 = here!() + 3;
fn plant(mut level: LevelMut3d<'_>) {
    level.load(&Terrain::flat(64), LAID);
    level.plant(Plants::of(Model::cone(2, 6)).apart(12));
}
const FILE_PLANTED: u32 = here!() + 3;
fn plant_a_file(mut level: LevelMut3d<'_>) {
    level.load(&Terrain::flat(64), LAID);
    level.plant(Plants::of(Model::new(POST_FILE).height(6)).apart(12));
}

/// A tree of a wood is named by the line that planted it, whether a shape or a maker's own file.
pub(super) fn wood() -> Outcome {
    // A game's generated catalog does this when it lists a model.
    crate::__derive::link_models();
    let seen_from_above = |scene: &mut Scene| {
        scene.camera(Camera3d::looking_at([0.0, 60.0, 0.1], [0.0, 0.0, 0.0]).fov(60.0));
    };
    let shapes = Game::new("Wood").scene(move |scene: &mut Scene| {
        seen_from_above(scene);
        scene.on_enter(plant);
    });
    names_a_tree(shapes, "shape", "cone", PLANTED)?;
    let files = Game::new("Wood").scene(move |scene: &mut Scene| {
        seen_from_above(scene);
        scene.on_enter(plant_a_file);
    });
    names_a_tree(files, "asset", "looks/post", FILE_PLANTED)
}

fn names_a_tree(game: Game, of: &str, name: &str, line: u32) -> Outcome {
    let game = game.test()?;
    let near = |at: &&Transform3d| at.position.x.f32().hypot(at.position.z.f32());
    let mut woods = game.session.world().state().environment.level3d.woods();
    let (_, wood) = woods.next().ok_or("no wood")?;
    let place = wood
        .places()
        .iter()
        .min_by(|a, b| near(a).total_cmp(&near(b)));
    let place = place.ok_or("no tree")?.position.f32();
    drop(woods);
    // From 60 m over it, half way up the tree.
    let scale = 90.0 / 30.0_f32.to_radians().tan() / 57.0;
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a place in the picture"
    )]
    let pixel = [160.0 + place[0] * scale, 90.0 + place[2] * scale].map(|axis| axis as u32);
    let things = Shown::new(game, &device()?)?.things(pixel)?;
    let tree = &things[0];
    assert_eq!(tree["kind"], "plant", "{things:?}");
    assert_eq!(tree[of], name, "{things:?}");
    assert!(made_at(tree, line), "{things:?}");
    assert!(
        tree["box"].is_array() && tree["piece"].is_u64(),
        "{things:?}"
    );
    Ok(())
}

pub(super) fn solid() -> Outcome {
    // A game's generated catalog does this when it lists a model.
    crate::__derive::link_models();
    let game = Game::new("Solid").scene(scene_solid).test()?;
    let device = device()?;
    let mut shown = Shown::new(game, &device)?;
    let sky = shown.things([160, 3])?;
    assert_eq!(sky[0]["kind"], "sky", "{sky:?}");
    let ground = shown.things([160, 178])?;
    assert_eq!(ground[0]["kind"], "ground", "{ground:?}");
    assert!(made_at(&ground[0], GROUND), "{ground:?}");

    let ball = shown.pixel(seen(-3.0, 1.0, 0.0))?;
    let front = &ball["things"][0];
    assert_eq!(front["shape"], "sphere", "{ball}");
    assert!(made_at(front, BALL), "{ball}");
    assert_eq!(ball["lit_by"][0]["kind"], "lamp", "{ball}");
    // The front of the ball is a radius nearer than its middle.
    let z = ball["at"][2].as_f64().expect("a place");
    assert!((z - 1.0).abs() < 0.1, "{ball}");

    // Each mesh of a model is a thing of its own, with a frame round the whole.
    for (y, part) in [(0.5, 0), (1.5, 1)] {
        let post = shown.things(seen(0.0, y, 0.5))?;
        assert_eq!(post[0]["asset"], "looks/post", "{post:?}");
        assert_eq!(post[0]["part"], part, "{post:?}");
        assert!(made_at(&post[0], BALL + 6), "{post:?}");
    }
    let block = shown.things(seen(3.0, 1.0, 0.5))?;
    assert_eq!(block[0]["shape"], "cuboid", "{block:?}");
    assert!(made_at(&block[0], BALL + 7), "{block:?}");
    let laid = shown.things(seen(5.0, 1.0, 0.5))?;
    assert_eq!(laid[0]["asset"], "looks/post", "{laid:?}");
    assert!(made_at(&laid[0], BALL + 8), "{laid:?}");
    let line = shown.things(seen(1.0, 2.6, 0.5))?;
    assert_eq!(line[0]["kind"], "line", "{line:?}");
    assert!(made_at(&line[0], TRACE), "{line:?}");

    // A paused game answers as a running one does.
    shown.ask(json!({"request": "pause"}))?;
    let held = shown.pixel(seen(-3.0, 1.0, 0.0))?;
    assert_eq!(held["things"][0]["entity"], front["entity"], "{held}");
    assert!(held["note"].is_null(), "{held}");
    let refused = shown.ask(json!({"request": "pixel", "x": 4_000, "y": 2}))?;
    let refused = refused["error"].as_str().unwrap_or_default();
    assert!(refused.contains("320"), "{refused}");

    // A lens that bows the picture outward shows the post farther out than it stands.
    let bent = |scene: &mut Scene| {
        scene_solid(scene);
        scene.lens(Lens::clean().bend(1.0));
    };
    let beside = [307, 90];
    let through = shown.things(beside)?;
    assert_eq!(through[0]["kind"], "ground", "{through:?}");
    // A save of the scene bent it, in a world that goes on: what stands there is known as before, and
    // that its lines are old.
    let middle = seen(0.0, 0.5, 0.5);
    let post = shown.things(middle)?;
    let handoff = shown.handoff()?;
    let game = Game::new("Solid").scene(bent);
    let mut shown = Shown::new(game.__start_for_reload(&handoff)?.0, &device)?;
    let after = shown.things(middle)?;
    for field in ["entity", "asset", "part"] {
        assert_eq!(after[0][field], post[0][field], "{after:?}");
    }
    let through = shown.things(beside)?;
    assert_eq!(through[0]["asset"], "looks/post", "{through:?}");
    for (thing, line) in [(&after[0], BALL + 6), (&through[0], BALL + 8)] {
        assert!(made_at(thing, line), "{thing}");
        assert_eq!(thing["made"]["before_reload"], true, "{thing}");
    }
    let right = through[0]["box"][2].as_f64().expect("a box");
    assert!((307.0..320.0).contains(&right), "{through:?}");
    Ok(())
}

pub(super) fn pick_identity() -> Outcome {
    use thrum_render::runtime::SceneSource as _;

    let device = device()?;
    let game = flat_description()
        .scene(|scene: &mut Scene<AfterPick>| scene.camera(Camera2d::exactly(8.0, 4.5)))
        .test_setup()
        .with_content("floor", Floor(Tilemap::from_rows(["###", "###"])));
    let mut shown = Shown::new(game.start()?, &device)?;
    let source = shown.host.host_mut().source_mut();
    let by = crate::dev::pointing::Asker::Person { pressed: true };
    assert!(
        source
            .game
            .borrow_mut()
            .tools
            .link_mut()
            .as_mut()
            .unwrap()
            .pointing
            .ask(at(1.0, 0.0), by)
    );
    let ask = source.pick_asked().expect("pixel of a completed frame");
    assert!(source.asked.is_none(), "no pane has claimed the request");
    let _rows = source.pick_view(ask, EXTENT);
    assert!(source.asked.is_some());
    let refused = || Err(thrum_render::error::RenderError::TargetExtent);
    assert!(
        source
            .answer_pick(ask.id.wrapping_add(1), refused())
            .is_some()
    );
    assert!(
        source.asked.is_some(),
        "a late answer consumed the current names"
    );
    assert!(source.answer_pick(ask.id, refused()).is_none());
    assert!(source.asked.is_none());
    held_across_a_scene_change(&mut shown, ask.id)
}

#[derive(Scene)]
struct AfterPick;

fn leases(game: &TestGame) -> [usize; 2] {
    use std::sync::Arc;
    let current = game.published_view().presentation.published().current();
    [
        Arc::strong_count(&current.page),
        Arc::strong_count(&current.context),
    ]
}

/// Hold a successful reply across several real pictures. Supply the two
/// rows directly so driver completion speed cannot shorten the interval.
fn held_across_a_scene_change(shown: &mut Shown, retired: u64) -> Outcome {
    use thrum_render::{
        pick::{Picked, PickedThing, Thing},
        runtime::SceneSource as _,
    };
    let (entity, x) = mover(shown)?;
    let source = shown.host.host_mut().source_mut();
    let (stamp, sprite, tile) = {
        let game = source.game.borrow_mut();
        let view = game.published_view();
        let handle = view
            .presentation
            .published()
            .slots()
            .handle(entity.stable())
            .expect("mover");
        let slots = source.retained.borrow().slots_of(handle.slot);
        // Shapes, then cooked sprites, then the tiles of the one floor.
        let tile = 2 * u32::try_from(view.page().slot_capacity())?;
        (
            super::super::super::published_source(view.page()),
            slots[1],
            tile,
        )
    };
    let by = crate::dev::pointing::Asker::Person { pressed: true };
    assert!(
        source
            .game
            .borrow_mut()
            .tools
            .link_mut()
            .as_mut()
            .expect("tool")
            .pointing
            .ask(at(x, -1.0), by)
    );
    let ask = source.pick_asked().expect("the next question");
    let before = leases(&source.game.borrow_mut());
    let _rows = source.pick_view(ask, EXTENT);
    assert!(source.asked.is_some());
    assert_eq!(
        leases(&source.game.borrow_mut()),
        before,
        "the inspector retained a publication"
    );
    let picked = Picked {
        ask,
        source: stamp,
        submission: 1,
        extent: EXTENT,
        things: [sprite, tile]
            .map(|row| PickedThing {
                thing: Thing::Sprite(row),
                covers: 1.0,
                shows: 1.0,
                light: 1.0,
                bounds: None,
            })
            .into(),
        at: None,
        cut: false,
    };
    let mut late = picked.clone();
    late.ask.id = retired;
    assert!(source.answer_pick(retired, Ok(late.clone())).is_some());
    assert!(source.answer_pick(ask.id, Ok(late)).is_some());
    let mut wrong_branch = picked.clone();
    wrong_branch.source.timeline = stamp.timeline.wrapping_add(1);
    assert!(source.answer_pick(ask.id, Ok(wrong_branch)).is_some());
    assert!(source.asked.is_some());
    source.game.borrow_mut().go_to(AfterPick)?;
    for _ in 0..8 {
        shown.picture()?;
    }

    let source = shown.host.host_mut().source_mut();
    {
        let mut game = source.game.borrow_mut();
        assert!(game.in_scene::<AfterPick>());
        assert!(!game.alive(entity));
        assert!(game.published_view().page().id().tick > stamp.tick);
        game.tools
            .link_mut()
            .as_mut()
            .expect("tool")
            .pointing
            .turn(Some(1));
    }
    assert!(source.answer_pick(ask.id, Ok(picked)).is_none());
    assert!(source.asked.is_none());
    let game = source.game.borrow_mut();
    let pointing = &game.tools.link().expect("tool").pointing;
    let read = pointing.read();
    let chosen = &read["chosen"];
    assert_eq!(chosen["tick"], stamp.tick);
    let front = &chosen["things"][0];
    assert_eq!(front["entity"], format!("{:032x}", entity.0));
    assert_eq!(front["asset"], "looks/dot");
    assert_eq!(front["gone"], true);
    assert!(
        pointing
            .marks
            .iter()
            .all(|mark| mark.entity != Some(entity)),
        "a retired entity received a mark"
    );
    let floor = &chosen["things"][1];
    assert_eq!(floor["kind"], "tile");
    assert_eq!(floor["asset"], "looks/white");
    Ok(())
}
