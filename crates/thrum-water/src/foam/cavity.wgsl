// A sphere draws down a cavity. Once it pinches off, successive
// parcels leave the throat more slowly as the pressure head falls.
// Use the last three quads of each of the 64 rim lanes for the column
// and its leading drop. No additional particles or pass.
fn cavity_jet(parcel: SprayParcel, lane: u32, vertex: u32, age: f32, empty: SprayVertex) -> SprayVertex {
    let load = parcel.drift_cover_seed;
    let r = -load.x;
    let g = 9.81;
    let time = sqrt(r / g);
    let elapsed = age - 1.86 * time;
    let head = min(0.67 * load.y, min(6.6, 3.65 * g * time));
    let wet = smoothstep(0.009, 0.045, r) * smoothstep(1.0, 2.45, load.y / (g * time));
    if elapsed <= 0. || elapsed >= 2.30 * head / g || wet < 0.004 {return empty;}
    let quad = lane + FAN_COUNT * (vertex/6u - 3u);
    let corner = array(vec2(0.,0.),vec2(1.,0.),vec2(0.,1.),
                       vec2(0.,1.),vec2(1.,0.),vec2(1.,1.))[vertex%6u];
    let row = f32(quad/8u) + corner.y;
    let angle = (f32(quad%8u) + corner.x) * (6.2831853/8.);
    let phase = fract(load.w) * 6.2831853;
    let dir = vec2(cos(angle), sin(angle));
    let lean = vec2(cos(phase), sin(phase));
    var extent = 0.;
    var up = 0.;
    var strength = wet;
    var drift = vec2(0.);
    if quad < 160u {
        // u(s) = head - rate*s. The last visible ring is either
        // just leaving the water or just returning to it.
        let rate = max(1.4*g, head / (2.9*time));
        let last = min(elapsed, (head - 0.5*g*elapsed)/(rate - 0.5*g));
        if last <= 0. {return empty;}
        let s = last * (1. - row/20.);
        let travel = elapsed - s;
        let u = head - rate*s;
        up = (u - 0.5*g*travel)*travel;
        let tip = (head - 0.5*g*elapsed)*elapsed;
        let h = up/max(tip,1.e-5);
        // dV = area * dh = nozzle area * u * ds. Thin each
        // annulus in proportion to its longitudinal stretch.
        let q = rate*s/head;
        let nozzle = 0.17 + 0.44*q;
        let stretch = u / max(0.0001, u+(rate-g)*travel);
        // As the jet stretches, necks travelling with the launch labels
        // pinch between successive clumps. The lowest, newest water
        // still drains back as a mound.
        // Rayleigh breakup favours wavelengths near nine local radii.
        // Count waves in the emitted water, not along the visible rows.
        // The narrow tip pinches first, the thick foot stays connected.
        let emitted = s * (head - 0.5*rate*s);
        let phase_at_birth = 0.698 * emitted / (r * (0.17 + 0.18*q));
        let a = r * nozzle * sqrt(stretch);
        let capillary = sqrt(1000.*a*a*a/0.0728);
        let pinch = smoothstep(0.55, 1.35, travel / max(0.001, capillary));
        let lobes = sin(phase_at_birth + 0.7*cos(2.4*phase_at_birth+phase));
        let neck = pinch * smoothstep(-0.45, 0.70, lobes);
        strength *= (1.-neck*neck);
        let corrugation = 0.12*sin(2.*angle + 12.*h - 21.*elapsed)
            + 0.085*cos(3.*angle - 7.*h - 14.*elapsed + phase);
        let throat = nozzle * sqrt(stretch) * (1.+corrugation) * (1.-0.89*neck+0.19*pinch);
        let skirt = 1.06 * exp(-up/(0.62*r)) * (1.-h)*(1.+corrugation);
        extent = r * (throat+skirt) * (1. - smoothstep(19.,20.,row));
        up -= 0.24*r*(1. - smoothstep(0.,1.,row));
        drift = lean*(0.024*head*travel + 0.096*r*sin(4.*h+phase)*h)
           + vec2(lean.y,-lean.x)*(0.12*r*pinch*cos(phase_at_birth+phase)+0.085*r*sin(8.*h-3.*elapsed));
        strength *= smoothstep(0., 0.4*r, tip);
    } else {
        // The faster leading cap breaks away and returns after the neck.
        let tip = (1.066*head - 0.5*g*elapsed)*elapsed;
        let v = (row-22.)/2.;
        extent = 0.107*r * sqrt(max(0., 1.-v*v));
        up = tip + 0.145*r*v;
        drift = lean*(0.044*head*elapsed);
        strength *= smoothstep(0.12*r,0.65*r,tip);
    }
    let p = parcel.origin_time.xz + drift + dir*extent;
    let world = vec3(p.x, parcel.origin_time.y + up, p.y);
    return SprayVertex(view.view_proj*vec4(world,1.), vec2(angle,up/r),strength,world,9.);
}
