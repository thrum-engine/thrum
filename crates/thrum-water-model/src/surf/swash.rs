//! Height and displacement across the swash band.
pub(super) const SWASH_C: f64 = 0.6 / (2.0 * std::f64::consts::SQRT_2);

pub(super) const INNER: f64 = 0.35;
pub(super) const OUTER: f64 = 0.85;

/// Both the full sheet and its projected bound must reserve the same
/// share for the moving contour. The breaker already includes run-up.
pub(super) fn contour_share(support: f64, depth: f64, swash: f64, resolved: f64) -> f64 {
    let ordinary = smooth((depth / swash - INNER) / (OUTER - INNER));
    support * (1.0 - ordinary) * (1.0 - resolved)
}

pub(super) fn swash_fade(depth: f64, swash: f64) -> f64 {
    if swash > 0.0 {
        let draw = SWASH_C * swash / (1.0 - SWASH_C);
        smooth((depth - draw) / (0.5 * swash - draw))
    } else {
        f64::from(depth > 0.0)
    }
}

pub(super) fn smooth(x: f64) -> f64 {
    let t = x.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

pub(super) fn short_geometry_weight(depth: f64, swash: f64, thickness: f64) -> f64 {
    if swash > 0.0 {
        smooth((depth / swash - 0.85) / (1.3 - 0.85))
            * smooth((thickness / swash - 0.12) / (0.4 - 0.12))
    } else {
        1.0
    }
}

pub(super) fn wet_floor(thickness: f64, swash: f64) -> f64 {
    let floor = 0.08 * swash;
    let knee = 0.15 * swash;
    if thickness >= floor + knee {
        return thickness;
    }
    let t = ((thickness - floor) / knee).max(0.0);
    floor + knee * t * t * (2.0 - t)
}
