//! Local light values, admission and the records shared by clusters and ray hits.
use crate::{error::RenderError, records::LocalSource};
use bytemuck::bytes_of;
use glam::Vec3;

/// The most lamps with a map. The rest shine through what is in their way.
pub(crate) const MAPS: usize = 32;
/// One finite-radius local source. Position is in world coordinates and intensity is linear
/// RGB candela.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SyntheticPointLight {
    /// World-space position.
    pub position: [f32; 3],
    /// Positive finite influence radius in world units.
    pub radius: f32,
    /// Finite nonnegative RGB intensity.
    pub candela: [f32; 3],
    /// The cone the light leaves in. `None` shines all round.
    pub cone: Option<LightCone>,
    /// The box the glowing body fills, as the way from the position to the middle of three of its
    /// faces, in world units and square to one another. Nothing inside the box shades the light,
    /// so a lamp shines out of the model it is drawn with. All zero is a point.
    pub body: [[f32; 3]; 3],
    /// Set for a lamp in somebody's hand, which is close to the eye or to a body all the time.
    pub carried: Option<CarriedLight>,
}

/// What sets a lamp in somebody's hand apart from one that hangs in a room.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CarriedLight {
    /// The light of a point grows without end as a surface comes up to it, and a lantern held up to
    /// a wall burns a white hole in it. This one comes to no more than it gives at this distance,
    /// in world units.
    pub soft: f32,
    /// Where the lamp is drawn in the hand of the player whose eye this is. What is drawn that close
    /// ([`SyntheticView::with_hand`](crate::synthetic::SyntheticView::with_hand)) takes its light from there, and no shadow.
    pub hand: Option<[f32; 3]>,
    /// Where whoever carries it stands. They do not shade it, nor what they wear and hold.
    pub carrier: Option<Carrier>,
}

impl CarriedLight {
    pub(crate) fn valid(self) -> bool {
        (0.0..=MAX_LIGHT_RADIUS).contains(&self.soft)
            && self.hand.is_none_or(|at| Vec3::from_array(at).is_finite())
            && self.carrier.is_none_or(|carrier| carrier.valid())
    }
}

/// The upright cylinder that somebody who carries a lamp stands in. It tells one carrier from another: what is
/// left out of a lamp's shadows is what the picture says is carried ([`PictureRows::of_carrier`],
/// [`RAY_OF_CARRIER`]) and stands here. A wall that has its origin here shades like any other.
///
/// [`PictureRows::of_carrier`]: crate::synthetic::PictureRows::of_carrier
/// [`RAY_OF_CARRIER`]: crate::contribution::RAY_OF_CARRIER
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Carrier {
    /// The middle of its lower end, in world space.
    pub foot: [f32; 3],
    /// Its radius, in world units.
    pub radius: f32,
    /// Its height, in world units.
    pub height: f32,
}

impl Carrier {
    /// Whether somebody who carries a lamp, or what they wear or hold, is the carrier of this one when it
    /// stands at a place.
    pub(crate) fn holds(&self, lamp: [f32; 3], at: [f32; 3]) -> bool {
        let [x, y, z] = std::array::from_fn(|axis| at[axis] - self.foot[axis]);
        x.hypot(z) <= self.radius && (-SOLE..=self.height).contains(&y)
            || Vec3::from_array(lamp).distance(Vec3::from_array(at)) <= HELD_BY
    }

    fn valid(&self) -> bool {
        Vec3::from_array(self.foot).is_finite()
            && [self.radius, self.height]
                .iter()
                .all(|size| size.is_finite() && *size >= 0.0)
    }
}

/// How far below the foot of a carrier what they wear may start, in world units.
const SOLE: f32 = 0.05;
/// How far from the flame the middle of what it is held by may be, in world units: the stick of a torch, or the
/// frame of a lantern.
const HELD_BY: f32 = 0.3;
/// What is in the hand is drawn at no more than a quarter of its distance, so its light is as soft
/// as if it stood this far from the lamp, in world units.
const IN_HAND: f32 = 1.2;

/// The spread of a light that shines one way.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LightCone {
    /// Unit world direction the light travels along the middle of its cone.
    pub direction: [f32; 3],
    /// Angle from the middle to where the light starts to fall, in radians.
    pub inner: f32,
    /// Angle from the middle to where no light is left, in radians, above `inner` and at most π.
    pub outer: f32,
}

impl LightCone {
    /// The lane the shader multiplies by the direction from the light: an axis scaled so that the
    /// product runs from zero at the outer angle to one at the inner.
    pub(crate) fn lane(self) -> [f32; 4] {
        let (outer, inner) = (self.outer.cos(), self.inner.cos());
        let scale = 1.0 / (inner - outer);
        (Vec3::from_array(self.direction) * scale)
            .extend(-outer * scale)
            .to_array()
    }

    fn valid(self) -> bool {
        (Vec3::from_array(self.direction).length_squared() - 1.0).abs() < 1e-3
            && self.inner >= 0.0
            && self.outer <= std::f32::consts::PI
            && self.inner.cos() - self.outer.cos() > 1e-4
    }
}

