use super::stone::{StoneStart, Stones};
use super::{Body, BodyStep, Hull, advance_fleet, draw::Draw, fallback};
use crate::island::Wind;
use glam::DVec3;
use std::{
    error::Error,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use thrum_scene_kit::sky::{Camera, ContentStatus, Controls, FixtureScene, Look, MeshPlacement};
use thrum_sea_model::Spectrum;
use thrum_water::{
    Water,
    interaction::{BodyPressure, Limits, Waterplane},
    query::{QueryLimits, QueryMailbox},
};
use thrum_water_model::{Bed, BodyKind, Map, Stage};

mod crossing;

pub(super) struct Fleet {
    pub(super) stones: Option<Stones>,
    pub(super) previous: Vec<Body>,
    pub(super) current: Vec<Body>,
    pub(super) craft_present: bool,
    pub(super) tick: u64,
    observe: Option<Box<dyn FnMut(BodyStep) + Send>>,
    #[cfg(target_arch = "wasm32")]
    reply_ages: std::collections::VecDeque<(u32, u64, u64)>,
    #[cfg(target_arch = "wasm32")]
    wake_sample: Option<[f64; 6]>,
}

const STEP: Duration = Duration::from_nanos(16_666_667);

/// Wake demonstration settings used by the normal water scene route.
#[derive(Clone, Copy, Debug, Default)]
pub struct WakeDemo {
    /// View used for inspection.
    pub view: WakeView,
    /// Optional stone course on the lake.
    pub stone: Option<StoneStart>,
    /// Start with the interaction producer disabled for the paired comparison.
    pub disabled: bool,
    /// Override the number of admitted body reactions for a capacity inspection.
    pub body_capacity: Option<u32>,
    /// Whitewater route and its ranked pattern source.
    pub whitewater: WhitewaterDemo,
    /// Use the whitewater course's Sun placement in paired cost arms.
    pub whitewater_lighting: bool,
}

/// Asset route for the example's optional whitewater.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WhitewaterDemo {
    /// Leave out foam and shore film.
    #[default]
    Off,
    /// Enable whitewater with the fallback pattern.
    Procedural,
    /// Enable whitewater and lend a ranked texture from the cooked store.
    Cooked,
}

/// Camera for interaction waves in the water example.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WakeView {
    /// Follow the craft from behind.
    #[default]
    Chase,
    /// Follow the craft from 40 metres above the still level.
    Overhead,
    /// Follow the launch across a second launch's trail on the sea.
    Crossing,
    /// Watch the lake from two metres above the still level.
    Shore,
    /// Drive past the shore camera used by the still reflection reference.
    Mirror,
    /// Orbit the waterline from the beam to the stern.
    Quarter,
    /// Look out across the sea from two metres.
    Waterline,
    /// Look out across the sea from forty metres.
    Vista,
    /// Follow the craft five metres above the wake for the paired lens cost.
    LensCost,
}

impl WakeView {
    /// Interpret a scene startup option.
    pub fn named(option: &str) -> Self {
        match option {
            "overhead" => Self::Overhead,
            "crossing" => Self::Crossing,
            "shore" => Self::Shore,
            "mirror" => Self::Mirror,
            "quarter" => Self::Quarter,
            "waterline" => Self::Waterline,
            "vista" => Self::Vista,
            _ => Self::Chase,
        }
    }
}

/// Sea or lake body scene, including the public game-facing mailbox.
pub struct FloatingScene {
    /// Normal app-shell scene and fixed-step body simulation.
    pub game: FixtureScene,
    /// Query status used by the scene and capture harness.
    pub mailbox: QueryMailbox,
    /// Preparation and resource report.
    pub report: crate::SharedReport,
    /// Optional submitted foam endpoints for numerical inspection.
    pub foam: Option<thrum_water::foam::Tap>,
    fleet: Arc<Mutex<Fleet>>,
}

impl FloatingScene {
    /// Raise the resting craft by a measured distance before releasing it.
    /// Both endpoints start together so the lift itself contributes no velocity.
    /// # Panics
    /// Panics after the first step, or if a thread poisoned the fleet lock.
    pub fn raise_before_release(&self, metres: f64) {
        let mut fleet = self.fleet.lock().expect("floating fleet");
        assert_eq!(fleet.tick, 0);
        fleet.current[0].position.y += metres;
        fleet.previous[0] = fleet.current[0];
    }

    /// Observe station contact and work on each game tick.
    /// # Panics
    /// Panics if a thread poisoned the fleet lock.
    pub fn observe_steps(&self, observe: impl FnMut(BodyStep) + Send + 'static) {
        self.fleet.lock().expect("floating fleet").observe = Some(Box::new(observe));
    }

    /// Copy the game's most recent complete body poses.
    /// # Panics
    /// Panics if the game poisoned its fleet lock.
    pub fn bodies(&self) -> Vec<Body> {
        self.fleet.lock().expect("floating fleet").current.clone()
    }

    /// Obtain a body-state observer that can be kept after moving the game into a host.
    /// # Panics
    /// The returned function panics if a thread poisons the fleet lock.
    pub fn observer(&self) -> impl Fn() -> Vec<Body> + use<> {
        let fleet = Arc::clone(&self.fleet);
        move || fleet.lock().expect("floating fleet").current.clone()
    }
}

pub(super) fn sea(wind: Wind) -> Result<Map, Box<dyn Error>> {
    sea_over(
        wind,
        Bed::new([-1.0; 2], 2.0, [2, 2], vec![-1000.0; 4]).map_err(|e| format!("{e:?}"))?,
    )
}

pub(super) fn sea_over(wind: Wind, bed: Bed) -> Result<Map, Box<dyn Error>> {
    Map::prepare(
        bed,
        vec![thrum_water_model::Body {
            name: "Sea".into(),
            kind: BodyKind::Sea,
            level: 0.0,
            stage: Stage {
                min: 0.0,
                max: 0.0,
                value: 0.0,
            },
            fetch: wind.forcing().fetch,
            gains: [1.0; 4],
        }],
        thrum_water_model::Profile {
            margin_height: 2.0,
            swash_ratio: 0.7,
        },
    )
    .map_err(|e| format!("{e:?}").into())
}

/// Build the floating-body route. The side camera sees the length of the hull;
/// the chase camera sees the beam. Bearing is the craft's world heading.
/// # Errors
/// Returns invalid scene, mesh, spectrum, map or controls.
/// # Panics
/// The running scene panics if a thread poisons its game state locks.
pub fn build(
    wind: Wind,
    lake: bool,
    speed: f32,
    heading: f32,
    chase: bool,
) -> Result<FloatingScene, Box<dyn Error>> {
    build_paired(wind, lake, speed, heading, chase, true)
}

