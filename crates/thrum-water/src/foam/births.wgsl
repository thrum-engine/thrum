struct Parcel {
    stocks: vec4<f32>,
    movement: vec4<f32>, // displacement in cells, diffusivity weight, shore birth rate
}
@group(0) @binding(11) var<storage, read_write> parcels: array<Parcel>;

struct FilteredWave {
    height: f32,
    differential: vec3<f32>,
    horizontal: vec2<f32>,
    velocity: vec3<f32>,
}
fn still_wave() -> FilteredWave {
    var wave: FilteredWave;
    wave.differential = vec3(1., 0., 1.);
    return wave;
}
fn add_births(stocks: vec4<f32>, rates: vec4<f32>, dt: f32) -> vec4<f32> {
    let room = max(0.0, 1.0 - stocks.y - stocks.z);
    return stocks + max(vec4(0.0), vec4(1.0 - stocks.x, room, 0.0, 1.0 - stocks.w)) * (1.0 - exp(-rates * dt));
}
// Slower than this, m/s, water and a hull pass each other without whitening.
const QUIET_SPEED: f32 = 0.22;
// Water that waves move past a hull laps at it up to the first of these speeds, m/s, and whitens
// against it from the second, near which a wave of five metres breaks. The ripple of a boat that
// settles into still water stays below both.
const LAPPING_SPEEDS = vec2<f32>(1.0, 1.4);

fn jet_births(hull: FoamHull, at: vec2<f32>, current: vec2<f32>, spacing: f32,
              drift: ptr<function, vec2<f32>>) -> vec4<f32> {
    var rates = vec4(0.);
    if hull.extent_rate.w > 0.0 {
        let wash = propeller_wash(hull, at, current, spacing);
        *drift += wash.xy;
        // The jet entrains air below the surface. Only the exposed
        // circular segment can whip foam straight onto the surface.
        // Limit that supply to one renewal per disk gravity time.
        let radius = propeller_radius(hull);
        if wash.z > 0. && hull.extent_rate.w < radius {
            let h = hull.extent_rate.w / radius;
            let exposed = (acos(h) - h * sqrt(max(0., 1. - h * h))) / 3.14159265;
            let renewal = sqrt(radius / 9.81);
            rates.y += exposed * (1. - exp(-0.53 * wash.z * renewal)) / renewal;
        }
        rates.x += HULL_AIR_SHARE * wash.z;
        rates.w += 0.04 * wash.z;
    }
    return rates;
}

fn swept_births(hull: FoamHull, local: vec2<f32>, current: vec2<f32>, ambient: vec2<f32>,
                spacing: f32, drift: ptr<function, vec2<f32>>) -> vec4<f32> {
    var rates = vec4(0.);
    let channels = hull_sweep(hull, local, current, ambient, spacing, drift);
    rates += vec4(HULL_AIR_SHARE, 0.60, 0.0, 0.047) * channels.x
        + vec4(HULL_AIR_SHARE, 0.70 * channels.w, 0.0, 0.12) * channels.y;
    rates.w += channels.z;
    return rates;
}

