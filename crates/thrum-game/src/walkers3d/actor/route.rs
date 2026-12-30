//! The standing capsule and the route a walker can take from it.
use super::super::ground::{GroundWork, STEP};
use super::Walker3d;
#[cfg(all(feature = "dev", thrum_play))]
use crate::Entity;
use crate::{
    Collider3d, Num, Rot3, Transform3d, Vec3,
    space3d::{Solid, from_point, point},
    vec3,
};

/// The size of a walker from its standing capsule, or what is wrong with it.
pub(super) fn size(
    walker: &Walker3d,
    collider: &Collider3d,
    at: &Transform3d,
) -> Result<(Num, Num), &'static str> {
    if walker.crowded {
        return Err("walks on more than four layers");
    }
    let [part] = collider.parts() else {
        return Err("has a compound collider");
    };
    let Solid::Capsule(radius, half) = part.solid else {
        return Err("has a collider that is no capsule");
    };
    let scale = at.scale.abs();
    let height = (half + radius) * 2;
    let foot = part.offset - vec3(0, height / 2, 0);
    if part.turn != Rot3::IDENTITY || foot.length() > 0.01 {
        return Err("has a capsule that does not stand on its transform");
    }
    if collider.is_sensor() {
        return Err("has a sensor for a collider");
    }
    Ok((radius * scale, height * scale))
}

/// Why no way leads to a goal for somebody who can get as near to it as a place.
pub(super) fn no_way(ground: &GroundWork, sort: usize, goal: Vec3, place: Vec3) -> String {
    let any = ground.ground(sort).toward(point(goal), |_| true);
    let metres = |length: Num| (length.f32() * 100.0).round() / 100.0;
    let Some(any) = any.map(|spot| from_point(spot.at)) else {
        return "there is no ground".to_owned();
    };
    if any.distance(goal) > 2 {
        let off = metres(any.distance(goal));
        return format!("the nearest ground is {off} m away from it");
    }
    let across = vec3(any.x - place.x, 0, any.z - place.z).length();
    let up = any.y - place.y;
    if across < 1.5 && up > STEP {
        let [up, climbs] = [up, STEP].map(metres);
        return format!("a step of {up} m, and it climbs {climbs} m");
    }
    "nothing joins the ground there to where it stands".to_owned()
}

#[cfg(all(feature = "dev", thrum_play))]
impl Walker3d {
    /// The corners of the way it has in mind, for a picture.
    pub(crate) fn way(
        &self,
        ground: &GroundWork,
        collider: &Collider3d,
        at: &Transform3d,
    ) -> Option<Vec<thrum_sim3d::Vector3>> {
        self.order.filter(|_| !self.stands())?;
        let size = size(self, collider, at).ok()?;
        let tried: Vec<Entity> = self.doors.tried().collect();
        let barred = ground.numbers(&tried);
        ground.way_from(size, &self.on, at.position, self.goal, &barred)
    }
}
