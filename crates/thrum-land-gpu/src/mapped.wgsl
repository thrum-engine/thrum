// For a scene whose Sun is found in maps, which needs nothing more.
fn ground_receives(plain: VertexOutput, _surface: vec4<f32>) -> VertexOutput {
    return plain;
}

// Four nearby texels test a blade against the slope under it. A distant
// blade on the thinnest meadow takes its nearest texel alone.
fn grass_sun(point: vec3<f32>, slope: vec3<f32>) -> f32 {
    let away = distance(point, view.camera_xyz_time.xyz);
    let choice = sun_cascade_choice(shadows.profile, shadows.cascade_metrics[0].x, away);
    if choice.fade >= 1.0 { return 1.0; }
    let metrics = shadows.cascade_metrics[choice.layer];
    let matrix = shadows.light_view_proj[choice.layer];
    let lifted = point + slope * (0.05 + 1.5 * metrics.y);
    let place = (matrix * vec4(lifted, 1.0)).xyz;
    let uv = place.xy * vec2(0.5, -0.5) + 0.5;
    if any(uv < vec2(0.0)) || any(uv > vec2(1.0)) || place.z < 0.0 || place.z > 1.0 { return 1.0; }
    let extent = vec2<f32>(textureDimensions(shadow_maps));
    if ground.grass_wider > 2.0 && away > 8.0 {
        let at = clamp(vec2<i32>(floor(uv * extent)), vec2(0), vec2<i32>(extent) - 1);
        let caster = textureLoad(shadow_maps, at, i32(choice.layer), 0);
        return select(0.0, 1.0, caster <= place.z + metrics.w);
    }
    let east = vec3(slope.y, -slope.x, 0.0);
    let south = vec3(0.0, -slope.z, slope.y);
    let plane = cross((matrix * vec4(east, 0.0)).xyz, (matrix * vec4(south, 0.0)).xyz);
    var rises = vec2(0.0);
    if abs(plane.z) > 1e-12 { rises = -plane.xy / plane.z * vec2(2.0, -2.0); }
    let texel = uv * extent - 0.5;
    let first = floor(texel);
    let part = texel - first;
    var seen = 0.0;
    for (var index = 0u; index < 4u; index++) {
        let step = vec2(f32(index & 1u), f32(index >> 1u));
        let at = clamp(first + step, vec2(0.0), extent - 1.0);
        let caster = textureLoad(shadow_maps, vec2<i32>(at), i32(choice.layer), 0);
        let own = place.z + max(dot(rises, (at + 0.5) / extent - uv), 0.0) + metrics.w;
        let share = mix(1.0 - part, part, step);
        seen += share.x * share.y * select(0.0, 1.0, caster <= own);
    }
    return seen;
}

fn ground_fast_sun(point: vec3<f32>, slope: vec3<f32>, one_tap: bool) -> f32 {
    let away = distance(point, view.camera_xyz_time.xyz);
    let choice = sun_cascade_choice(shadows.profile, shadows.cascade_metrics[0].x, away);
    if choice.fade >= 1.0 { return 1.0; }
    let metrics = shadows.cascade_metrics[choice.layer];
    let matrix = shadows.light_view_proj[choice.layer];
    let lifted = point + slope * (0.015 + 1.2 * metrics.y);
    let place = (matrix * vec4(lifted, 1.0)).xyz;
    let uv = place.xy * vec2(0.5, -0.5) + 0.5;
    if any(uv < vec2(0.0)) || any(uv > vec2(1.0)) || place.z < 0.0 || place.z > 1.0 { return 1.0; }
    let extent = vec2<f32>(textureDimensions(shadow_maps));
    if one_tap {
        let at = clamp(vec2<i32>(floor(uv * extent)), vec2(0), vec2<i32>(extent) - 1);
        let caster = textureLoad(shadow_maps, at, i32(choice.layer), 0);
        return select(0.0, 1.0, caster <= place.z + metrics.w);
    }
    let east = vec3(slope.y, -slope.x, 0.0);
    let south = vec3(0.0, -slope.z, slope.y);
    let plane = cross((matrix * vec4(east, 0.0)).xyz, (matrix * vec4(south, 0.0)).xyz);
    var rises = vec2(0.0);
    if abs(plane.z) > 1e-12 { rises = -plane.xy / plane.z * vec2(2.0, -2.0); }
    let texel = uv * extent - 0.5;
    let first = floor(texel);
    let part = texel - first;
    var seen = 0.0;
    for (var index = 0u; index < 4u; index++) {
        let step = vec2(f32(index & 1u), f32(index >> 1u));
        let at = clamp(first + step, vec2(0.0), extent - 1.0);
        let caster = textureLoad(shadow_maps, vec2<i32>(at), i32(choice.layer), 0);
        let own = place.z + max(dot(rises, (at + 0.5) / extent - uv), 0.0) + metrics.w;
        let share = mix(1.0 - part, part, step);
        seen += share.x * share.y * select(0.0, 1.0, caster <= own);
    }
    return seen;
}