/// Build either arm of the example's capture-off cost comparison.
/// # Errors
/// Returns invalid scene, mesh, spectrum, map or controls.
/// # Panics
/// The running scene panics if a thread poisons its game state locks.
pub fn build_paired(
    wind: Wind,
    lake: bool,
    speed: f32,
    heading: f32,
    chase: bool,
    draw_water: bool,
) -> Result<FloatingScene, Box<dyn Error>> {
    build_scene(wind, lake, speed, heading, chase, draw_water, None, None)
}

/// Build the craft and float scene with the public interaction wave inputs.
/// # Errors
/// Returns invalid scene, mesh, spectrum, map or controls.
pub fn build_wake(
    wind: Wind,
    lake: bool,
    speed: f32,
    heading: f32,
    demo: WakeDemo,
) -> Result<FloatingScene, Box<dyn Error>> {
    build_wake_paired(wind, lake, speed, heading, demo, true)
}

/// Build the same wake route with or without the water contribution.
/// # Errors
/// Returns invalid scene, mesh, spectrum, map or controls.
pub fn build_wake_paired(
    wind: Wind,
    lake: bool,
    speed: f32,
    heading: f32,
    demo: WakeDemo,
    draw_water: bool,
) -> Result<FloatingScene, Box<dyn Error>> {
    build_scene(
        wind,
        lake,
        speed,
        heading,
        true,
        draw_water,
        Some(demo),
        None,
    )
}

/// Centre of the unit shadow caster kept outside the optics cost view.
pub const OPTICS_COST_CASTER: [f32; 3] = [162.0, 2.0, 29.0];

/// Same camera, wave forcing and poses in both arms of the optics record.
/// # Errors
/// Propagates scene construction errors.
pub fn build_optics_arm(
    wind: Wind,
    bodies: usize,
    optics: bool,
) -> Result<FloatingScene, Box<dyn Error>> {
    build_scene(
        wind,
        false,
        0.0,
        std::f32::consts::PI,
        false,
        true,
        None,
        Some((optics, bodies)),
    )
}

