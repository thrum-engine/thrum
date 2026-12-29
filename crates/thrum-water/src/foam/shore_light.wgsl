struct ShoreSupport {
    reach: f32,
    above: f32,
    fade_start: f32,
    residual: bool,
}
// The film needs only the sign of the same wave column the query uses.
// A fixed-point residual bounds the error in rest position and therefore
// in height. Stop as soon as that interval lies entirely on one side of bed.
fn shore_is_wet(point: vec2<f32>, gains: vec4<f32>, depth: f32) -> bool {
    var thickness = depth + wake_at(point, 0.0).x;
    for (var band = 0u; band < 3u; band++) {
        let gain = gains[band + 1u];
        if gain * water.heights[band + 1u] <= 0.0 { continue; }
        let uv = point / water.lengths[band];
        let layer = i32(band * 5u);
        thickness += gain * (periodic_texel(uv, layer, 0).y + periodic_texel(uv, layer + 4, 0).z);
    }
    let gain = gains.x;
    if gain == 0.0 || abs(thickness) > gain * foam_settings.long_bounds.x + 0.0001 {
        return thickness > 0.0;
    }
    let chop = foam_settings.camera.w;
    let slope = gain * foam_settings.long_bounds.y;
    // Water preparation admits a contraction below 0.9 before depth limiting.
    let contraction = min(0.9 * gain, chop * slope);
    let p = point - foam_settings.camera.xy;
    var offset = vec2(0.0);
    var height = thickness;
    for (var iteration = 0u; iteration < 192u; iteration++) {
        var next = vec2(0.0);
        height = thickness;
        for (var i = 0u; i < foam_settings.banks.w; i++) {
            let c = column_component(i);
            let phase = column_phase(c, p, offset, 0.0);
            let amplitude = gain * c.amplitude;
            height += amplitude * cos(phase);
            next += (amplitude * chop * c.inverse_k * sin(phase)) * c.vector;
        }
        let residual = length(next - offset);
        if abs(height) > (slope / (1.0 - contraction)) * residual + 0.0001 {
            return height > 0.0;
        }
        if residual < 0.00001 { break; }
        offset = next;
    }
    return height > 0.0;
}

fn film_bed(at:vec2<i32>)->f32 {
    let last=vec2<i32>(map.size_count_sea.xy)-vec2(1);
    return textureLoad(bed_map,clamp(at,vec2(0),last),0,0).x;
}

// Follow the surveyed slope under the draining film. The depth
// derivative is constant on each terrain triangle and mirrors the Sun
// as a bright polygon even on a continuous stretch of wet sand.
fn beach_normal(cell:Cell)->vec3<f32>{
    let p=cell.corners;
    let x=vec2(1,0);
    let z=vec2(0,1);
    let h=cell.heights;
    let dx=vec4(h.y-film_bed(p[0]-x),film_bed(p[1]+x)-h.x,
                h.w-film_bed(p[2]-x),film_bed(p[3]+x)-h.z);
    let dz=vec4(h.z-film_bed(p[0]-z),h.w-film_bed(p[1]-z),
                film_bed(p[2]+z)-h.x,film_bed(p[3]+z)-h.y);
    return normalize(vec3(-dot(dx,cell.weights),2.0*map.origin_spacing_margin.z,-dot(dz,cell.weights)));
}

// How far the drawn ground may stand off the map's bed.
const FILM_LIFT: f32 = 0.06;
// How far the film fades out under the water, as a share of the swash.
const FILM_SEAWARD: f32 = 0.46;
// Whether damp ground keeps the film, and measures it from the height of the ground as drawn.

// Whether a body stands at its own level here, and none of what it joins has begun to draw it to theirs.
fn film_unjoined(point: vec2<f32>, body: BodyRecord, level: f32) -> bool {
    for (var e = 0u; e < body.layers.w; e++) {
        let join = body.joins[e];
        let other = map.bodies[u32(join.x)];
        // The level of another river takes a reading of its own.
        if join.z > 0.0 && other.layers.x == 2u { return false; }
        if chart_join_weight(point, body, e, level, other.level.x + other.level.y) > 0.0 { return false; }
    }
    return true;
}

// Whether the film can lie on this ground. The pass covers the picture and the film is a narrow band,
// so this answers most pixels, from a few texels and before the exact lookup. It never says no to a
// pixel that the lookup would give a film: it reads the same level and the same swash, and where
// water joins other water it leaves the answer to the lookup.
fn film_reaches(cell: Cell, point: vec2<f32>) -> bool {
    let most = map.origin_spacing_margin.w;
    let spare = select(0.002, FILM_LIFT, FILM_DAMP);
    for (var id = 0u; id < map.size_count_sea.z; id++) {
        if MAP_CANDIDATES && (cell.candidates & (1u << id)) == 0u { continue; }
        let body = map.bodies[id];
        if body.layers.x > 2u { return true; }
        var row = map_own_row(cell, body);
        if !film_unjoined(point, body, row.water.x) { return true; }
        if body.layers.x == 2u && !chart_contains(cell, body) { row = continued_chart(cell, body, row); }
        let above = cell.bed - row.water.x;
        if above > most + spare || above < -FILM_SEAWARD * most - spare { continue; }
        if FILM_DAMP { return true; }
        let swash = own_swash(cell, id, row.gains);
        if above < select(0.175, 1.0, RUNUP_SURF) * swash + spare
            && above > -FILM_SEAWARD * swash - spare { return true; }
    }
    return false;
}

