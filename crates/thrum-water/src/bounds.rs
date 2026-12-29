//! Conservative displacement bounds used at load time and across wave transitions.
use thrum_sea_model::Spectrum;
use thrum_water_model::Map;

pub(super) fn offshore_bound(spectrum: &Spectrum, chop: f64) -> [f32; 2] {
    let amplitude =
        |band: &[thrum_sea_model::Component]| band.iter().map(|wave| wave.amplitude).sum::<f64>();
    let long = amplitude(&spectrum.long);
    let short = spectrum
        .cascades
        .iter()
        .flat_map(thrum_sea_model::Cascade::components)
        .map(|component| component.amplitude)
        .sum::<f64>();
    offshore_displacement(long, short, chop)
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "round outward to GPU world metres"
)]
pub(super) fn offshore_displacement(long: f64, short: f64, chop: f64) -> [f32; 2] {
    // All gain and filter weights on these open-water vertices are at
    // most one. The Fourier cascades have unit horizontal choppiness.
    [long * chop + short, long + short].map(|bound| (bound.mul_add(1.05, 0.05) as f32).next_up())
}

fn surf_amplitude(surf: &thrum_water_model::SurfProfile, spectrum: &Spectrum) -> f64 {
    spectrum
        .long
        .iter()
        .map(|wave| {
            let [x, z] = wave.wave_vector;
            wave.amplitude * thrum_water_model::shoaling(x.hypot(z), surf.lag_floor).max(1.0)
        })
        .sum()
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "round outward to GPU world metres"
)]
pub(super) fn lens_ambient_reach(spectrum: &Spectrum, chop: f64) -> f32 {
    let long = spectrum.long.iter().map(|wave| wave.amplitude).sum::<f64>();
    let short: f64 = spectrum
        .cascades
        .iter()
        .map(|cascade| {
            let amplitude = cascade
                .components()
                .iter()
                .map(|wave| wave.amplitude)
                .sum::<f64>();
            amplitude * crate::underwater::cascade_geometry_weight(cascade.length(), 0.25)
        })
        .sum();
    ((long * chop + short).mul_add(1.05, 0.05) as f32).next_up()
}

pub(super) fn surf_horizontal(
    surf: &thrum_water_model::SurfProfile,
    spectrum: &Spectrum,
    ambient: f32,
    chop: f64,
) -> f64 {
    // The phase vector is normalised for chop and throw. Every blend and
    // depth limiter is bounded by one. Include the ambient cascade reach.
    (((chop + surf.section.maximum_throw()) * surf_amplitude(surf, spectrum)).max(
        surf.section
            .breaker()
            .map_or(0.0, thrum_water_model::BreakerRun::reach),
    ) * 1.05
        + f64::from(ambient)
        + 0.05)
        .next_up()
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "round outward to GPU world metres"
)]
pub(super) fn surf_cache_bounds(
    map: &Map,
    spectrum: &Spectrum,
    ambient: [f32; 2],
    chop: f64,
) -> Option<[f32; 3]> {
    let surf = map.surf_profile()?;
    let bodies = (0..).map_while(|index| map.body(index));
    let mut limits = [f64::INFINITY, f64::NEG_INFINITY];
    for body in bodies {
        if matches!(body.kind, thrum_water_model::BodyKind::Chart(_)) {
            // A chart can edit its sampled levels independently of these bounds.
            return None;
        }
        limits[0] = limits[0].min(body.level + body.stage.min);
        limits[1] = limits[1].max(body.level + body.stage.max);
    }
    let height_factor = surf
        .section
        .rows()
        .flat_map(|(_, row)| row)
        .map(|point| point.height.abs())
        .fold(1.0_f64, f64::max);
    let amplitude = surf_amplitude(surf, spectrum);
    let pulse = surf
        .section
        .breaker()
        .map_or(0.0, thrum_water_model::BreakerRun::vertical_reach);
    let wave_height = (height_factor * amplitude).max(pulse) * 1.05 + f64::from(ambient[1]) + 1.0;
    let swash = map.profile().margin_height;
    let highest_bed = map
        .bed()
        .heights()
        .iter()
        .copied()
        .fold(f64::NEG_INFINITY, f64::max);
    // Overlap can lift the surface from the displaced bed; outside the
    // overlap, the section and contour stay inside the wave and swash bounds.
    let lo = ((limits[0] - wave_height - swash) as f32).next_down();
    let hi = ((limits[1].max(highest_bed) + wave_height + swash) as f32).next_up();
    let horizontal = (surf_horizontal(surf, spectrum, ambient[0], chop) as f32).next_up();
    [lo, hi, horizontal]
        .iter()
        .all(|bound| bound.is_finite())
        .then_some([lo, hi, horizontal.next_up()])
}