#[expect(
    clippy::too_many_lines,
    reason = "the game route owns the connected camera, controls, tick writers and status callbacks"
)]
fn build_scene(
    wind: Wind,
    lake: bool,
    speed: f32,
    heading: f32,
    chase: bool,
    draw_water: bool,
    demo: Option<WakeDemo>,
    optics_arm: Option<(bool, usize)>,
) -> Result<FloatingScene, Box<dyn Error>> {
    let demo = demo.map(|mut demo| {
        demo.stone = demo.stone.filter(|_| lake);
        if lake && demo.view == WakeView::Crossing
            || !lake && matches!(demo.view, WakeView::Mirror | WakeView::Quarter)
        {
            demo.view = WakeView::Chase;
        }
        demo
    });
    let mirror_pass = demo.is_some_and(|d| {
        matches!(d.view, WakeView::Mirror | WakeView::Quarter) && d.stone.is_none()
    });
    let map = Arc::new(Mutex::new(if mirror_pass {
        crate::island::mirror_map(&wind.forcing())?
    } else if lake {
        crate::island::map(wind)?
    } else {
        sea(wind)?
    }));
    let shore = mirror_pass.then(|| crate::island::mirror_placements(&map));
    let spectrum = Spectrum::build(&wind.forcing())?;
    let mut profile = crate::wind_inspection_profile(&spectrum);
    profile.optics = match optics_arm {
        Some((false, _)) => None,
        None if mirror_pass => Some(thrum_water::Optics {
            reflection_reach: 96.,
            ..thrum_water::Optics::default()
        }),
        None if lake => Some(crate::island::lake_optics(&mut profile)),
        _ => Some(thrum_water::Optics::default()),
    };
    // Every visitor camera accepts a live optics height that can put the eye
    // below a crest. Prepare the lens for the scene and let it admit work
    // using the actual eye. The fixed optics comparison keeps its own profile.
    profile.underwater = optics_arm.is_none();
    profile.wet_lens = profile.underwater;
    // A thrown stone crosses the interface. The lake bed receives the
    // refracted beam and its moving focus all the way to contact.
    let stone_course = draw_water && demo.is_some_and(|demo| demo.stone.is_some());
    profile.caustics = stone_course;
    profile.scene_mirror = stone_course || mirror_pass;
    profile.query = Some(QueryLimits {
        points: 2048,
        max_age: 3,
    });
    if let Some(demo) = demo.filter(|demo| !demo.disabled) {
        let mut limits = Limits::default();
        limits.bodies = demo.body_capacity.unwrap_or(limits.bodies);
        profile.interaction = Some(limits);
        profile.ripple_focus = demo.stone.map(StoneStart::focus);
    }
    let fallback = fallback(&spectrum, profile.waves.choppiness)?;
    let whitewater = demo.is_some_and(|demo| demo.whitewater != WhitewaterDemo::Off);
    let mut water = if lake || whitewater {
        Water::mapped(Arc::clone(&map), spectrum, profile)?
    } else {
        Water::new(Arc::clone(&map), 0, spectrum, profile)?
    }
    .with_crest_wind(wind.velocity())
    .with_quality(crate::quality::launch())
    .with_caustic_projection(crate::quality::projection());
    // Impacts use the same event bank as hull spray. Keep the calm
    // stone course free of unrelated propeller and bow contacts.
    let impacts = demo.is_some_and(|d| d.stone.is_some() && !d.disabled);
    let foam_input = (whitewater || impacts)
        .then(|| water.enable_foam(wind.velocity()))
        .transpose()?
        .filter(|_| whitewater);
    let foam_tap = whitewater.then(|| water.tap_foam());
    let mailbox = water
        .query_mailbox()
        .ok_or("floating scene requires a body query")?;
    let report = water.report();
    let status_report = Arc::clone(&report);
    let interaction = water.interaction_mailbox();
    let (start, level) = if mirror_pass {
        ([179., 6.], 12.)
    } else if lake && demo.is_some() {
        ([204.0, 0.0], 12.0)
    } else if lake {
        ([182.0, 10.0], 12.0)
    } else {
        ([150.0, 32.0], 0.0)
    };
    let mut bodies = vec![Body::new(0, Hull::Craft, start, level, f64::from(heading))];
    let forward = (bodies[0].rotation * DVec3::X).with_y(0.0);
    bodies[0].propulsion = forward * f64::from(speed);
    bodies[0].velocity = bodies[0].propulsion;
    if demo.is_some_and(|d| d.view == WakeView::Crossing) {
        bodies.extend(crossing::fleet(bodies[0], level, f64::from(heading)));
    } else if !mirror_pass {
        // The example's prevailing wind runs along X. Leave more clearance
        // when its drift carries the floats across the course.
        let moving_clearance = if forward.z.abs() > forward.x.abs() {
            6.6
        } else {
            5.0
        };
        for id in 1..=8 {
            let (x, z) = if speed > 0.0 && !lake {
                if demo.is_some() && id <= 2 {
                    (17.0, if id == 1 { 20.0 } else { -20.0 })
                } else {
                    (
                        f64::from(id - 1) * 5.0 + 2.0,
                        moving_clearance + f64::from(id % 2),
                    )
                }
            } else {
                (
                    f64::from((id - 1) % 4) * 2.4 - 3.6,
                    f64::from((id - 1) / 4) * 2.8 + 2.2,
                )
            };
            let hull = &bodies[0];
            let p = hull.position + hull.rotation * DVec3::new(x, 0.0, z);
            bodies.push(Body::new(id, Hull::Float, [p.x, p.z], level, 0.0));
        }
    }
    {
        let authored = map.lock().map_err(|_| "floating scene map")?;
        for body in &mut bodies {
            let p = [body.position.x, body.position.z];
            let sample = authored
                .surface(&fallback, p, 0.0)
                .map_err(|error| format!("{error:?}"))?;
            if sample.wet {
                body.position.y = sample.sample.height - body.draft();
                let [sx, sz] = sample.sample.slope;
                let normal = DVec3::new(-sx, 1.0, -sz).normalize();
                body.rotation = glam::DQuat::from_rotation_arc(DVec3::Y, normal) * body.rotation;
                body.velocity.y =
                    sample.sample.height_dt + sx * body.velocity.x + sz * body.velocity.z;
            }
        }
    }
    let fleet = Arc::new(Mutex::new(Fleet {
        previous: bodies.clone(),
        current: bodies,
        craft_present: true,
        tick: 0,
        stones: demo
            .and_then(|d| d.stone)
            .map(|start| Stones::lake(level, start, map.lock().expect("map").bed())),
        observe: None,
        #[cfg(target_arch = "wasm32")]
        reply_ages: std::collections::VecDeque::new(),
        #[cfg(target_arch = "wasm32")]
        wake_sample: None,
    }));
    let mut controls = Controls::new();
    let overlay = if draw_water {
        let selection = thrum_water::OverlaySelection::default();
        water = water.with_field_overlay(selection.clone());
        Some(crate::live_wind::OverlayControl::new(
            &mut controls,
            selection,
        )?)
    } else {
        None
    };
    let quality = Arc::new(crate::quality::QualityControl::new(
        &mut controls,
        water.quality_control(),
    )?);
    let panel_quality = Arc::clone(&quality);
    let query_status = controls.table("water.query", "Water query")?;
    let speed_control = controls
        .slider("craft.speed", "Craft speed", 0.0..=15.0)
        .default(speed)
        .add()?;
    let release_stone = Arc::new(AtomicBool::new(false));
    let release = Arc::clone(&release_stone);
    let skip_stone = Arc::new(AtomicBool::new(false));
    let skip = Arc::clone(&skip_stone);
    let throws = demo.filter(|d| {
        matches!(
            d.stone,
            Some(StoneStart::Drop | StoneStart::Deep | StoneStart::Ready)
        )
    });
    let skip_control = throws
        .map(|_| controls.toggle("stone.skip", "Skip a flat stone", false))
        .transpose()?;
    let stone_control = throws
        .map(|_| controls.toggle("stone.drop", "Drop another stone", false))
        .transpose()?;
    let stone_view = demo
        .filter(|d| d.stone.is_some())
        .map(|d| {
            controls
                .slider(
                    "stone.view",
                    "Bank/drop/rings/overhead/below/skip/ballast",
                    0.0..=6.0,
                )
                .default(match d.stone {
                    Some(StoneStart::Ballast) => 6.,
                    Some(StoneStart::Deep) => 4.,
                    _ => 0.,
                })
                .step(1.)
                .add()
        })
        .transpose()?;
    let heading_control = demo
        .map(|_| {
            controls
                .slider("craft.turn", "Course change", -90.0..=90.0)
                .default(0.0)
                .add()
        })
        .transpose()?;
    let (elevation, azimuth) = match demo.map(|demo| demo.view) {
        Some(WakeView::Chase | WakeView::Overhead)
            if whitewater || demo.is_some_and(|demo| demo.whitewater_lighting) =>
        {
            (49.0, 76.0)
        }
        Some(WakeView::Overhead) => (79.0, 269.0),
        Some(WakeView::Mirror | WakeView::Quarter) => (12., 228.),
        Some(WakeView::Crossing) => (34.0, 76.0),
        Some(WakeView::Shore) if demo.is_some_and(|demo| demo.stone.is_some()) => (15.0, 23.0),
        Some(WakeView::Shore) => (14.0, 43.0),
        Some(WakeView::Chase) => (23.0, 251.0),
        Some(WakeView::Waterline | WakeView::Vista | WakeView::LensCost) => (56.0, 235.0),
        None => (35.0, 128.0),
    };
    let craft_control = whitewater
        .then(|| {
            controls
                .slider("craft.present", "Craft present", 0.0..=1.0)
                .default(1.0)
                .step(1.0)
                .add()
        })
        .transpose()?;
    let sun = controls
        .slider("sun.elevation", "Sun elevation", -25.0..=80.0)
        .default(elevation)
        .add()?;
    let solar_time = crate::settings::solar_time(&mut controls)?;
    let chase_control = controls
        .slider("camera.chase", "Side / Chase", 0.0..=1.0)
        .default(f32::from(chase))
        .step(1.0)
        .add()?;
    let optics_height = controls
        .slider("camera.optics_height", "Optics eye height", 0.0..=10.0)
        .default(0.0)
        .add()?;
    let optics_pan = controls
        .slider("camera.optics_pan", "Optics pan", -85.0..=85.0)
        .default(0.0)
        .add()?;
    let vista_height = demo
        .filter(|demo| demo.view == WakeView::Vista)
        .map(|_| {
            controls
                .slider("camera.height", "Camera height", 1.0..=40.0)
                .default(40.0)
                .add()
        })
        .transpose()?;
    let camera_angles = Arc::new(Mutex::new([0.0_f32, 0.0, 40.0, 0.0]));
    let presented_angles = Arc::clone(&camera_angles);
    let speed_value = Arc::new(Mutex::new((speed, 0.0)));
    let current_speed = Arc::clone(&speed_value);
    let view_choice = Arc::new(AtomicBool::new(chase));
    let view_control = Arc::clone(&view_choice);
    let visible = Arc::new(AtomicBool::new(true));
    let craft_present = Arc::clone(&visible);
    let camera_fleet = Arc::clone(&fleet);
    let initial = camera(
        &fleet.lock().map_err(|_| "fleet")?.current[0],
        chase,
        level,
        demo,
    );
    let world_fleet = Arc::clone(&fleet);
    let camera_swell = demo
        .filter(|demo| demo.view == WakeView::Waterline || !lake && demo.view == WakeView::Vista)
        .map(|_| fallback.layers[0].clone());
    let world_mailbox = mailbox.clone();
    let game = FixtureScene::new(controls, initial, move |controls, sky| {
        if let Some(overlay) = &overlay {
            overlay.apply(controls);
        }
        panel_quality.apply(controls);
        *current_speed.lock().expect("speed control") = (
            controls.get(speed_control),
            heading_control.map_or(0.0, |turn| controls.get(turn)),
        );
        release.store(
            stone_control.is_some_and(|id| controls.is_on(id)),
            Ordering::Relaxed,
        );
        skip.store(
            skip_control.is_some_and(|id| controls.is_on(id)),
            Ordering::Relaxed,
        );
        view_control.store(controls.get(chase_control) > 0.5, Ordering::Relaxed);
        visible.store(
            craft_control.is_none_or(|control| controls.get(control) > 0.5),
            Ordering::Relaxed,
        );
        *camera_angles.lock().expect("optics angles") = [
            controls.get(optics_height),
            controls.get(optics_pan),
            vista_height.map_or(40.0, |height| controls.get(height)),
            stone_view.map_or(0.0, |id| controls.get(id)),
        ];
        sky.sun_elevation_degrees = controls.get(sun);
        sky.sun_azimuth_degrees = azimuth;
        solar_time(controls, sky);
        sky.exposure_compensation_ev = 0.3;
        sky.temporal_inputs = true;
    })
    .with_look(Look::reference())
    .with_ground(None)
    .with_temporal_sampling(cfg!(target_arch = "wasm32"))
    .with_tick_duration(STEP)?
    .with_presentation_camera(move |alpha| {
        let fleet = camera_fleet.lock().expect("floating fleet");
        let mut body = fleet.current[0];
        body.position = fleet.previous[0]
            .position
            .lerp(body.position, f64::from(alpha));
        body.rotation = fleet.previous[0]
            .rotation
            .slerp(body.rotation, f64::from(alpha));
        let mut camera = camera(&body, view_choice.load(Ordering::Relaxed), level, demo);
        let [height, pan, vista, stone] = *presented_angles.lock().expect("optics angles");
        if demo.is_some_and(|d| d.view == WakeView::Quarter && d.stone.is_none()) {
            let axis = (body.rotation * DVec3::X).with_y(0.).normalize_or_zero();
            let (aft, side) = f64::from(pan).to_radians().sin_cos();
            let centre = body.position.with_y(level);
            let range = 9.5 + f64::from((height - 3.).max(0.));
            let eye = centre
                + range * (axis.cross(DVec3::Y) * side - axis * aft)
                + DVec3::Y * f64::from(height.max(0.6));
            let focus = centre + 0.48 * DVec3::Y - axis * (1.15 * aft);
            return Camera::look_at(eye.as_vec3().to_array(), focus.as_vec3().to_array(), 30.);
        }
        if stone > 5.5 {
            camera = Camera::look_at([184.82, 12.79, 31.70], [184.5, 12.05, 28.5], 38.);
        } else if stone > 4.5 {
            // Profile of the first skip in still water.
            camera = Camera::look_at([181.6, 12.22, 29.88], [181.43, 12.12, 28.56], 36.);
        } else if stone > 3.5 {
            // The bed rises towards the launch bank. Look back up the
            // slope from deeper water to see both the impact and the bed.
            camera = Camera::look_at([183.40, 11.53, 26.35], [184., 11.79, 28.], 58.);
        } else if stone > 2.5 {
            camera = Camera::look_at([184.5, 23.0, 29.0], [184.5, 12.0, 28.56], 38.);
        } else if stone > 1.5 {
            camera = Camera::look_at([185.6, 15.2, 36.8], [184.5, 12.0, 28.56], 40.);
        } else if stone > 0.5 {
            camera = Camera::look_at([184.35, 12.88, 31.4], [184., 12.64, 28.], 51.);
        }
        if demo.is_some_and(|d| d.stone == Some(StoneStart::Deep)) && stone > 0.5 {
            if (3.5..=4.5).contains(&stone) {
                camera = Camera::look_at([183.40, 11.18, 14.05], [184., 10.96, 17.], 54.);
            } else {
                camera.position[2] -= super::stone::OFFSHORE;
                camera.target[2] -= super::stone::OFFSHORE;
            }
        }
        if vista < 40.0 {
            camera.position[1] += vista - 40.0;
            camera.target[1] += (vista - 40.0) * 0.3;
        }
        if height > 0.0 {
            let target = glam::Vec3::from_array(camera.target);
            let eye = glam::Vec3::from_array(camera.position);
            let distance = (height - 4.0).max(0.0) * 3.5;
            let offset = (eye - target).with_y(0.0).normalize_or_zero() * distance;
            camera.position = (eye + offset).to_array();
            camera.position[1] = (body.position + DVec3::Y * body.draft()).as_vec3().y + height;
            camera.vertical_fov_degrees /= 1.0 + distance / 24.0;
        }
        crate::island::pan_camera(&mut camera, pan, 0.0);
        let follow = vista_height.map_or(1.0, |_| ((10.0 - vista) / 9.0).clamp(0.0, 1.0));
        if let Some(swell) = &camera_swell
            && follow > 0.0
        {
            keep_camera_above_swell(&mut camera, swell, fleet.tick, alpha, follow);
        }
        camera
    })
    .with_fixed_update_endpoint(move |endpoint, step| {
        let number = endpoint.tick;
        let mut fleet = world_fleet.lock().expect("floating fleet");
        let fleet = &mut *fleet;
        fleet.craft_present = craft_present.load(Ordering::Relaxed);
        fleet.tick = number;
        fleet.previous.clone_from(&fleet.current);
        let craft = &mut fleet.current[0];
        let (speed, turn) = *speed_value.lock().expect("speed control");
        let steering = glam::DQuat::from_rotation_y(f64::from(turn).to_radians());
        let course = steering * forward;
        craft.propulsion = course * f64::from(speed);
        if speed == 0.0 && turn != 0.0 {
            // A moored craft can still turn through the inspection control.
            let axis = craft.rotation * DVec3::X;
            craft.angular.y += 2.5 * axis.cross(course).y * step.as_secs_f64();
        }
        let first = if fleet.craft_present {
            0
        } else {
            fleet
                .current
                .iter()
                .take_while(|b| matches!(b.hull, Hull::Craft))
                .count()
        };
        let active = &mut fleet.current[first..];
        let answers = advance_fleet(
            active,
            endpoint,
            step,
            &world_mailbox,
            &map,
            &fallback,
            fleet.observe.as_deref_mut(),
        );
        if let Some(foam) = &foam_input {
            if number == 0 {
                let water = map.lock().expect("water");
                foam.post_contacts(
                    number,
                    active.iter().map(|b| initial_contact(b, &water, &fallback)),
                );
            } else {
                foam.post_contacts(number, active.iter().map(foam_contact));
            }
        }
        let mut requests = active
            .iter()
            .map(|body| body.request(number, step))
            .collect::<Vec<_>>();
        if let Some(stones) = &mut fleet.stones {
            let dt = step.as_secs_f64();
            let impacts = stones.step(
                number,
                dt,
                [
                    release_stone.load(Ordering::Relaxed),
                    skip_stone.load(Ordering::Relaxed),
                ],
                &answers,
                |p| {
                    if number > 0 {
                        world_mailbox.report_unavailable();
                    }
                    let water = map.lock().expect("water");
                    (
                        water
                            .surface(&fallback, p, number as f64 * dt)
                            .unwrap_or_default(),
                        water.bed().height(p),
                    )
                },
            );
            if let Some(input) = &interaction {
                for hit in impacts {
                    // Hold wettability fixed across solids and ballast loads.
                    input.post_entry(
                        hit.id,
                        hit.tick,
                        hit.fraction,
                        dt,
                        &hit.entry,
                        55_f64.to_radians(),
                    );
                }
            }
            requests.extend(stones.requests(number, dt));
        }
        if let Some(interaction) = &interaction {
            for stone in fleet.stones.iter().flat_map(|s| &s.items) {
                stone.displace(interaction, number);
            }
            if let Some(group) = fleet.stones.as_ref().and_then(|s| s.cargo.as_deref()) {
                group.displace(interaction, number, step.as_secs_f64());
            }
            let reactions = active
                .iter()
                .filter(|b| matches!(b.hull, Hull::Float))
                .map(float_pressure)
                .collect();
            let planes = active
                .iter()
                .filter(|b| matches!(b.hull, Hull::Craft))
                .map(moving_hull);
            let follow =
                (fleet.craft_present && demo.is_none_or(|demo| demo.stone.is_none())).then_some(0);
            interaction.post_moving_hulls(number, follow, reactions, planes);
        }
        if interaction.is_none() {
            world_mailbox.post_floating(endpoint, requests);
        } else {
            world_mailbox.post(endpoint, requests);
        }
        #[cfg(not(target_arch = "wasm32"))]
        drop(answers);
        #[cfg(target_arch = "wasm32")]
        {
            // Retain a sliding window for status readers, including deliveries
            // on ticks followed by ticks with no reply in the same frame.
            const REPLY_HISTORY: usize = 64;
            for answer in answers.into_iter().filter(|answer| !answer.held) {
                if interaction.is_some()
                    && answer.id == 1
                    && let Some(point) = answer.points.first()
                    && let Some(time) = point.sources[4]
                {
                    fleet.wake_sample = Some([
                        (time / STEP.as_secs_f64()).round(),
                        number as f64,
                        point.point.use_tick as f64,
                        f64::from(point.point.position[0]),
                        f64::from(point.point.position[1]),
                        point.surface.sample.height,
                    ]);
                }
                if fleet.reply_ages.len() == REPLY_HISTORY {
                    fleet.reply_ages.pop_front();
                }
                fleet
                    .reply_ages
                    .push_back((answer.id, answer.posted, number));
            }
        }
    });
    let game = if lake || demo.is_some_and(|demo| demo.whitewater == WhitewaterDemo::Cooked) {
        let meshes = if let Some(shore) = shore {
            shore
        } else if lake {
            vec![MeshPlacement::new("meshes/island", "textures/white")]
        } else {
            Vec::new()
        };
        let island_material = lake.then(|| crate::island::island_material(0.0));
        let material = island_material
            .as_deref()
            .map(|source| ("water island", source));
        let (game, lease) = game.with_meshes_and_texture_lease(
            meshes,
            material,
            if whitewater {
                &["textures/foam-rank"]
            } else {
                &[]
            },
        )?;
        if whitewater {
            water.lend_foam_pattern(lease);
        }
        game
    } else {
        game
    };
    let status_mailbox = mailbox.clone();
    #[cfg(target_arch = "wasm32")]
    let status_fleet = Arc::clone(&fleet);
    let game = game
        .with_status_readouts(move |controls| {
            let stats = status_mailbox.stats();
            let wake = status_report.lock().expect("water report").interaction;
            let mut rows = vec![
                ("Refused bodies".into(), stats.refused.to_string()),
                ("Late points".into(), stats.late.to_string()),
                ("Unavailable".into(), stats.unavailable.to_string()),
                ("Blocking reads".into(), stats.blocking_reads.to_string()),
            ];
            if let Some(wake) = wake {
                rows.extend([
                    ("Wake endpoints".into(), format!("{:?}", wake.endpoints)),
                    (
                        "Refused body reactions".into(),
                        wake.refused_bodies.to_string(),
                    ),
                    ("Refused impulses".into(), wake.refused_impulses.to_string()),
                    (
                        "Sources in refused regions".into(),
                        format!("{:?}", wake.refused_regions),
                    ),
                    ("Wake resets".into(), wake.resets.to_string()),
                    ("Dropped wake ticks".into(), wake.dropped_ticks.to_string()),
                ]);
            }
            controls.show_rows(query_status, rows);
            quality.show(
                controls,
                status_report.lock().expect("water report").quality.as_ref(),
            );
            #[cfg(target_arch = "wasm32")]
            browser_status(stats, wake, &status_fleet.lock().expect("floating fleet"));
        })
        .with_contribution(
            Box::new({
                let draw = Draw::new(
                    Arc::clone(&fleet),
                    water.optics_bodies(),
                    optics_arm.map_or(9, |(_, count)| count),
                );
                if stone_course || mirror_pass {
                    draw.reflected()
                } else {
                    draw
                }
            }),
            || ContentStatus::Drawn(1),
        );
    let game = if optics_arm.is_some() {
        game.with_meshes(vec![
            MeshPlacement::new("meshes/float", "textures/white").at(OPTICS_COST_CASTER),
        ])?
    } else {
        game
    };
    let game = if draw_water && !crate::quality::water_control() {
        game.with_sun_path(water.sun_path_provider())
            .with_contribution(Box::new(water), || ContentStatus::Drawn(1))
    } else {
        game
    };
    Ok(FloatingScene {
        game,
        mailbox,
        report,
        foam: foam_tap,
        fleet,
    })
}

