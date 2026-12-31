struct PlungeSource { place_axis: vec4<f32>, footprint_rate: vec4<f32> }
struct PlungeSources { count: vec4<u32>, sources: array<PlungeSource> }
@group(0) @binding(PLUNGE_BINDING) var<storage, read> plunge_sources: PlungeSources;

const PLUNGE_SPREAD = 1.15;
const PLUNGE_POWER_LIMIT = 3.3 / CHART_LOSS_BIRTH_RATE;

fn plunge_births(point: vec2<f32>, spacing: f32) -> vec4<f32> {
    var rates = vec2(0.0);
    for (var i = 0u; i < plunge_sources.count.x; i++) {
        let source = plunge_sources.sources[i];
        let delta = point - source.place_axis.xy;
        let reach = 2.0 * spacing + max(source.footprint_rate.x, source.footprint_rate.y);
        if dot(delta, delta) > reach * reach {
            continue;
        }
        let across = source.place_axis.zw;
        let offset = vec2(dot(delta, across), dot(delta, vec2(-across.y, across.x)));
        let extent = max(source.footprint_rate.xy, vec2(spacing)) * 0.5;
        let standard = offset / extent;
        let clock = water.carriage.w;
        let phase = 4.35 * standard.x + dot(source.place_axis.xy, vec2(0.42, 0.67));
        let churn = 1.0 + 0.44 * sin(phase + 6.3 * clock) * cos(2.4 * standard.y - 3.1 * clock);
        let spread = exp(-PLUNGE_SPREAD * dot(standard, standard));
        let dilution = source.footprint_rate.x * source.footprint_rate.y / (4.0 * extent.x * extent.y);
        rates += spread * churn * dilution * source.footprint_rate.zw;
    }
    // Keep the receiver's limit on local work. Entraining an air
    // column costs more than covering a square metre with film.
    let power = min(rates, vec2(PLUNGE_POWER_LIMIT));
    return vec4(power * vec2(AIR_PER_WORK, CHART_LOSS_BIRTH_RATE), 0.0, 0.0);
}

// The first survey of a running fall includes water that has already
// arrived. Integrate the recent supply at its landing, carried by the
// receiving current. No fictitious ticks, kicks or fresh gameplay hits.
@compute @workgroup_size(8, 8)
fn prime_plunge(@builtin(global_invocation_id) id: vec3<u32>) {
    let level = id.z;
    let local = vec2<i32>(id.xy);
    if plunge_sources.count.x == 0u || !foam_inside(local) { return; }
    let spacing = FOAM_SPACING[level];
    let point = (vec2<f32>(foam_settings.origins[2u + level].xy + local) + 0.5) * spacing;
    let row = map_sample(point);
    if row.body == NO_BODY || (row.has_bed && row.row.water.x <= row.bed) { return; }

    // Three rise times. Smaller intervals near the impact preserve
    // the thin, fresh band on top of the older, dispersed foam.
    const HISTORY = 3.0 * 2.4;
    const BINS = 8u;
    let drift = row.row.water.yz + 0.027 * foam_settings.time_wind.zw;
    let reach = HISTORY * length(drift);
    let river = river_film(row.body);
    var sum = vec4(0.);
    for (var i = 0u; i < plunge_sources.count.x; i++) {
        let source = plunge_sources.sources[i];
        let delta = point - source.place_axis.xy;
        let size = source.footprint_rate.xy;
        let extent = max(size, vec2(spacing)) * 0.5;
        let radius = reach + 6.0 + 2.0 * max(extent.x, extent.y);
        if dot(delta, delta) > radius * radius { continue; }
        // Never paint a neighbouring reach, including the river above the cliff.
        if map_sample(source.place_axis.xy).body != row.body { continue; }
        let across = source.place_axis.zw;
        let along = vec2(-across.y, across.x);
        let offset = vec2(dot(delta, across), dot(delta, along));
        let velocity = vec2(dot(drift, across), dot(drift, along));
        let area = extent.x * extent.y;
        let peak = source.footprint_rate.zw * (size.x * size.y / (4.0 * area));
        // Area of a Gaussian clipped at the same local power limit as
        // plunge_births. Apply the limit before spreading the footprint.
        let limit = PLUNGE_POWER_LIMIT;
        let work = min(peak, vec2(limit)) * (1.0 + log(max(vec2(1.), peak / limit)));
        let rates = work * vec2(AIR_PER_WORK, CHART_LOSS_BIRTH_RATE);
        // Freeze the stock-dependent diffusion near its partially
        // covered value and include linear transport's cell variance.
        let diffusion = vec2(0.10) + 0.5 * spacing * abs(velocity);
        var start = 0.;
        for (var k = 1u; k <= BINS; k++) {
            let t = f32(k) / f32(BINS);
            let stop = HISTORY * t * t;
            let age = 0.5 * (start + stop);
            // Convolution with a heat kernel adds 2 D t to each variance.
            let spread = extent * extent + (4.0 * PLUNGE_SPREAD * age) * diffusion;
            let at = offset - velocity * age;
            let weight = area * inverseSqrt(spread.x * spread.y) * exp(-PLUNGE_SPREAD * dot(at / spread, at));
            let aged = age_stocks(vec4(rates, 0., 0.), age);
            let survival = select(1., exp(-age / 2.54), river);
            sum += vec4(aged.x, aged.yzw * survival) * (weight * (stop - start));
            start = stop;
        }
    }
    // Air and film fill independently. Fresh and older film share the surface.
    let cover = sum.y + sum.z;
    let film = sum.yz * ((1.0 - exp(-cover)) / max(cover, 1e-6));
    let bank = foam_settings.banks.y;
    foam_stocks.stocks[foam_index(bank, level, local)] = vec4(1.0 - exp(-sum.x), film, 0.);
}
