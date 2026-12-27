//! Same sealed box with four different ballast loads. The shell serves
//! both the pressure integrator and the draw, in the same orientation.
use super::{BodyAnswers, BodyQuery, DVec3, FOCUS, ID, Pose, QueryPoint, Surface};
use glam::DQuat;
use thrum_core::{StableId, profile::Number as N};
use thrum_dynamics3d::{
    Body, BodyEntry, BodyShape, BodyStep, ContactEvent, Contacts, FixedLevel, Heightfield,
    LevelInput, Mass, PieceBuilder, Settings, Turn, Vector3,
};
use thrum_water::interaction::{Collision, Mailbox};
use thrum_water_model::{Bed, BodyMotion, Impulse, WaterHull, WaterLoad};

#[cfg(test)]
mod tests;

const SIDE: f64 = 0.4;
const BALLAST: f64 = -0.07;
const MASSES: [f64; 4] = [16., 32., 48., 86.4];

pub(in crate::floating) fn shell() -> Vec<[[f64; 3]; 3]> {
    let corner = |n: u8| {
        [1, 2, 4].map(|mask| {
            if n & mask == 0 {
                -0.5 * SIDE
            } else {
                0.5 * SIDE
            }
        })
    };
    let mut faces = Vec::with_capacity(12);
    for ids in [
        [0, 2, 3, 1],
        [4, 5, 7, 6],
        [1, 3, 7, 5],
        [0, 4, 6, 2],
        [0, 1, 5, 4],
        [2, 6, 7, 3],
    ] {
        let [a, b, c, d] = ids.map(corner);
        faces.extend([[a, b, c], [c, d, a]]);
    }
    faces
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "rigid body and query use binary32"
)]
fn n(value: f64) -> N {
    N::literal(value as f32)
}
fn number(value: N) -> f64 {
    f64::from(f32::from_bits(value.to_bits()))
}
fn vector([x, y, z]: [f64; 3]) -> Vector3 {
    Vector3 {
        x: n(x),
        y: n(y),
        z: n(z),
    }
}
fn world(p: Vector3) -> DVec3 {
    DVec3::new(number(p.x), number(p.y), number(p.z))
}

#[derive(Clone, Copy)]
struct Transform {
    centre: DVec3,
    rotation: DQuat,
}
impl Transform {
    fn body(b: &Body) -> Self {
        let q = b.turn;
        Self {
            centre: world(b.position),
            rotation: DQuat::from_xyzw(number(q.x), number(q.y), number(q.z), number(q.w))
                .normalize(),
        }
    }
    fn pose(self, after: Self, alpha: f64) -> Pose {
        let rotation = self.rotation.slerp(after.rotation, alpha);
        let radii = DVec3::splat(0.5 * SIDE);
        Pose {
            centre: self.centre.lerp(after.centre, alpha),
            rotation,
            radii,
            extents: glam::DMat3::from_quat(rotation).abs() * radii,
        }
    }
}

fn spawn(slot: u32, mass: f64, level: f64) -> BodyEntry {
    let x = FOCUS[0] + (f64::from(slot) - 1.5) * 0.85;
    let shape = BodyShape::Cuboid {
        half_extents: vector([0.5 * SIDE; 3]),
    };
    let mut m = Mass::from_shape(&shape, n(mass / SIDE.powi(3))).expect("positive density");
    // All four carry ballast low in the sealed compartment.
    m.centre = vector([0., BALLAST, 0.]);
    let body = Body::dynamic(
        shape,
        m,
        vector([x, level + 0.5 * SIDE + 0.38, FOCUS[1]]),
        Turn::IDENTITY,
    )
    .expect("cargo");
    BodyEntry {
        id: StableId(u128::from(ID + slot)),
        body,
    }
}

struct Hull {
    id: u32,
    shell: WaterHull,
    before: Transform,
    mark: [f64; 2],
    load: WaterLoad,
    entering: bool,
}

pub(in crate::floating) struct Group {
    level: f64,
    bodies: Vec<BodyEntry>,
    hulls: Vec<Hull>,
    solver: BodyStep,
    contacts: Contacts,
    events: Vec<ContactEvent>,
    bed: FixedLevel,
}

impl Group {
    pub(super) fn new(level: f64, bed: &Bed) -> Self {
        let (origin, spacing, size) = bed.lattice();
        let [nx, nz] = size.map(|u| i32::try_from(u).expect("lake bed"));
        let heights = bed.heights().iter().copied().map(n).collect();
        let ground = Heightfield::new(
            nx,
            nz,
            n(spacing),
            vector([origin[0], 0., origin[1]]),
            heights,
        )
        .expect("finite lake bed");
        let patch = PieceBuilder::default()
            .heightfield(0, ground)
            .expect("terrain");
        let mut group = Self {
            level,
            bodies: Vec::new(),
            hulls: Vec::new(),
            solver: BodyStep::new(),
            contacts: Contacts::default(),
            events: Vec::new(),
            bed: FixedLevel::assemble(&[patch]),
        };
        group.reset();
        group
    }

