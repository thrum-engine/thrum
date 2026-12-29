// Glacial ice, fractures, bubbles, thaw pools, snow, lightning.
let wd = max(0.0, row.level - row.bed); let wdg = smoothstep(0.06, 0.24, wd);
let ws = environment_light.weather.weather_surface; let im = water_ice_mask; let ie = water_ice_edge;
if OPTICS_ENABLED && ws.x > 0.01 && im < 0.995 {
 let sub = smoothstep(0.003, 0.04, wd) * smoothstep(0.01, 0.10, ws.x) * (1.0 - im);
 if sub > 0.002 && paths.behind.b > 1e-4 {
  let bed_att = exp(-optics.downwelling_mirror.xyz * wd);
  let bed_raw = paths.behind / max(bed_att, vec3(1e-3));
  let surf_spec = max(incident * 0.31830989, vec3(1e-3));
  let luma_w = vec3(0.2126, 0.7152, 0.0722);
  let bed_luma = dot(bed_raw, luma_w);
  let surf_luma = dot(surf_spec, luma_w);
  var ref_spec = surf_spec;
  if sun_visibility < 0.98 && bed_luma > surf_luma * 0.95 {
   let full_spec = max((sky_light + water_sun(input.world) * max(l.y, 0.0)) * 0.31830989, surf_spec);
   ref_spec = mix(surf_spec, full_spec, smoothstep(0.95, 1.55, bed_luma / max(surf_luma, 1e-3)));
  }
  let ba = bed_raw / ref_spec;
  let bed_cool = ba.b / max(max(ba.r, ba.g), 1e-4);
  let sbed = smoothstep(0.28, 0.44, ba.b) * smoothstep(0.74, 0.90, bed_cool) * sub;
  if sbed > 0.002 {
   let bed_il = clamp(bed_luma / 0.80, surf_luma * 0.5, dot(ref_spec, luma_w));
   let wbed = vec3(0.11, 0.15, 0.18) * bed_il * bed_att;
   let cold_tint = mix(vec3(1.0), vec3(0.84, 1.02, 1.12), smoothstep(0.05, 0.45, ws.y));
   light += (1.0 - fresnel) * paths.transmission * (wbed * cold_tint - paths.behind) * sbed;
  }
 }
}
if im > 0.004 || ie > 0.004 {
 let md = smoothstep(0.05, 0.72, ws.z); let px = max(length(dx), length(dy));
 let mac = 1.0 - smoothstep(0.18, 0.85, px); let mic = 1.0 - smoothstep(0.04, 0.30, px);
 let p0 = input.rest; let hi = normalize(l + v); let ipi = incident * 0.31830989;
 let sd = smoothstep(0.15, 0.92, ws.x) * (1.0 - 0.88 * md);
 var sm = -1.0; var sb = 0.0; var ss = 0.98;
 if sd > 0.02 && im > 0.35 && wdg > 0.004 {
  let wv = environment_light.weather.weather_wind.xy; let wl = length(wv);
  let wd2 = select(vec2(1.0, 0.0), wv / max(wl, 1e-4), wl > 0.05);
  let sa = dot(p0, wd2); let sc = dot(p0, vec2(-wd2.y, wd2.x));
  let ed = select(0.0, rain_noise(p0 * 0.22 + vec2(9.1, 3.4)) - 0.5, ws.w >= 0.5);
  let dm = rain_noise(vec2(sa * 0.08, sc * 0.17) + vec2(2.4 + ed * 0.9, 6.1));
  let th = mix(0.84, 0.26, sd);
  if 0.72 * dm + 0.38 > th - 0.17 {
   let dr = rain_noise(vec2(sa * 0.24, sc * 0.56) + vec2(7.3, 1.8 + dm * 1.3));
   sm = 0.72 * dm + 0.28 * dr - th;
   sb = smoothstep(0.42, 0.82, im) * smoothstep(-0.17, 0.21, sm) * wdg;
   if sb > 0.004 && ws.w >= 0.5 && mac > 0.005 {
    ss = 0.96 + 0.06 * rain_noise(vec2((sa + 0.35) * 0.24, sc * 0.56) + vec2(7.3, 1.8));
   }
  }
 }
 var ic = vec3(0.0); var tn = 0.5; var er = vec3(0.0); var ff = 0.02;
 if sb >= 0.96 && sd >= 0.85 && ws.z <= 0.05 && ie < 0.004 {
  let ds = max(hi.y, 0.0) * max(hi.y, 0.0) * -0.62985 + 1.0;
  ic = vec3(0.79, 0.84, 0.90) * (ipi * ss) + sunlight * (0.004713 * max(l.y, 0.0) / (ds * ds));
 } else {
  er = paths.reflected / max(fresnel, 0.02); ff = water_fresnel(max(v.y, 0.0));
  let ray = refract(-v, vec3(0.0, 1.0, 0.0), 1.0 / 1.31); let par = ray.xz / max(-ray.y, 0.24);
  let tk = clamp(im * (0.48 + 0.52 * ws.y), 0.0, 1.0); let deep_f = smoothstep(0.16, 1.95, wd);
  let shore_nuc = (1.0 - smoothstep(0.08, 0.95, wd)) * smoothstep(0.015, 0.12, wd);
  var ck = vec4(0.0); var mc = 0.0; var mc_sub = 0.0; var midc = 0.0; var wy = 0.5;
  var micro_n = 0.5; var crystal_grain = 0.5;
  if mac > 0.005 {
   let aa = max(0.006, px * 0.14);
   let wa = vec2(rain_noise(p0 * 0.16 + vec2(1.7, 9.2)), rain_noise(p0 * 0.16 + vec2(8.3, 2.8))) - 0.5;
   wy = wa.y + 0.5; tn = rain_noise(p0 * 0.14 + wa * 1.1 + vec2(4.2, 8.7));
   var wb = vec2(0.0);
   if ws.w >= 0.5 {
    wb = vec2(rain_noise(p0 * 0.82 + wa * 2.6 + vec2(5.1, 3.4)),
     rain_noise(p0 * 0.82 + wa * 2.6 + vec2(11.7, 6.9))) - 0.5;
    if mic > 0.005 {
     micro_n = rain_noise(p0 * 3.4 + wa * 1.6 + vec2(6.3, 1.9));
     let frost_n = rain_noise(p0 * 9.2 + vec2(tn * 2.1, micro_n * 1.7));
     crystal_grain = 0.58 * micro_n + 0.42 * frost_n;
    }
   }
   let st = mat2x2(0.64, -0.34, 0.42, 1.16); let w0 = st * p0 + wa * 3.25 + wb * 0.88;
   let sn = rain_noise(w0 * 0.15 + vec2(3.1, 7.7));
   let bn = select(wa.x + 0.5, rain_noise(w0 * 0.48 + vec2(11.3, 4.9)), ws.w >= 0.5);
   let gt = smoothstep(0.34, 0.72, sn * 0.64 + bn * 0.36);
   let gt_sub = mix(0.46, 1.0, gt);
   let sub_active = ws.w >= 0.5 && mic > 0.12;
   if gt > 0.008 || sub_active {
    if gt > 0.008 {
     let vm = weather_voronoi(w0 * 0.21);
     let pn = select(0.85, 0.65 + 0.65 * rain_noise(p0 * 1.35 + vec2(5.1, 2.3)), ws.w >= 0.5);
     let fg = mac * gt;
     ck.x = (1.0 - smoothstep(0.0, 0.012 * pn + aa, vm.x)) * fg;
     ck.y = (1.0 - smoothstep(0.0, 0.032 * pn + aa * 1.3, vm.x)) * fg;
    }
    if ws.w >= 1.5 && mic > 0.12 {
     let mp_rot = mat2x2(0.58, 0.81, -0.81, 0.58);
     let mp = mp_rot * p0 + wa * 1.45 + wb * 0.68;
     let mc_mod = mix(0.58, 1.0, smoothstep(0.20, 0.76, rain_noise(p0 * 0.72 + vec2(4.2, 7.8))));
     let mc_w = 0.016 + max(0.008, px * 0.28);
     let mc_d = weather_voronoi(mp * 0.92).x;
     let mc_fade = smoothstep(0.12, 0.36, mic) * gt_sub * mc_mod;
     mc = (1.0 - smoothstep(0.0, mc_w, mc_d)) * mc_fade;
     mc_sub = (1.0 - smoothstep(0.0, mc_w * 2.8, mc_d)) * mc_fade * 0.65;
    }
    if ws.w >= 0.5 {
     let w1 = w0 + st * (par * 0.16); let vd = weather_voronoi(w1 * 0.21).x;
     let fg_sub = mac * mix(gt, gt_sub, smoothstep(0.12, 0.36, mic));
     ck.z = (1.0 - smoothstep(0.0, 0.026 + aa, vd)) * fg_sub;
     ck.w = (1.0 - smoothstep(0.0, 0.076 + aa * 1.5, vd)) * fg_sub;
     if ws.w >= 2.5 && mic > 0.005 {
      midc = (1.0 - smoothstep(0.0, 0.018 + aa, weather_voronoi(mix(w0, w1, 0.50) * 0.21).x)) * mic * gt_sub;
     }
    }
   }
  }
  let p2a = p0 + par * 0.15;
  let pk = select(0.0, smoothstep(0.30, 0.72, rain_noise(p2a * 0.62 + vec2(3.7, 9.1))), mac > 0.005);
  let pk_base = mix(0.28, 1.0, pk);
  let tone = clamp(0.24 * tk + 0.36 * tn + 0.18 * pk * mac + 0.14 * wy + 0.08 * crystal_grain * mic, 0.0, 1.0);
  var alb = mix(mix(vec3(0.090, 0.205, 0.295), vec3(0.160, 0.295, 0.395), tone),
   mix(vec3(0.042, 0.110, 0.188), vec3(0.090, 0.192, 0.285), tone), deep_f * (0.55 + 0.45 * tk));
  // Subtle micro-surface frozen crystal grain and shallow shoreline nucleation sheen.
  var frost_pat = 0.0;
  if ws.w >= 0.5 && mic > 0.005 {
   frost_pat = smoothstep(0.40, 0.88, crystal_grain) * (0.08 + 0.22 * shore_nuc) * mic * (1.0 - 0.65 * md);
   alb = mix(alb, vec3(0.42, 0.64, 0.78), frost_pat);
  }
  var bg = 0.0; var b_up = 0.0; var b_lo = 0.0; var b_rim = 0.0;
  if mac > 0.005 && ws.w >= 0.5 && mic > 0.01 {
   let b_vis = mix(0.68, 1.0, pk) * mic;
   let b_thr = mix(0.46, 0.26, pk);
   let g = p2a * 5.2; let h = rain_random(vec2<i32>(floor(g)), 61u);
   let d = length((fract(g) - (0.24 + 0.52 * h.xy)) * vec2(1.0, 0.82 + 0.36 * h.z));
   let r = 0.052 + 0.044 * h.z; let m = b_vis * step(b_thr, h.z);
   b_rim = m * smoothstep(r * 0.75, r * 1.15, d) * (1.0 - smoothstep(r * 1.15, r * 1.55, d));
   b_up = m * (1.0 - smoothstep(r * 0.28, r + px * 0.30, d));
   // Upper tier of vertical frozen bubble column (shallow parallax offset, same cell seed).
   let g_top = (p0 + par * 0.075) * 5.2; let h_top = rain_random(vec2<i32>(floor(g_top)), 61u);
   let d_top = length((fract(g_top) - (0.24 + 0.52 * h_top.xy)) * vec2(1.0, 0.84 + 0.32 * h_top.z));
   let r_top = 0.040 + 0.032 * h_top.z;
   b_up = max(b_up, b_vis * 0.90 * step(mix(0.50, 0.32, pk), h_top.z)
    * (1.0 - smoothstep(r_top * 0.28, r_top + px * 0.28, d_top)));
   if ws.w >= 1.5 {
    let g2 = p2a * 9.4 + vec2(4.3, 7.1); let h2 = rain_random(vec2<i32>(floor(g2)), 73u);
    let r2 = 0.048 + 0.040 * h2.z;
    b_up = max(b_up, b_vis * (1.0 - smoothstep(r2 * 0.24, r2 + px * 0.52, length(fract(g2) - (0.24 + 0.52 * h2.xy))))
     * step(mix(0.52, 0.32, pk), h2.z) * 0.90);
    // Deep tier of vertical bubble column + independent deep suspended pockets.
    let g_bot = (p0 + par * 0.24) * 5.2; let h_bot = rain_random(vec2<i32>(floor(g_bot)), 61u);
    let r_bot = 0.046 + 0.036 * h_bot.z;
    b_lo = b_vis * 0.86 * step(b_thr, h_bot.z)
     * (1.0 - smoothstep(r_bot * 0.28, r_bot + px * 0.36, length(fract(g_bot) - (0.24 + 0.52 * h_bot.xy))));
    let gb = (p0 + par * 0.26) * 6.0 + vec2(2.7, 5.9); let hb = rain_random(vec2<i32>(floor(gb)), 89u);
    let rb = 0.052 + 0.040 * hb.z;
    b_lo = max(b_lo, pk_base * (1.0 - smoothstep(rb * 0.28, rb + px * 0.38, length(fract(gb) - (0.24 + 0.52 * hb.xy))))
     * step(0.24, hb.z) * mic);
   }
   alb = mix(alb, vec3(0.015, 0.065, 0.13), b_rim * 0.48 * tk);
   alb = mix(alb, vec3(0.26, 0.58, 0.80), b_lo * 0.72 * tk);
   alb = mix(alb, vec3(0.86, 0.94, 0.99), b_up * 0.88 * tk);
   bg = (b_up + 0.55 * b_lo) * tk;
  }
  let deep_sh = clamp(ck.w * 0.65 + mc_sub * 0.45, 0.0, 0.82);
  let deep_cy = clamp(ck.z * 0.76 + mc_sub * 0.42 + midc * 0.48, 0.0, 0.88);
  alb = mix(alb, vec3(0.015, 0.052, 0.105), deep_sh * tk);
  alb = mix(alb, vec3(0.16, 0.50, 0.72), deep_cy * tk);
  let cs = 1.0 - 0.55 * md; let cf = clamp((ck.x + mc * 0.86) * cs, 0.0, 1.0);
  alb = mix(alb, vec3(0.38, 0.60, 0.74), ck.y * 0.15 * cs);
  alb = mix(alb, vec3(0.78, 0.90, 0.97), clamp(cf * (0.52 + 0.22 * tk), 0.0, 0.68));
  var ib = alb * ipi;
  if OPTICS_ENABLED && wd < 1.95 {
   let struct_occ = clamp(cf + bg * 0.65 + deep_cy * 0.45, 0.0, 1.0);
   let sc = (1.0 - smoothstep(0.08, 1.95, wd)) * mix(0.70, 0.34, tk) * (1.0 - 0.78 * struct_occ);
   var ice_behind = paths.behind;
   if ws.x > 0.01 && ice_behind.b > 1e-4 {
    let bed_att_i = exp(-optics.downwelling_mirror.xyz * wd);
    let bed_raw_i = ice_behind / max(bed_att_i, vec3(1e-3));
    let surf_spec_i = max(incident * 0.31830989, vec3(1e-3));
    let luma_wi = vec3(0.2126, 0.7152, 0.0722);
    let bed_luma_i = dot(bed_raw_i, luma_wi);
    let surf_luma_i = dot(surf_spec_i, luma_wi);
    var ref_spec_i = surf_spec_i;
    if sun_visibility < 0.98 && bed_luma_i > surf_luma_i * 0.95 {
     let full_spec_i = max((sky_light + water_sun(input.world) * max(l.y, 0.0)) * 0.31830989, surf_spec_i);
     ref_spec_i = mix(surf_spec_i, full_spec_i, smoothstep(0.95, 1.55, bed_luma_i / max(surf_luma_i, 1e-3)));
    }
    let ba_i = bed_raw_i / ref_spec_i;
    let cool_i = ba_i.b / max(max(ba_i.r, ba_i.g), 1e-4);
    let sbed_i = smoothstep(0.28, 0.44, ba_i.b) * smoothstep(0.74, 0.90, cool_i) * smoothstep(0.01, 0.10, ws.x);
    if sbed_i > 0.002 {
     let bed_il_i = clamp(bed_luma_i / 0.80, surf_luma_i * 0.5, dot(ref_spec_i, luma_wi));
     let wbed_i = vec3(0.11, 0.15, 0.18) * bed_il_i * bed_att_i;
     ice_behind = mix(ice_behind, wbed_i, sbed_i);
    }
   }
   ib = mix(ib, ice_behind * exp(-vec3(0.75, 0.32, 0.22) * max(wd, 0.12)) + ib * 0.30, sc);
  }
  let sf = sky_light * 0.31830989; let sky_r = reflected.rgb / max(fresnel, 0.02);
  let shade_gate = mix(1.0, 0.52, paths.mirror_coverage * (1.0 - smoothstep(0.10, 0.45, v.y)));
  let grain_mod = mix(1.0, 0.78 + 0.44 * crystal_grain, mic);
  let vein_att = (1.0 - deep_sh * 0.52 * tk) * (1.0 - b_rim * 0.38 * tk);
  // Keep shadowed clear ice deep and translucent while letting internal fractures,
  // deep refracted veins, and trapped air bubbles scatter diffuse skylight crisply.
  let near_clear = mix(1.0, 0.62, mic * (1.0 - smoothstep(0.18, 0.55, sun_visibility)));
  ib += er * vec3(0.22, 0.34, 0.44) * (0.15 * (1.0 - 0.40 * md) * grain_mod * vein_att * near_clear)
   + sf * vec3(0.22, 0.39, 0.54) * (0.28 * (1.0 - 0.48 * md) * shade_gate * grain_mod * vein_att * near_clear);
  ib += sf * (vec3(0.72, 0.86, 0.97) * (cf * 0.56 + ck.y * 0.12 + frost_pat * 0.34)
   + vec3(0.16, 0.54, 0.80) * (deep_cy * 0.42 * tk)
   + vec3(0.84, 0.94, 1.00) * (b_up * 0.84 * tk)
   + vec3(0.24, 0.58, 0.82) * (b_lo * 0.54 * tk)) * (1.0 - 0.52 * md);
  ib += sunlight * vec3(0.07, 0.25, 0.40) * (0.011 * (1.0 - 0.55 * md) * (0.35 + 0.65 * tk) * (1.0 - 0.35 * deep_f));
  ib += sunlight * vec3(0.72, 0.90, 1.00) * (bg * 0.078 * (1.0 - 0.60 * md));
  var ni = vec3(0.0, 1.0, 0.0);
  if ws.w >= 0.5 && mic > 0.005 {
   let mn = (vec2(rain_noise(p0 * 4.2 + vec2(1.1, 6.4)), rain_noise(p0 * 4.2 + vec2(7.9, 2.3))) - 0.5)
    * ((0.048 + 0.028 * shore_nuc) * mic * (1.0 - 0.7 * md));
   ni = normalize(vec3(mn.x, 1.0, mn.y));
  }
  let ifres = 0.020 + 0.980 * pow(1.0 - max(dot(ni, v), 0.0), 5.0);
  let frost_r = (0.085 * smoothstep(0.40, 0.86, crystal_grain) + 0.065 * shore_nuc * crystal_grain) * mic * (1.0 - 0.65 * md);
  let ri = clamp(0.10 + 0.26 * cf + 0.24 * ie + frost_r, 0.09, 0.56);
  let a2 = ri * ri * ri * ri; let nh = max(dot(ni, hi), 0.0); let dn = nh * nh * (a2 - 1.0) + 1.0;
  let ispec = sunlight * min(16.0, a2 * 0.101859 / (dn * dn) * ifres) * (1.0 + 0.35 * cf);
  let er_i = mix(er, max(er, sky_r * 0.45), 0.24 * (1.0 - md) * (1.0 - 0.65 * paths.mirror_coverage));
  let refl_floor = mix(0.14, 0.055, mic);
  let refl_damp = max(0.28, 1.0 - 0.52 * cf - 0.34 * bg - 0.26 * frost_pat);
  ic = mix(ib, er_i, clamp(ifres * 0.58 * refl_damp * (1.0 - 0.40 * md), refl_floor, 0.50)) + ispec;
  var mp_w = 0.0;
  if ws.z > 0.05 {
   let on = smoothstep(0.05, 0.28, ws.z);
   let mw = vec2(rain_noise(p0 * 0.24 + vec2(11.3, 5.2)), rain_noise(p0 * 0.24 + vec2(4.7, 17.9))) - 0.5;
   let mp = mat2x2(0.85, -0.25, 0.35, 1.15) * p0 + mw * 2.3;
   let p1 = rain_noise(mp * 0.19 + vec2(6.1, 13.4));
   let p2 = rain_noise(mp * 0.58 + vec2(-mw.y * 1.5, mw.x * 1.5) + vec2(3.1, 14.7));
   var pf = 0.68 * p1 + 0.32 * p2;
   if ws.w >= 0.5 && mac > 0.005 { pf = 0.58 * p1 + 0.28 * p2 + 0.14 * rain_noise(mp * 1.45 + vec2(9.2, 2.6)); }
   pf += ck.y * 0.045; let pt = mix(0.75, 0.515, md);
   mp_w = smoothstep(pt - 0.032, pt + 0.028, pf) * on * im;
   let col = smoothstep(pt - 0.095, pt + 0.010, pf) * on * im;
   var wa = mix(vec3(0.035, 0.085, 0.135), vec3(0.075, 0.145, 0.205), tone);
   wa = mix(wa, vec3(0.02, 0.07, 0.12), ck.w * 0.34 * tk);
   wa = mix(wa, vec3(0.05, 0.16, 0.24), ck.z * 0.30 * tk);
   wa = mix(wa, vec3(0.18, 0.29, 0.37), ck.x * 0.14);
   let nhm = max(hi.y, 0.0); let dm = nhm * nhm * -0.9999985 + 1.0;
   let pfres = clamp(ff * mix(0.90, 1.06, paths.mirror_coverage), 0.035, 0.72);
   let mspec = sunlight * min(24.0, 2.29279e-7 / (dm * dm) * max(pfres, 0.04));
   ic = mix(ic, ic * vec3(0.78, 0.84, 0.89), md * 0.38);
   ic = mix(ic, ic * vec3(0.50, 0.60, 0.68), col * (1.0 - mp_w) * 0.74);
   ic = mix(ic, mix(wa * ipi, er, pfres) + mspec, mp_w * 0.96);
  }
  if sd > 0.02 && im > 0.35 && wdg > 0.004 && sm + ck.x * 0.08 > -0.17 {
   let s = smoothstep(0.42, 0.82, im) * smoothstep(-0.17, 0.21, sm + ck.x * 0.08) * (1.0 - mp_w * 0.98) * wdg;
   if s > 0.004 {
    let ds = max(hi.y, 0.0) * max(hi.y, 0.0) * -0.62985 + 1.0;
    let salb = mix(vec3(0.79, 0.84, 0.90), vec3(0.54, 0.60, 0.66), md);
    ic = mix(ic, salb * (ipi * ss) + sunlight * (0.004713 * max(l.y, 0.0) / (ds * ds)),
     clamp(s * mix(0.84, 1.0, sd), 0.0, 1.0));
   }
  }
 }
 light = mix(light, ic, im);
 if ie > 0.004 && wdg > 0.004 {
  let ew = ie * wdg;
  let near_rim = 1.0 - smoothstep(0.05, 0.30, px);
  let gr = mix(0.46, 0.58 * rain_noise(p0 * 14.0 + vec2(tn * 2.7, -tn * 1.9))
   + 0.42 * rain_noise(p0 * 28.0 + vec2(4.1, 7.3)), near_rim);
  let mr = smoothstep(0.05, 0.55, ws.z);
  let rim_dist = mix(0.62, 1.0, near_rim);
  light = mix(light, mix(vec3(0.28, 0.48, 0.62) * ipi, er, 0.38),
   ew * mix(0.30, 1.0, smoothstep(0.24, 0.78, gr)) * (1.0 - mr) * 0.24 * rim_dist);
  let sr = clamp(ff * mix(0.75, 0.95, paths.mirror_coverage), 0.04, 0.55);
  light = mix(light, mix(vec3(0.09, 0.16, 0.22) * ipi, er, sr), ew * mr * (0.50 + 0.50 * gr) * 0.74);
 }
}
let wf = environment_light.weather.weather_flash.w;
if wf > 0.001 {
 let sky_lux = dot(environment_light.horizontal_irradiance.rgb, vec3(0.2126, 0.7152, 0.0722));
 let day_share = smoothstep(2.0, 600.0, sky_lux);
 let flash_key = mix(0.00042, 1.0, day_share);
 let tb = environment_light.weather.weather_flash.xz - input.world.xz; let bd = max(length(tb), 1.0); let bdir = tb / bd;
 let lf = normalize(vec3(bdir.x, clamp(environment_light.weather.weather_flash.y * 0.26 / bd, 0.12, 0.52), bdir.y));
 let nhf = max(dot(n, normalize(lf + v)), 0.0); let rf = reflect(-v, n);
 let az = max(dot(rf.xz / max(length(rf.xz), 1e-4), bdir), 0.0);
 let vz = max(dot(-v.xz / max(length(v.xz), 1e-4), bdir), 0.0);
 let top = clamp(environment_light.weather.weather_flash.y / bd, 0.32, 0.98);
 let col = smoothstep(-0.06, 0.05, rf.y) * (1.0 - smoothstep(top, top + 0.25, rf.y));
 let liq = 1.0 - im; let att = 1.0 / (1.0 + bd * bd / 24000.0);
 let rd = 0.28 + 0.92 * smoothstep(-0.12, 0.22, dot(n.xz, -bdir) + 0.08 * (1.0 - liq));
 let vs = 1.0 / (1.0 + 24.0 * variance);
 let cc = min((pow(vz, mix(42.0, 96.0, liq)) * rd * 1.15 + pow(az, mix(18.0, 38.0, liq)) * col * 1.25) * att * vs, 1.55);
 let hc = min((pow(vz, mix(12.0, 26.0, liq)) * rd * 0.48 + pow(az, mix(5.0, 10.0, liq)) * col * 0.46
  + pow(nhf, mix(22.0, 62.0, liq)) * 0.85 * vs) * att, 1.85) + 0.025 * att;
 var fl = (vec3(0.36, 0.72, 1.28) * (hc * 2400.0) + vec3(0.68, 0.88, 1.22) * (cc * 2600.0))
  * (wf * flash_key * mix(0.45, 1.0, fresnel) * mix(0.22, 1.0, smoothstep(0.08, 0.42, wd)));
 fl *= 1.0 / (1.0 + dot(fl, vec3(0.2126, 0.7152, 0.0722)) / (1800.0 * flash_key));
 light += fl;
}