#[expect(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    reason = "camera inspection uses the bounded game clock and metre-scale swell"
)]
fn keep_camera_above_swell(
    camera: &mut Camera,
    swell: &thrum_sea_model::LongWaves,
    tick: u64,
    alpha: f32,
    follow: f32,
) {
    let time = (tick as f64 - 1.0 + f64::from(alpha)).max(0.0) * STEP.as_secs_f64();
    let point = [camera.position[0], camera.position[2]].map(f64::from);
    // The dry-side inspection rides above the local swell. Shorter waves
    // still pass below the eye and the still-water height sets the floor.
    let rise = follow
        * swell
            .evaluate(point, time)
            .map_or(0.0, |wave| wave.height.max(0.0) as f32);
    camera.position[1] += rise;
    camera.target[1] += rise;
}

// At tick zero no integration step has measured the wetted hull. Take the
// same six readings without advancing the body, controls or reaction clock.
fn initial_contact(
    body: &Body,
    map: &Map,
    field: &thrum_water_model::Field,
) -> thrum_water::foam::Contact {
    if body.velocity == DVec3::ZERO || body.propulsion == DVec3::ZERO {
        return foam_contact(body);
    }
    let mut placed = *body;
    placed.advance(0., |_, p| {
        let xz = [p.x, p.z];
        (
            map.surface(field, xz, 0.).unwrap_or_default(),
            map.bed().height(xz),
        )
    });
    foam_contact(&placed)
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "the bounded example course fits GPU metres and watts"
)]
fn foam_contact(body: &Body) -> thrum_water::foam::Contact {
    if let Some(driven) = super::section::wetted::contact(body) {
        return driven;
    }
    let forward = (body.rotation * DVec3::X).with_y(0.0).normalize_or_zero();
    let (length, width, _) = body.hull.dimensions();
    let mass = body.hull.mass();
    let hull = thrum_water::foam::Hull {
        place: [body.position.x as f32, body.position.z as f32],
        forward: [forward.x as f32, forward.z as f32],
        extent: [length as f32, width as f32],
        velocity: [body.velocity.x as f32, body.velocity.z as f32],
        drag_power: (mass * body.drag_power) as f32,
    };
    thrum_water::foam::Contact {
        hull,
        propeller: body.propeller,
        waterline: None,
    }
}