    fn reset(&mut self) {
        self.contacts = Contacts::default();
        self.solver = BodyStep::new();
        self.bodies.clear();
        self.hulls.clear();
        for (slot, mass) in (0u32..).zip(MASSES) {
            let entry = spawn(slot, mass, self.level);
            let mut faces = shell();
            for point in faces.iter_mut().flatten() {
                point[1] -= BALLAST;
            }
            self.hulls.push(Hull {
                shell: WaterHull::new(faces, mass).expect("positive displaced volume"),
                id: ID + slot,
                before: Transform::body(&entry.body),
                mark: [-1.; 2],
                load: WaterLoad::default(),
                entering: false,
            });
            self.bodies.push(entry);
        }
    }

    pub(super) fn poses(&self, alpha: f64) -> impl Iterator<Item = Pose> {
        self.bodies
            .iter()
            .zip(&self.hulls)
            .map(move |(entry, h)| h.before.pose(Transform::body(&entry.body), alpha))
    }

    pub(super) fn wet_mark(&self, index: usize, alpha: f64) -> f64 {
        let [a, b] = self.hulls[index].mark;
        a + (b - a) * alpha
    }

    #[expect(clippy::cast_possible_truncation, reason = "GPU surface positions")]
    pub(super) fn requests(&self, tick: u64, dt: f64) -> impl Iterator<Item = BodyQuery> {
        self.bodies.iter().zip(&self.hulls).map(move |(entry, h)| {
            let p = world(entry.body.position) + world(entry.body.linear) * (2. * dt);
            BodyQuery {
                id: h.id,
                generation: 0,
                points: vec![QueryPoint {
                    position: [p.x as f32, p.z as f32],
                    radius: (0.5 * SIDE) as f32,
                    use_tick: tick + 2,
                }],
            }
        })
    }

    pub(super) fn step(
        &mut self,
        tick: u64,
        dt: f64,
        answers: &[BodyAnswers],
        mut fallback: impl FnMut([f64; 2]) -> (Surface, Option<f64>),
    ) {
        if tick == 0 {
            self.reset();
            return;
        }
        for (entry, h) in self.bodies.iter_mut().zip(&mut self.hulls) {
            let b = &mut entry.body;
            let pose = Transform::body(b);
            h.before = pose;
            let at = [pose.centre.x, pose.centre.z];
            let answer = answers.iter().find(|r| r.id == h.id && r.generation == 0);
            let surface = crate::floating::sample_answer(answer, 0, pose.centre)
                .unwrap_or_else(|| fallback(at))
                .0;
            let motion = BodyMotion {
                centre: world(b.centre()).to_array(),
                velocity: world(b.linear).to_array(),
                angular: world(b.angular).to_array(),
            };
            let axes = glam::DMat3::from_quat(pose.rotation).to_cols_array_2d();
            let load = h.shell.load(motion, axes, at, &surface);
            h.entering = h.load.wet_area == 0. && load.dynamic[1] > 0.;
            h.load = load;
            h.mark[0] = h.mark[1];
            if load.wet_area > 0. {
                h.mark[1] = h.mark[0]
                    .max((surface.sample.height - pose.centre.y) / (SIDE * 0.5))
                    .min(1.);
                b.apply_force(vector(load.force));
                b.apply_torque(vector(load.torque));
            }
        }
        let settings = Settings {
            tick: n(dt),
            ..Settings::default()
        };
        self.solver
            .step_with_level(
                tick,
                &settings,
                &mut self.bodies,
                Some(LevelInput {
                    level: &self.bed,
                    layers: 1,
                    friction: n(0.65),
                    restitution: N::ZERO,
                    piece_ids: None,
                    materials: None,
                }),
                &mut self.contacts,
                &mut self.events,
            )
            .expect("finite water and contact forces");
    }

    pub(in crate::floating) fn displace(&self, water: &Mailbox, tick: u64, dt: f64) {
        for h in &self.hulls {
            let radius = h.shell.radius();
            let load = &h.load;
            let id = (1u64 << 63) | (u64::from(h.id) << 1);
            if h.entering
                && let Some([x, _, z]) = load.pressure_centre()
            {
                water.post_collision(
                    Impulse {
                        id,
                        tick,
                        place: [x, z],
                        radius,
                        vertical: load.dynamic[1] * dt,
                    },
                    0.5 * load.dissipation * dt,
                    0.,
                    Collision::Oblique([-load.dynamic[0] * dt, -load.dynamic[2] * dt]),
                );
            } else {
                for v in load.displacements(dt) {
                    water.post_displacement(id | u64::from(v.volume < 0.), tick, radius, v);
                }
            }
        }
    }
}
