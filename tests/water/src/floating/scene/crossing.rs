//! A second launch whose course cuts across the first one's.
//! Both post their actual reactions to the same water every tick.

use super::{Body, Hull};
use glam::DVec3;
use thrum_scene_kit::sky::Camera;

pub(super) fn fleet(leader: Body, level: f64, heading: f64) -> [Body; 3] {
    let course = leader.rotation * DVec3::X;
    let across = course.cross(DVec3::Y);
    let at = |along: f64, side: f64| {
        let p = leader.position + course * along + across * side;
        [p.x, p.z]
    };
    // At 6 m/s the observer arrives 1.75 s after the launch.
    // The marker buoys sit clear of both courses.
    let mut launch = Body::new(
        1,
        Hull::Craft,
        at(30., -20.8),
        level,
        heading - std::f64::consts::FRAC_PI_2,
    );
    launch.propulsion = across * 6.4;
    launch.velocity = launch.propulsion;
    [
        launch,
        Body::new(2, Hull::Float, at(24., -5.5), level, 0.),
        Body::new(3, Hull::Float, at(36., -5.5), level, 0.),
    ]
}

pub(super) fn camera(centre: DVec3, heading: DVec3) -> Camera {
    let across = heading.cross(DVec3::Y);
    let eye = centre - 6.2 * heading + 6.4 * across + 3.4 * DVec3::Y;
    let look = centre + 3.2 * heading;
    Camera::look_at(eye.as_vec3().to_array(), look.as_vec3().to_array(), 58.)
}
