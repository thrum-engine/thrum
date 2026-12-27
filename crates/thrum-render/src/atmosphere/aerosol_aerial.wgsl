
@compute @workgroup_size(AERIAL_WORKGROUP_EDGE, AERIAL_WORKGROUP_EDGE)
fn aerial_main(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = textureDimensions(scatter_out);
    if any(id.xy >= size) { return; }
    let uv = (vec2<f32>(id.xy) + 0.5) / vec2<f32>(size);
    let ndc = vec2(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0);
    let far = atmosphere.inverse_view_projection * vec4(ndc, 0.0, 1.0);
    let direction = normalize(far.xyz / far.w - atmosphere.camera_altitude.xyz);
    let h = atmosphere.camera_altitude.w;
    let origin = vec3(0.0, h, 0.0);
    let sun = atmosphere.sun_lux.xyz;
    let phase = medium_phase(dot(direction, sun));
    let limit = min(32000.0, top_distance(h, direction.y));
    var ray_trans_lo = vec4(1.0);
    var ray_trans_hi = vec4(1.0);
    var ray_rad_lo = vec4(0.0);
    var ray_rad_hi = vec4(0.0);
    var single_rad_lo = vec4(0.0);
    var single_rad_hi = vec4(0.0);
    let radiance = vec3(0.0);
    var throughput = vec3(1.0);
    var night_throughput = 1.0;
    var night = 0.0;
    let inv_intervals = 1.0 / f32(AERIAL_INTERVALS);
    let inv_multiple_gain = 1.0 / MULTIPLE_LUT_GAIN;
    // Alpha holds the cumulative luminance of the Sun's single scattering alone.
    textureStore(scatter_out, vec2<i32>(id.xy), 0, vec4(radiance * SKY_LUT_GAIN, 0.0));
    textureStore(trans_out, vec2<i32>(id.xy), 0, vec4(throughput, night));
    var start = 0.0;
    for (var layer = 1u; layer <= AERIAL_INTERVALS; layer++) {
        let t_end = f32(layer) * inv_intervals;
        let end = 32000.0 * t_end * t_end;
        let segment_start = min(start, limit);
        let segment_end = min(end, limit);
        start = end;
        if segment_end > segment_start {
            if night_control.x != 0u {
                let middle = origin + direction * (0.5 * (segment_start + segment_end));
                let height = aerial_altitude(middle);
                let mu = local_sun_mu(middle, direction);
                let sigma = extinction(medium_densities(height), 1u).x;
                let source = aerosol_night_source(max(0.0,height), mu, lut_sampler);
                // Use the stable midpoint attenuation form at the short first layer.
                let optical_depth = sigma * (segment_end - segment_start);
                let trans = exp(-0.5 * optical_depth);
                night += night_throughput * source * (segment_end - segment_start) * trans;
                night_throughput *= trans * trans;
            }
            let dt = (segment_end - segment_start) * 0.25;
            var surf_ext = vec3(0.0);
            for (var step = 0u; step < 4u; step++) {
                let p = origin + direction * (segment_start + (f32(step) + 0.5) * dt);
                let ah = aerial_altitude(p);
                let densities = medium_densities(ah);
                let mu = local_sun_mu(p,sun);
                let direct = aerial_sun_pair(ah,mu);
                let sigma_lo = extinction(densities, 0u);
                let sigma_hi = extinction(densities, 1u);
                let trans_lo = exp(-sigma_lo * dt);
                let trans_hi = exp(-sigma_hi * dt);
                let weight_lo = ray_trans_lo * ((vec4(1.0) - trans_lo) / max(sigma_lo, vec4(1e-12)));
                let weight_hi = ray_trans_hi * ((vec4(1.0) - trans_hi) / max(sigma_hi, vec4(1e-12)));
                let rayleigh_lo = RAYLEIGH_BETA[0] * densities.x;
                let rayleigh_hi = RAYLEIGH_BETA[1] * densities.x;
                let mie_lo = aerosol.scattering[0] * densities.y;
                let mie_hi = aerosol.scattering[1] * densities.y;
                let single_lo = (rayleigh_lo * phase.x + mie_lo * phase.y) * direct[0];
                let single_hi = (rayleigh_hi * phase.x + mie_hi * phase.y) * direct[1];
                let m_uv = aerosol_multiple_uv(max(0.0, ah), mu);
                let multi_lo = (rayleigh_lo + mie_lo) * (spectral_lut(m_uv, 0u, multiple_scattering, lut_sampler) * inv_multiple_gain);
                let multi_hi = (rayleigh_hi + mie_hi) * (spectral_lut(m_uv, 1u, multiple_scattering, lut_sampler) * inv_multiple_gain);
                ray_rad_lo += weight_lo * (single_lo + multi_lo);
                ray_rad_hi += weight_hi * (single_hi + multi_hi);
                single_rad_lo += weight_lo * single_lo;
                single_rad_hi += weight_hi * single_hi;
                ray_trans_lo *= trans_lo;
                ray_trans_hi *= trans_hi;
                surf_ext += surface_extinction(densities);
            }
            throughput *= exp(-surf_ext * dt);
        }
        let radiance = project_spectrum(ray_rad_lo, ray_rad_hi);
        let single_luminance = dot(project_spectrum(single_rad_lo, single_rad_hi), REC709_LUMA);
        textureStore(scatter_out, vec2<i32>(id.xy), i32(layer), vec4(radiance * SKY_LUT_GAIN, single_luminance * SKY_LUT_GAIN));
        textureStore(trans_out, vec2<i32>(id.xy), i32(layer), vec4(throughput, night_aerial_radiance(night)));
    }
    textureStore(trans_out, vec2<i32>(id.xy), i32(AERIAL_INTERVALS + 1u),
        vec4(aerial_light_beyond(origin, direction, sun, phase), 0.0));
}
