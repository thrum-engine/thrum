//! Whether a place lies open to the sky, for what rain wets, wind reaches and the Sun warms.

use super::Level3d;
use crate::{Num, Vec3, num, vec3};

/// How far above a place its cover is looked for. What lies on the ground touches it, and ground that
/// is touched is no roof.
const ABOVE: Num = num(0.1);

impl Level3d<'_> {
    /// Whether nothing of the level is over a place: no solid piece on any layer and no
    /// crown of a [planted](crate::Plants) tree with a trunk. Rain falls there. An entity is no cover,
    /// and neither is a piece that is only [placed](crate::LevelMut3d::place) to be looked at.
    ///
    /// Rain in a wind also comes in from the side, which this does not tell.
    /// ```
    /// use thrum::prelude::*;
    /// #[derive(Component)] struct Fire { heat: Num }
    /// fn drown(level: Level3d, weather: Res<Weather>, mut fires: Query<(&Transform3d, &mut Fire)>, tick: Tick) {
    ///     for (at, mut fire) in &mut fires {
    ///         if level.open_sky(at.position) { fire.heat -= weather.rain_now() / 100 * tick.dt(); }
    ///     }
    /// }
    /// ```
    #[cfg_attr(feature = "dev", track_caller)]
    pub fn open_sky(&self, point: Vec3) -> bool {
        let from = point + vec3(0, ABOVE, 0);
        let mut woods = self.built.woods.iter();
        if woods.any(|(_, wood)| wood.covers(from)) {
            return false;
        }
        // Ground has no overhang, so nothing but a piece is ever over a place that is not in it.
        let top = self.bounds().max.y.max(from.y) + 1;
        self.ray(from, vec3(from.x, top, from.z))
            .first_hit()
            .is_none()
    }
}