// The rectangle has the measured waterline length, area and midpoint.
// The depth is the displaced volume per unit area. A tent with radius
// sqrt(6) times that depth spreads the load by one mean depth RMS.
fn plane(body: &Body) -> Waterplane {
    let load = &super::CRAFT;
    let axis = (body.rotation * DVec3::X).with_y(0.).normalize_or_zero();
    let centre = body.position + axis * load.midpoint;
    Waterplane {
        id: body.id,
        place: [centre.x, centre.z],
        heading: axis.z.atan2(axis.x),
        half_extent: load.half_extent,
        spread: 6_f64.sqrt() * load.head,
        force: body.hull.mass() * body.water_reaction,
    }
}

fn moving_hull(body: &Body) -> (Waterplane, f64, [f64; 2]) {
    (
        plane(body),
        reference(body),
        [body.velocity.x, body.velocity.z],
    )
}

fn reference(body: &Body) -> f64 {
    body.hull.mass() * super::GRAVITY * body.wet_support
}

fn float_pressure(body: &Body) -> BodyPressure {
    let axis = body.rotation * DVec3::X;
    let footprint = [0.26, 0.26];
    BodyPressure {
        id: body.id,
        place: [body.position.x, body.position.z],
        heading: axis.z.atan2(axis.x),
        footprint,
        force: body.hull.mass() * body.water_reaction,
    }
}