fn hull_births(point: vec2<f32>, ambient: vec2<f32>, orbital: vec2<f32>, spacing: f32,
               drift: ptr<function, vec2<f32>>) -> vec4<f32> {
    let current = ambient + orbital;
    // A fixed obstruction sheds on the downstream side of the current.
    // Moving hulls retain their contact and stern sources.
    let passing = ambient + orbital
        * smoothstep(LAPPING_SPEEDS.x, LAPPING_SPEEDS.y, length(orbital));
    let flow = length(passing);
    var rates = vec4(0.0);
    for (var index = 0u; index < foam_settings.banks.z; index++) {
        let hull = foam_settings.hulls[index];
        let at = point - hull.location_axis.xy + 0.5 * foam_settings.time_wind.x * hull.velocity.xy;
        let ext = hull.extent_rate.xy;
        let reach = 5.0 + ext.x;
        if dot(at, at) > reach * reach { continue; }
        rates += jet_births(hull, at, current, spacing, drift);
        let fixed = all(hull.velocity.xy == vec2(0.0));
        if fixed && flow > 0.0 {
            let downstream = passing / flow;
            let along = dot(at, downstream);
            let across = dot(at, vec2(-downstream.y, downstream.x));
            let behind = along - ext.x * 0.5;
            if behind > 0.0 {
                let span = across / (ext.y + 0.14 * behind);
                let core = exp(-0.85 * behind - span * span);
                let contact = 1.0 + 0.85 * exp(-3.2 * behind);
                let birth = min(3.3, 1.45 * flow * flow) * core * contact;
                rates += vec4(HULL_AIR_SHARE, 0.72, 0.0, 0.14) * birth;
            }
            // Waves still leave the dent below it to be kept out of the breaking.
            if any(ambient != vec2(0.0)) { continue; }
        }
        let direction = hull.location_axis.zw;
        let local = vec2(dot(at, direction), dot(at, vec2(-direction.y, direction.x)));
        if hull_driven(hull) {
            rates += swept_births(hull, local, current, ambient, spacing, drift);
            continue;
        }
        let speed = select(max(0.0, length(hull.velocity.xy - passing) - QUIET_SPEED), 0.0, fixed);
        let edge = length(local / (ext + spacing * 0.25));
        let contact = exp(-16.0 * (edge - 0.85) * (edge - 0.85)) * speed * speed;
        let aft = max(0.0, -local.x - ext.x * 0.7);
        let aft_span = local.y / (ext.y + 0.35 + aft * 0.13);
        let stern = select(0.0, exp(-0.85 * aft - aft_span * aft_span), aft >= 0.0);
        let work = select(0.0, max(0.0, hull.extent_rate.z - 25.0) * 0.00016 * stern, local.x <= -ext.x * 0.7);
        // These are swept-area rates too. Keep the same cost for a
        // submerged air column with or without a propeller.
        rates += vec4(HULL_AIR_SHARE * (contact + work),
            0.32 * contact + 0.8 * work, 0.0, 0.14 * work);
        // The stationary pressure dent and its settling transient carry no
        // horizontal drag power. Exclude that footprint from wake breaking.
        if speed == 0.0 && work == 0.0 {
            rates.z = max(rates.z, 1.0 - smoothstep(1.55, 2.45, edge));
        }
    }
    // A contact brings joules, once. Spread them over the ring where
    // the cavity turns up. Scaling the radius to grid resolution alone
    // would change the total energy on every level.
    for (var i = 0u; i < u32(foam_settings.hold.w); i++) {
        let hit = foam_settings.strikes[i];
        let r = max(0.02, hit.z);
        let d = point - hit.xy;
        let width = max(0.55*r, 0.65*spacing);
        let centre = 0.74*r;
        let bound = centre + 3.25*width;
        if dot(d, d) > bound*bound { continue; }
        // Integral of exp(-0.5*((distance-centre)/width)^2) over
        // the plane. The second term uses the positive half of erf.
        let a = centre / width;
        let erf = sqrt(1.0 - exp(-0.63662*a*a));
        let area = 6.2831853 * width*width * (exp(-0.5*a*a) + 1.253314*a*(1.0 + erf));
        let offset = (length(d) - centre) / width;
        let work = foam_settings.release[i].w * exp(-0.5*offset*offset) / area;
        let film = work * CHART_LOSS_BIRTH_RATE;
        rates += vec4(work * AIR_PER_WORK, film, 0.0, 0.14*film) / max(0.0001, foam_settings.time_wind.x);
    }
    return rates;
}

fn swash_bed_slope(cell: Cell) -> vec2<f32> {
    let h = cell.heights;
    return vec2(mix(h.y - h.x, h.w - h.z, cell.uv.y),
        mix(h.z - h.x, h.w - h.y, cell.uv.x)) / map.origin_spacing_margin.z;
}

fn swash_drift(slope: vec2<f32>, upward: f32, depth: f32, swash: f32) -> vec2<f32> {
    let speed = min(sqrt(9.81 * swash), max(0.0, upward) / max(0.001, length(slope)));
    return -normalize(slope + vec2(1e-8)) * speed * (1.0 - smoothstep(0.0, 0.27 * swash, depth));
}