fn shore_light(ground: vec3f, normal: vec3f, uv: vec2f) -> Output {
    var bed_normal = normal;
    let footprint = length(ground - view.camera_xyz_time.xyz) * view_aux.viewport_inv_viewport.w;
    let cell = map_cell(ground.xz);
    // The depth already on screen must belong to the ground. A hull, a hill
    // in front of the beach, or the visible sheet above the bed masks the film.
    let bed_error = abs(ground.y - cell.bed);
    if !cell.inside || bed_error >= FILM_LIFT || !film_reaches(cell, ground.xz) { discard; }
    let answer = map_sample(ground.xz);
    if answer.body == NO_BODY { discard; }
    let row = surface_row(ground.xz, cell, answer.row, answer.body, true);
    let support = film_support(ground, answer.body, row);
    let reach = support.reach;
    let above = support.above;
    let fade_start = support.fade_start;
    let residual = support.residual;
    let seaward_fade = -FILM_SEAWARD * row.swash;
    let limit = select(reach, row.swash, residual);
    if reach <= 0.0 || above >= limit || above <= seaward_fade { discard; }
    let grounded = 1.0 - smoothstep(0.02, FILM_LIFT, bed_error);
    if residual && cell.inside { bed_normal = beach_normal(cell); }
    let bank_grade = length(bed_normal.xz) / max(bed_normal.y, 1e-5);
    // Surf draws its displaced sheet over the beach film in the next pass.
    // Only the plain surface uses the iteration to mask the film in advance.
    if !SURF_CACHE_ENABLED && shore_is_wet(ground.xz, row.gains, -above) { discard; }
    // Pattern stranded foam separately from the smooth film beneath it.
    let stocks = foam_at(ground.xz, vec2(0.0));
    // Bubbles require wet support. Between them the last wave that
    // covered this spot feeds the residual sheen as it drains.
    let fraction=select(0.,min(1.,stocks.y+stocks.z),residual);
    let seaward=smoothstep(seaward_fade,-0.10*row.swash,above);
    let regular = 1.0 - smoothstep(fade_start, reach, above);
    let coat = shore_coating(ground.xz, row.level, length(bed_normal.xz), regular);
    let sheen = max(fraction, coat) * seaward;
    if sheen<=0. {discard;}
    let openings = foam_noise(ground.xz * vec2(0.87, 1.53));
    let porous = mix(0.10, 0.60, smoothstep(0.22, 0.76, openings));
    let stranded = vec4(stocks.x, stocks.yz * vec2(0.54, 1.0) * porous, stocks.w);
    let mask=select(sheen,seaward,residual);
    let foam = ranked_cover(stranded, ground.xz, footprint) * mask * grounded;
    let v = normalize(view.camera_xyz_time.xyz - ground);
    let ray = reflect(-v, bed_normal);
    let sky = environment_sky_radiance(ray);
    let fresnel = water_fresnel(max(0.0, dot(v, bed_normal)));
    var direct=water_sun(ground);
    if residual {direct*=point_sun_visibility(ground);}
    let sun=environment_sun_direction();
    let incident = environment_diffuse(vec3(0.0, 1.0, 0.0)) + direct * max(0.0, sun.y);
    // The thin film follows the drawn bed, and does not pool on a cut bank.
    // Fade its reflection on grades steeper than the 1:5 beach range.
    let retained_film = 1.0 - smoothstep(0.20, 0.34, bank_grade);
    let reflection = sheen * fresnel * 0.72 * (1.0 - foam) * retained_film * grounded;
    let opacity = reflection + foam;
    var shine=reflection*sky;
    if residual && reflection>0. {
        // Use the wet-film minimum squared roughness for the two
        // unresolved slope variances. The disc response includes Fresnel.
        let c=vec3(0.00125,0.,0.00125);
        let glint=solar_glitter(-bed_normal.xz/bed_normal.y,c,v,sun,water.long_covariance[5].w);
        shine+=direct*(reflection*min(48.,glint)/max(1e-6,fresnel));
    }
    let light = (shine + foam * froth(0.) * incident) / max(1e-6, opacity);
    let air = environment_aerial(ground, uv);
    let colour = (light * air.transmission + air.scatter) * environment_storage_scale();
    return Output(vec4(colour, opacity), vec2(0.0), foam);
}