fn camera(body: &Body, chase: bool, level: f64, demo: Option<WakeDemo>) -> Camera {
    let heading = (body.rotation * DVec3::X).with_y(0.0).normalize_or_zero();
    let across = heading.cross(DVec3::Y);
    let centre = body.position.with_y(level);
    if let Some(demo) = demo.filter(|demo| demo.stone.is_some()) {
        match demo.view {
            WakeView::Shore => {
                return Camera::look_at([181.0, 14.0, 35.0], [184.0, 12.0, 26.2], 62.0);
            }
            WakeView::Overhead => {
                return Camera::look_at([190.0, 52.0, 27.5], [184.0, 12.0, 27.0], 65.0);
            }
            WakeView::Chase
            | WakeView::Crossing
            | WakeView::Mirror
            | WakeView::Quarter
            | WakeView::Waterline
            | WakeView::Vista
            | WakeView::LensCost => {}
        }
    }
    if demo.is_some_and(|demo| demo.view == WakeView::Crossing) {
        return crossing::camera(centre, heading);
    }
    if demo.is_some_and(|demo| demo.view == WakeView::LensCost) {
        let eye = centre - 4.0 * heading + 5.0 * DVec3::Y;
        let target = centre + 9.0 * heading;
        return Camera::look_at(eye.as_vec3().to_array(), target.as_vec3().to_array(), 65.0);
    }
    if demo.is_some_and(|demo| matches!(demo.view, WakeView::Shore | WakeView::Mirror)) {
        return crate::island::CAMERAS[1];
    }
    if demo.is_some_and(|demo| demo.view == WakeView::Overhead) {
        let target = centre - 13.0 * heading;
        return Camera::look_at(
            (target + DVec3::Y * 40.0 - 4.0 * heading)
                .as_vec3()
                .to_array(),
            target.as_vec3().to_array(),
            72.0,
        );
    }
    if let Some(demo) =
        demo.filter(|demo| matches!(demo.view, WakeView::Waterline | WakeView::Vista))
    {
        let height = if demo.view == WakeView::Vista {
            40.0
        } else {
            2.0
        };
        let eye = centre - 8.0 * DVec3::X + height * DVec3::Y;
        let look = eye - 90.0 * DVec3::X - (height * 0.7 + 4.0) * DVec3::Y;
        return Camera::look_at(eye.as_vec3().to_array(), look.as_vec3().to_array(), 65.0);
    }
    let position = if demo.is_some() && chase {
        centre - 16.0 * heading + 3.6 * across + 6.4 * DVec3::Y
    } else if chase {
        centre - 8.3 * heading + 2.6 * across + 5.2 * DVec3::Y
    } else {
        centre + 10.2 * across + 3.7 * DVec3::Y
    };
    let mut target = centre + 0.7 * across;
    if !chase {
        target.y += 0.4;
    }
    Camera::look_at(
        position.as_vec3().to_array(),
        target.as_vec3().to_array(),
        52.0,
    )
}