/// The largest intensity a light may have in one channel, in candela: a stadium floodlight's.
pub const MAX_CANDELA: f32 = 100_000.0;
/// The largest reach a light may have, in world units.
pub const MAX_LIGHT_RADIUS: f32 = 128.0;
/// The least a light's body may measure from its middle to a face, in world units.
const MIN_BODY: f32 = 1e-4;

impl SyntheticPointLight {
    /// A light that is off, all round and with no body: what an unused place holds, and what a
    /// light names only its own values over.
    pub const DARK: Self = Self {
        position: [0.0; 3],
        radius: 1.0,
        candela: [0.0; 3],
        cone: None,
        body: [[0.0; 3]; 3],
        carried: None,
    };

    /// Whether it gives any light.
    pub(crate) fn is_lit(&self) -> bool {
        self.radius > 0.0 && self.candela.iter().any(|channel| *channel > 0.0)
    }

    /// The body's axes, each scaled so that its product with an offset from the position is one at
    /// the face it points at. A point has none.
    pub(crate) fn body_lanes(&self) -> [[f32; 4]; 3] {
        self.body.map(|axis| {
            let axis = Vec3::from_array(axis);
            (axis / axis.length_squared().max(f32::MIN_POSITIVE))
                .extend(0.0)
                .to_array()
        })
    }

    /// Whether the body is a point or a box with a size on every axis.
    fn has_valid_body(&self) -> bool {
        let sizes = self.body.map(|axis| Vec3::from_array(axis).length());
        sizes.iter().all(|size| *size == 0.0)
            || sizes
                .iter()
                .all(|size| (MIN_BODY..=MAX_LIGHT_RADIUS).contains(size))
    }

    /// How much its light matters to a picture taken from `eye`: brighter and nearer matters more.
    pub(crate) fn matters_from(&self, eye: Vec3) -> f32 {
        let away = (Vec3::from_array(self.position) - eye).length_squared();
        Vec3::from_array(self.candela).max_element() / (1.0 + away)
    }

    /// The smallest sphere round everything the light reaches. A narrow cone's is much smaller
    /// than its whole radius, which keeps it out of the cells behind and beside it.
    pub(crate) fn reach(self) -> ([f32; 3], f32) {
        match self.cone {
            Some(cone) if cone.outer < std::f32::consts::FRAC_PI_4 => {
                let half = self.radius / (2.0 * cone.outer.cos());
                let centre =
                    Vec3::from_array(self.position) + Vec3::from_array(cone.direction) * half;
                (centre.to_array(), half)
            }
            _ => (self.position, self.radius),
        }
    }
}

pub(crate) fn validate(light: SyntheticPointLight) -> Result<(), RenderError> {
    if !light.position.iter().all(|v| v.is_finite())
        || !(0.0..=MAX_LIGHT_RADIUS).contains(&light.radius)
        || light.radius == 0.0
        || !light.has_valid_body()
        || !light.carried.is_none_or(CarriedLight::valid)
        || !light.cone.is_none_or(LightCone::valid)
        || !light
            .candela
            .iter()
            .all(|v| v.is_finite() && (0.0..=MAX_CANDELA).contains(v))
    {
        return Err(RenderError::InvalidLighting);
    }
    Ok(())
}

/// Six lanes for each of the sixteen lamps that light a ray's hit.
pub(crate) const HIT_LAMP_LANES: usize = 96;

/// The lamps that a ray's hit is lit by: the ones that matter most from `eye`, packed for the
/// ray config, and how many there are.
pub(crate) fn hit_lamps(
    lights: &[SyntheticPointLight],
    eye: Vec3,
) -> ([[f32; 4]; HIT_LAMP_LANES], u32) {
    let mut lit: Vec<_> = lights.iter().filter(|light| light.is_lit()).collect();
    let mut packed = [[0.0; 4]; HIT_LAMP_LANES];
    let most = packed.len() / 6;
    if lit.len() > most {
        lit.select_nth_unstable_by(most, |a, b| {
            b.matters_from(eye).total_cmp(&a.matters_from(eye))
        });
        lit.truncate(most);
    }
    for (lanes, light) in packed.as_chunks_mut::<6>().0.iter_mut().zip(&lit) {
        let LocalSource {
            position_radius,
            candela,
            cone,
            hand: _,
        } = local_source(**light);
        let [x, y, z] = light.body_lanes();
        *lanes = [position_radius, candela, cone, x, y, z];
    }
    (packed, u32::try_from(lit.len()).unwrap_or(u32::MAX))
}

pub(crate) fn pack_light(light: SyntheticPointLight, out: &mut Vec<u8>) {
    out.extend_from_slice(bytes_of(&local_source(light)));
}

fn local_source(light: SyntheticPointLight) -> LocalSource {
    let carried = light.carried.unwrap_or_default();
    LocalSource {
        position_radius: Vec3::from_array(light.position)
            .extend(light.radius)
            .to_array(),
        candela: Vec3::from_array(light.candela)
            .extend(carried.soft.powi(2))
            .to_array(),
        cone: light.cone.map_or([0.0, 0.0, 0.0, 1.0], LightCone::lane),
        hand: carried.hand.map_or([0.0; 4], |at| {
            Vec3::from_array(at).extend(IN_HAND * IN_HAND).to_array()
        }),
    }
}