// Fast mapped-shadow lighting path for Performance/Balanced terrain (`grass_wider > 1.38`) and
// planar mirror reflections (`!GROUND_HAS_BLADES`): keeps full rain/puddle/snow/frost wetting,
// underwater water transmission, local lamps, sky IBL, and aerial perspective while replacing the
// heavy PCSS blocker search + wide outline filter with 4-tap bilinear slope-adjusted PCF (1-tap in
// mirror reflections) and skipping shadow lookups entirely under closed overcast (`closed_deck` or
// `cloud <= 0.002`).
fn ground_shade_fast(plain: VertexOutput, surface: GroundSurface, front_facing: bool,
    shadowed: bool, world_dx: vec3<f32>, world_dy: vec3<f32>) -> vec4<f32> {
    let surface_ao = clamp(surface.occlusion, 0.0, 1.0);
    var surface_base = surface.colour;
    var metalness = surface.metal;
    var roughness = surface.roughness;
    var n = surface.normal;
    var v = vec3(0.0, 0.0, -1.0);
    var h = light.half_vector_fresnel.xyz;
    var fresnel_power = light.half_vector_fresnel.w;
    if view_aux.flags.x == 1u {
        v = normalize(view.camera_xyz_time.xyz - plain.world_position);
        let hv = light.direction_to_light.xyz + v;
        h = v;
        if dot(hv, hv) > 0.000001 { h = normalize(hv); }
        let fp = clamp(1.0 - dot(v, h), 0.0, 1.0);
        let fp2 = fp * fp;
        fresnel_power = surface_sheen * (fp2 * fp2 * fp);
    }
    let rained = ground_wet_surface(plain.world_position, plain.normal, surface_base, metalness,
        roughness, n, world_dx, world_dy);
    surface_base = rained.base;
    metalness = rained.metalness;
    roughness = rained.roughness;
    // Snow and moving puddles can tip a previously visible normal away
    // from the eye. Apply the same final lift as shade_texels after wetting.
    n = rained.normal;
    if front_facing {
        let lift = max(0.0, 0.01 - dot(n, v));
        n = normalize(n + lift * v);
    }
    let l = light.direction_to_light.xyz;
    let path = ground_sun_path(plain.world_position, l);
    let submerged = path.y > 0.5;
    let closed_deck = environment_light.sky_diffuse[2].w != 0.0
        && environment_light.sky_diffuse[4].w >= 0.97;
    let nl = dot(n, l);
    var sun_factor = 0.0;
    var raw_sun = vec3(0.0);
    var cloud = 0.0;
    if !closed_deck && (nl > 0.0 || rained.snow > 0.05) {
        cloud = grass_clouds(plain.world_position);
        if cloud > 0.002 {
            raw_sun = sun_irradiance(plain.world_position);
            if any(raw_sun * scene_storage_scale() > vec3(1e-7)) {
                if shadowed {
                    sun_factor = ground_fast_sun(plain.world_position, plain.normal, !GROUND_HAS_BLADES);
                } else {
                    sun_factor = 1.0;
                }
            }
        }
    }
    let direct_factor = sun_factor * path.x;
    var sun = vec3(0.0);
    if nl > 0.0 && direct_factor > 0.0 && cloud > 0.002 {
        sun = direct_brdf(surface_base, metalness, roughness, n, l, v,
            raw_sun * (direct_factor * cloud), h, fresnel_power);
    }
    sun += ground_weather_extra(plain.world_position, plain.normal, surface_base, metalness,
        roughness, n, v, rained.snow, direct_factor, raw_sun);
    return opaque_radiance(plain, surface_base, metalness, roughness, n, v, surface_ao,
        sun, vec3(0.0), submerged);
}