#[cfg(target_arch = "wasm32")]
fn browser_status(
    stats: thrum_water::query::QueryStats,
    wake: Option<thrum_water::interaction::Report>,
    fleet: &Fleet,
) {
    let report = js_sys::Object::new();
    let fields = [
        ("dispatches", stats.dispatches),
        ("refused", stats.refused),
        ("busy", stats.busy),
        ("late", stats.late),
        ("unavailable", stats.unavailable),
        ("blockingReads", stats.blocking_reads),
        ("ageOne", stats.age_one),
        ("ageTwo", stats.age_two),
        ("ageOlder", stats.age_older),
    ];
    for (name, value) in fields {
        drop(js_sys::Reflect::set(
            &report,
            &name.into(),
            &(value as f64).into(),
        ));
    }
    if let Some(wake) = wake {
        for (name, value) in [
            (
                "wakeTick",
                wake.endpoints.map_or(0, |endpoints| endpoints[1]),
            ),
            ("wakeResets", wake.resets),
            ("wakeDropped", wake.dropped_ticks),
        ] {
            drop(js_sys::Reflect::set(
                &report,
                &name.into(),
                &(value as f64).into(),
            ));
        }
        if let Some(sample) = fleet.wake_sample {
            let values = js_sys::Array::new();
            for value in sample {
                values.push(&value.into());
            }
            drop(js_sys::Reflect::set(&report, &"wakeSample".into(), &values));
        }
    }
    let poses = js_sys::Array::new();
    let replies = js_sys::Array::new();
    for body in &fleet.current {
        let pose = js_sys::Array::new();
        for value in body
            .position
            .to_array()
            .into_iter()
            .chain(body.rotation.to_array())
        {
            pose.push(&value.into());
        }
        poses.push(&pose);
    }
    for &(id, posted, used) in &fleet.reply_ages {
        let reply = js_sys::Array::new();
        reply.push(&f64::from(id).into());
        reply.push(&(posted as f64).into());
        reply.push(&(used as f64).into());
        replies.push(&reply);
    }
    drop(js_sys::Reflect::set(&report, &"poses".into(), &poses));
    drop(js_sys::Reflect::set(&report, &"replies".into(), &replies));
    drop(js_sys::Reflect::set(
        &js_sys::global(),
        &"waterBodyStatus".into(),
        &report,
    ));
}

mod launch;
pub(crate) use launch::Launch;
mod river;
pub(crate) use river::install_river_floats;

pub(crate) fn install_moored_craft(
    game: FixtureScene,
    water: &Water,
    position: [f64; 2],
    waterline: f64,
    heading: f64,
    draft: f32,
) -> FixtureScene {
    let initial = Body::new(0, Hull::Craft, position, waterline, heading);
    let fleet = Arc::new(Mutex::new(Fleet {
        previous: vec![initial],
        current: vec![initial],
        craft_present: true,
        tick: 0,
        stones: None,
        observe: None,
        #[cfg(target_arch = "wasm32")]
        reply_ages: std::collections::VecDeque::new(),
        #[cfg(target_arch = "wasm32")]
        wake_sample: None,
    }));
    game.with_contribution(
        Box::new(Draw::new(fleet, water.optics_bodies(), 1).with_craft_draft(draft)),
        || ContentStatus::Drawn(1),
    )
}

pub(crate) fn install_mirror_craft(game: FixtureScene, water: &Water) -> FixtureScene {
    let initial = Body::new(0, Hull::Craft, [179.0, 6.0], 12.0, 0.0);
    let fleet = Arc::new(Mutex::new(Fleet {
        previous: vec![initial],
        current: vec![initial],
        craft_present: true,
        tick: 0,
        stones: None,
        observe: None,
        #[cfg(target_arch = "wasm32")]
        reply_ages: std::collections::VecDeque::new(),
        #[cfg(target_arch = "wasm32")]
        wake_sample: None,
    }));
    let ticks = Arc::clone(&fleet);
    game.and_fixed_update_endpoint(move |endpoint, step| {
        let mut fleet = ticks.lock().expect("mirror craft");
        let fleet = &mut *fleet;
        fleet.tick = endpoint.tick;
        fleet.previous.clone_from(&fleet.current);
        let craft = &mut fleet.current[0];
        let distance = 3.0 * step.as_secs_f64();
        // The craft crosses at constant speed between the two turn points.
        if craft.position.x >= 201.0 || craft.position.x < 179.0 {
            craft.velocity.x = if craft.position.x >= 201.0 { -3.0 } else { 3.0 };
            craft.rotation = glam::DQuat::from_rotation_y(if craft.velocity.x < 0.0 {
                std::f64::consts::PI
            } else {
                0.0
            });
        }
        let sign = if craft.velocity.x < 0.0 { -1.0 } else { 1.0 };
        craft.position.x += distance * sign;
    })
    .with_contribution(
        Box::new(Draw::new(fleet, water.optics_bodies(), 1).reflected()),
        || ContentStatus::Drawn(1),
    )
}

pub(crate) fn install_channel_float(
    game: FixtureScene,
    map: crate::SharedMap,
    water: &Water,
    fallback: thrum_water_model::Field,
    foam: thrum_water::foam::Input,
    wind: glam::DVec2,
) -> (FixtureScene, Box<dyn Fn() -> Body>) {
    use crate::channel::{POST, RELEASE, WIDE_POST};
    let initial = Body::new(
        0,
        Hull::Float,
        RELEASE,
        map.lock().expect("channel map").row(3, RELEASE).level,
        0.0,
    );
    let fleet = Arc::new(Mutex::new(Fleet {
        previous: vec![initial],
        current: vec![initial],
        craft_present: false,
        tick: 0,
        stones: None,
        observe: None,
        #[cfg(target_arch = "wasm32")]
        reply_ages: std::collections::VecDeque::new(),
        #[cfg(target_arch = "wasm32")]
        wake_sample: None,
    }));
    let mailbox = water.query_mailbox().expect("channel float query");
    let world = Arc::clone(&fleet);
    #[cfg(target_arch = "wasm32")]
    let status_map = Arc::clone(&map);
    let game = game.and_fixed_update_endpoint(move |endpoint, step| {
        let mut fleet = world.lock().expect("channel float");
        let fleet = &mut *fleet;
        fleet.tick = endpoint.tick;
        fleet.previous.clone_from(&fleet.current);
        // Air drag acts on the exposed float in the scene's wind. Water
        // drag at the six stations supplies the much faster river drift.
        let float = &mut fleet.current[0];
        let slip = wind - glam::DVec2::new(float.velocity.x, float.velocity.z);
        let air_drag = slip * (0.0045 * slip.length() * step.as_secs_f64());
        float.velocity.x += air_drag.x;
        float.velocity.z += air_drag.y;
        drop(advance_fleet(
            &mut fleet.current,
            endpoint,
            step,
            &mailbox,
            &map,
            &fallback,
            None,
        ));
        mailbox.post(
            endpoint,
            vec![fleet.current[0].request(endpoint.tick, step)],
        );
        foam.post(
            endpoint.tick,
            [POST, WIDE_POST].map(|place| thrum_water::foam::Hull {
                place,
                forward: [1.0, 0.0],
                extent: [0.32, 0.32],
                velocity: [0.0; 2],
                drag_power: 0.0,
            }),
        );
    });
    #[cfg(target_arch = "wasm32")]
    let game = {
        let status = Arc::clone(&fleet);
        game.with_status_readouts(move |_| {
            let fleet = status.lock().expect("channel float");
            let values = js_sys::Array::new();
            let position = fleet.current[0].position;
            for value in position.to_array() {
                values.push(&value.into());
            }
            let row = status_map
                .lock()
                .expect("channel map")
                .sample([position.x, position.z]);
            if let Some(row) = row {
                let owner = u32::try_from(row.body).expect("island body index");
                values.push(&owner.into());
                values.push(&row.depth.into());
            }
            drop(js_sys::Reflect::set(
                &js_sys::global(),
                &"waterChannelFloat".into(),
                &values,
            ));
        })
    };
    let game = game.with_contribution(
        Box::new(Draw::new(Arc::clone(&fleet), water.optics_bodies(), 1)),
        || ContentStatus::Drawn(1),
    );
    (
        game,
        Box::new(move || fleet.lock().expect("channel float").current[0]),
    )
}

/// A small float at rest over one still-water column in the rain yard.
#[derive(Clone)]
pub(crate) struct YardFloat {
    fleet: Arc<Mutex<Fleet>>,
    ground: f64,
}

impl YardFloat {
    const SCALE: f32 = 0.15;

    pub(crate) fn new(position: [f64; 2], ground: f64) -> Self {
        let mut initial = Body::new(0, Hull::Float, position, ground, 0.0);
        initial.position.y = ground + f64::from(Self::SCALE) * initial.hull.keel_depth();
        let fleet = Arc::new(Mutex::new(Fleet {
            previous: vec![initial],
            current: vec![initial],
            craft_present: false,
            tick: 0,
            stones: None,
            observe: None,
            #[cfg(target_arch = "wasm32")]
            reply_ages: std::collections::VecDeque::new(),
            #[cfg(target_arch = "wasm32")]
            wake_sample: None,
        }));
        Self { fleet, ground }
    }

    pub(crate) fn install(
        &self,
        game: FixtureScene,
        bounds: thrum_water::OpticsBodies,
    ) -> FixtureScene {
        game.with_contribution(
            Box::new(Draw::new(Arc::clone(&self.fleet), bounds, 1).with_float_scale(Self::SCALE)),
            || ContentStatus::Drawn(1),
        )
    }

    pub(crate) fn advance(&self, tick: u64, level: Option<f64>) {
        let mut fleet = self.fleet.lock().expect("yard float");
        let fleet = &mut *fleet;
        fleet.previous[0] = fleet.current[0];
        fleet.tick = tick;
        let float = &mut fleet.current[0];
        let floor = self.ground + f64::from(Self::SCALE) * float.hull.keel_depth();
        float.position.y = level.map_or(floor, |height| {
            (height - f64::from(Self::SCALE) * float.draft()).max(floor)
        });
    }

    pub(crate) fn waterline(&self) -> f64 {
        let float = self.fleet.lock().expect("yard float").current[0];
        float.position.y + f64::from(Self::SCALE) * float.draft()
    }
}

/// Close camera view of the soles used to displace the water in the yard.
#[derive(Clone)]
pub(crate) struct YardWalk {
    fleet: Arc<Mutex<Fleet>>,
    centre: Arc<Mutex<DVec3>>,
}

impl YardWalk {
    pub(crate) fn new() -> Self {
        let feet = [0, 1].map(|i| Body::new(i, Hull::Float, [0.0; 2], 0.0, 0.0));
        Self {
            centre: Arc::default(),
            fleet: Arc::new(Mutex::new(Fleet {
                previous: Vec::from(feet),
                current: Vec::from(feet),
                craft_present: false,
                tick: 0,
                stones: None,
                observe: None,
                #[cfg(target_arch = "wasm32")]
                reply_ages: std::collections::VecDeque::new(),
                #[cfg(target_arch = "wasm32")]
                wake_sample: None,
            })),
        }
    }

    pub(crate) fn install(&self, game: FixtureScene) -> FixtureScene {
        let draw = Draw::new(
            Arc::clone(&self.fleet),
            thrum_water::OpticsBodies::default(),
            2,
        );
        game.with_contribution(Box::new(draw.with_boots().reflected()), || {
            ContentStatus::Drawn(2)
        })
    }

    pub(crate) fn step(&self, tick: u64, centre: [f64; 3], feet: Option<[(DVec3, f64); 2]>) {
        *self.centre.lock().expect("walking camera") = DVec3::from_array(centre);
        let mut fleet = self.fleet.lock().expect("yard walker");
        let fleet = &mut *fleet;
        fleet.tick = tick;
        for (i, body) in fleet.current.iter_mut().enumerate() {
            let (origin, angle) = feet.map_or((DVec3::ZERO, 0.0), |pair| pair[i]);
            fleet.previous[i] = *body;
            body.position = origin;
            body.rotation = glam::DQuat::from_rotation_z(angle);
            if feet.is_none() || fleet.previous[i].position.y == 0.0 {
                fleet.previous[i] = *body;
            }
        }
    }

    pub(crate) fn marker_position(&self) -> DVec3 {
        *self.centre.lock().expect("walking camera")
    }
}

/// Shared poses of the craft and floats for a water scene contribution.
pub struct CraftAndFloats {
    fleet: Arc<Mutex<Fleet>>,
}

impl CraftAndFloats {
    /// Create a craft-and-floats draw contribution with the given initial bodies.
    pub fn new(
        bodies: Vec<Body>,
        opaque: thrum_water::OpticsBodies,
    ) -> (Self, Box<dyn thrum_render::contribution::FeatureEntry>) {
        let count = bodies.len();
        let fleet = Arc::new(Mutex::new(Fleet {
            stones: None,
            previous: bodies.clone(),
            current: bodies,
            craft_present: true,
            tick: 0,
            observe: None,
            #[cfg(target_arch = "wasm32")]
            reply_ages: std::collections::VecDeque::new(),
            #[cfg(target_arch = "wasm32")]
            wake_sample: None,
        }));
        let draw = Draw::new(Arc::clone(&fleet), opaque, count).reflected();
        (Self { fleet }, Box::new(draw))
    }

    /// Move a body to a new pose for the next frame.
    ///
    /// # Panics
    /// Panics if the fleet lock was poisoned.
    pub fn place(&self, index: usize, position: DVec3, rotation: glam::DQuat) {
        let mut fleet = self.fleet.lock().expect("floating fleet");
        if let Some(body) = fleet.previous.get_mut(index) {
            body.position = position;
            body.rotation = rotation;
        }
        if let Some(body) = fleet.current.get_mut(index) {
            body.position = position;
            body.rotation = rotation;
        }
    }
}
