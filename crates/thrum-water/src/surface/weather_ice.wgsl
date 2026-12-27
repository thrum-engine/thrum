// Glacial ice, fractures, bubbles, thaw pools, snow, lightning.
let wd = max(0.0, row.level - row.bed); let wdg = smoothstep(0.06, 0.24, wd);
let ws = shadows.weather_surface; let im = water_ice_mask; let ie = water_ice_edge;
if OPTICS_ENABLED && ws.x > 0.01 && im < 0.995 {
 let sub = smoothstep(0.003, 0.04, wd) * smoothstep(0.01, 0.10, ws.x) * (1.0 - im);
 let il = max(dot(incident, vec3(0.2126, 0.7152, 0.0722)) * 0.31830989, 1e-3);
 let ba = paths.behind / il;
 let desat = min(ba.r, ba.g) / max(ba.b, 1e-3);
 let sbed = max(smoothstep(0.24, 0.36, ba.b) * smoothstep(0.72, 0.88, desat),
  smoothstep(0.42, 0.62, ba.b)) * sub;
 if sbed > 0.002 {
  let wbed = vec3(0.11, 0.15, 0.18) * il * exp(-optics.downwelling_mirror.xyz * wd);
  let cold_tint = mix(vec3(1.0), vec3(0.84, 1.02, 1.12), smoothstep(0.05, 0.45, ws.y));
  light += (1.0 - fresnel) * paths.transmission * (wbed * cold_tint - paths.behind) * sbed;
 }
}
if im > 0.004 || ie > 0.004 {
 let md = smoothstep(0.05, 0.72, ws.z); let px = max(length(dx), length(dy));
 let mac = 1.0 - smoothstep(0.18, 0.85, px); let mic = 1.0 - smoothstep(0.04, 0.30, px);
 let p0 = input.rest; let hi = normalize(l + v); let ipi = incident * 0.31830989;
 let sd = smoothstep(0.15, 0.92, ws.x) * (1.0 - 0.88 * md);
 var sm = -1.0; var sb = 0.0; var ss = 0.98;
 if sd > 0.02 && im > 0.35 && wdg > 0.004 {
  let wv = shadows.weather_wind.xy; let wl = length(wv);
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
  var ck = vec4(0.0); var mc = 0.0; var midc = 0.0; var wy = 0.5;
  if mac > 0.005 {
   let aa = max(0.006, px * 0.14);
   let wa = vec2(rain_noise(p0 * 0.16 + vec2(1.7, 9.2)), rain_noise(p0 * 0.16 + vec2(8.3, 2.8))) - 0.5;
   wy = wa.y + 0.5; tn = rain_noise(p0 * 0.14 + wa * 1.1 + vec2(4.2, 8.7));
   var wb = vec2(0.0);
   if ws.w >= 0.5 {
    wb = vec2(rain_noise(p0 * 0.82 + wa * 2.6 + vec2(5.1, 3.4)),
     rain_noise(p0 * 0.82 + wa * 2.6 + vec2(11.7, 6.9))) - 0.5;
   }
   let st = mat2x2(0.64, -0.34, 0.42, 1.16); let w0 = st * p0 + wa * 3.25 + wb * 0.88;
   let sn = rain_noise(w0 * 0.15 + vec2(3.1, 7.7));
   let bn = select(wa.x + 0.5, rain_noise(w0 * 0.48 + vec2(11.3, 4.9)), ws.w >= 0.5);
   let gt = smoothstep(0.34, 0.72, sn * 0.64 + bn * 0.36);
   if gt > 0.008 {
    let vm = weather_voronoi(w0 * 0.21);
    let pn = select(0.85, 0.65 + 0.65 * rain_noise(p0 * 1.35 + vec2(5.1, 2.3)), ws.w >= 0.5);
    let fg = mac * gt;
    ck.x = (1.0 - smoothstep(0.0, 0.012 * pn + aa, vm.x)) * fg;
    ck.y = (1.0 - smoothstep(0.0, 0.032 * pn + aa * 1.3, vm.x)) * fg;
    if ws.w >= 1.5 && mic > 0.005 && gt > 0.08 {
     let mp = mat2x2(0.58, 0.81, -0.81, 0.58) * p0 + wa * 1.45 + wb * 0.68;
     mc = (1.0 - smoothstep(0.0, 0.013 + max(0.008, px * 0.28), weather_voronoi(mp * 0.92).x))
      * mic * gt * smoothstep(0.34, 0.76, rain_noise(p0 * 0.72 + vec2(4.2, 7.8)));
    }
    if ws.w >= 0.5 {
     let w1 = w0 + st * (par * 0.15); let vd = weather_voronoi(w1 * 0.21).x;
     ck.z = (1.0 - smoothstep(0.0, 0.025 + aa, vd)) * fg;
     ck.w = (1.0 - smoothstep(0.0, 0.072 + aa * 1.5, vd)) * fg;
     if ws.w >= 2.5 && mic > 0.005 {
      midc = (1.0 - smoothstep(0.0, 0.018 + aa, weather_voronoi(mix(w0, w1, 0.50) * 0.21).x)) * mic * gt;
     }
    }
   }
  }
  let p2a = p0 + par * 0.15;
  let pk = select(0.0, smoothstep(0.30, 0.72, rain_noise(p2a * 0.62 + vec2(3.7, 9.1))), mac > 0.005);
  let tone = clamp(0.26 * tk + 0.38 * tn + 0.20 * pk * mac + 0.16 * wy, 0.0, 1.0);
  var alb = mix(mix(vec3(0.095, 0.215, 0.305), vec3(0.165, 0.305, 0.405), tone),
   mix(vec3(0.045, 0.115, 0.195), vec3(0.095, 0.200, 0.295), tone), deep_f * (0.55 + 0.45 * tk));
  var bg = 0.0;
  if mac > 0.005 && ws.w >= 0.5 && mic > 0.01 && pk > 0.01 {
   let g = p2a * 5.2; let h = rain_random(vec2<i32>(floor(g)), 61u);
   let d = length((fract(g) - (0.24 + 0.52 * h.xy)) * vec2(1.0, 0.82 + 0.36 * h.z));
   let r = 0.046 + 0.040 * h.z; let m = pk * step(0.28, h.z) * mic;
   let rim = m * smoothstep(r * 0.75, r * 1.15, d) * (1.0 - smoothstep(r * 1.15, r * 1.55, d));
   var up = m * (1.0 - smoothstep(r * 0.28, r + px * 0.30, d)); var lo = 0.0;
   if ws.w >= 1.5 {
    let g2 = p2a * 9.4 + vec2(4.3, 7.1); let h2 = rain_random(vec2<i32>(floor(g2)), 73u);
    let r2 = 0.046 + 0.038 * h2.z;
    up = max(up, pk * (1.0 - smoothstep(r2 * 0.24, r2 + px * 0.52, length(fract(g2) - (0.24 + 0.52 * h2.xy))))
     * step(0.34, h2.z) * 0.90 * mic);
    let gb = (p0 + par * 0.26) * 6.0 + vec2(2.7, 5.9); let hb = rain_random(vec2<i32>(floor(gb)), 89u);
    let rb = 0.048 + 0.038 * hb.z;
    lo = pk * (1.0 - smoothstep(rb * 0.28, rb + px * 0.38, length(fract(gb) - (0.24 + 0.52 * hb.xy))))
     * step(0.26, hb.z) * mic;
   }
   alb = mix(alb, vec3(0.02, 0.08, 0.15), rim * 0.38 * tk);
   alb = mix(alb, vec3(0.32, 0.60, 0.78), lo * 0.66 * tk);
   alb = mix(alb, vec3(0.82, 0.92, 0.98), up * 0.84 * tk);
   bg = (up + 0.50 * lo) * tk;
  }
  alb = mix(alb, vec3(0.018, 0.06, 0.12), ck.w * 0.62 * tk);
  alb = mix(alb, vec3(0.16, 0.48, 0.68), ck.z * 0.74 * tk);
  alb = mix(alb, vec3(0.24, 0.58, 0.76), midc * 0.56 * tk);
  let cs = 1.0 - 0.55 * md; let cf = clamp((ck.x + mc * 0.72) * cs, 0.0, 1.0);
  alb = mix(alb, vec3(0.38, 0.60, 0.74), ck.y * 0.15 * cs);
  alb = mix(alb, vec3(0.76, 0.88, 0.95), clamp(cf * (0.48 + 0.22 * tk), 0.0, 0.64));
  var ib = alb * ipi;
  if OPTICS_ENABLED && wd < 1.95 {
   let sc = (1.0 - smoothstep(0.08, 1.95, wd)) * mix(0.74, 0.38, tk) * (1.0 - 0.65 * cf);
   var ice_behind = paths.behind;
   if ws.x > 0.01 {
    let il_i = max(dot(incident, vec3(0.2126, 0.7152, 0.0722)) * 0.31830989, 1e-3);
    let ba_i = ice_behind / il_i;
    let desat_i = min(ba_i.r, ba_i.g) / max(ba_i.b, 1e-3);
    let sbed_i = max(smoothstep(0.24, 0.36, ba_i.b) * smoothstep(0.72, 0.88, desat_i),
     smoothstep(0.42, 0.62, ba_i.b)) * smoothstep(0.01, 0.10, ws.x);
    if sbed_i > 0.002 {
     let wbed_i = vec3(0.11, 0.15, 0.18) * il_i * exp(-optics.downwelling_mirror.xyz * wd);
     ice_behind = mix(ice_behind, wbed_i, sbed_i);
    }
   }
   ib = mix(ib, ice_behind * exp(-vec3(0.75, 0.32, 0.22) * max(wd, 0.12)) + ib * 0.30, sc);
  }
  let sf = sky_light * 0.31830989; let sky_r = reflected.rgb / max(fresnel, 0.02);
  let shade_gate = mix(1.0, 0.52, paths.mirror_coverage * (1.0 - smoothstep(0.10, 0.45, v.y)));
  ib += er * vec3(0.24, 0.36, 0.46) * (0.18 * (1.0 - 0.40 * md))
   + sf * vec3(0.24, 0.42, 0.58) * (0.38 * (1.0 - 0.48 * md) * shade_gate);
  ib += sunlight * vec3(0.07, 0.25, 0.40) * (0.011 * (1.0 - 0.55 * md) * (0.35 + 0.65 * tk) * (1.0 - 0.35 * deep_f));
  ib += sunlight * vec3(0.72, 0.90, 1.00) * (bg * 0.072 * (1.0 - 0.60 * md));
  var ni = vec3(0.0, 1.0, 0.0);
  if ws.w >= 0.5 && mic > 0.005 {
   let mn = (vec2(rain_noise(p0 * 4.2 + vec2(1.1, 6.4)), rain_noise(p0 * 4.2 + vec2(7.9, 2.3))) - 0.5)
    * (0.038 * mic * (1.0 - 0.7 * md));
   ni = normalize(vec3(mn.x, 1.0, mn.y));
  }
  let ifres = 0.020 + 0.980 * pow(1.0 - max(dot(ni, v), 0.0), 5.0);
  let ri = clamp(0.10 + 0.26 * cf + 0.24 * ie, 0.09, 0.54);
  let a2 = ri * ri * ri * ri; let nh = max(dot(ni, hi), 0.0); let dn = nh * nh * (a2 - 1.0) + 1.0;
  let ispec = sunlight * min(16.0, a2 * 0.101859 / (dn * dn) * ifres) * (1.0 + 0.35 * cf);
  let er_i = mix(er, max(er, sky_r * 0.45), 0.24 * (1.0 - md) * (1.0 - 0.65 * paths.mirror_coverage));
  ic = mix(ib, er_i, clamp(ifres * 0.58 * (1.0 - 0.48 * cf) * (1.0 - 0.40 * md), 0.14, 0.50)) + ispec;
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
let wf = shadows.weather_flash.w;
if wf > 0.001 {
 let tb = shadows.weather_flash.xz - input.world.xz; let bd = max(length(tb), 1.0); let bdir = tb / bd;
 let lf = normalize(vec3(bdir.x, clamp(shadows.weather_flash.y * 0.26 / bd, 0.12, 0.52), bdir.y));
 let nhf = max(dot(n, normalize(lf + v)), 0.0); let rf = reflect(-v, n);
 let az = max(dot(rf.xz / max(length(rf.xz), 1e-4), bdir), 0.0);
 let vz = max(dot(-v.xz / max(length(v.xz), 1e-4), bdir), 0.0);
 let top = clamp(shadows.weather_flash.y / bd, 0.32, 0.98);
 let col = smoothstep(-0.06, 0.05, rf.y) * (1.0 - smoothstep(top, top + 0.25, rf.y));
 let liq = 1.0 - im; let att = 1.0 / (1.0 + bd * bd / 24000.0);
 let rd = 0.28 + 0.92 * smoothstep(-0.12, 0.22, dot(n.xz, -bdir) + 0.08 * (1.0 - liq));
 let vs = 1.0 / (1.0 + 24.0 * variance);
 let cc = min((pow(vz, mix(42.0, 96.0, liq)) * rd * 1.15 + pow(az, mix(18.0, 38.0, liq)) * col * 1.25) * att * vs, 1.55);
 let hc = min((pow(vz, mix(12.0, 26.0, liq)) * rd * 0.48 + pow(az, mix(5.0, 10.0, liq)) * col * 0.46
  + pow(nhf, mix(22.0, 62.0, liq)) * 0.85 * vs) * att, 1.85) + 0.025 * att;
 var fl = (vec3(0.36, 0.72, 1.28) * (hc * 2400.0) + vec3(0.68, 0.88, 1.22) * (cc * 2600.0))
  * (wf * mix(0.45, 1.0, fresnel) * mix(0.22, 1.0, smoothstep(0.08, 0.42, wd)));
 fl *= 1.0 / (1.0 + dot(fl, vec3(0.2126, 0.7152, 0.0722)) / 1800.0);
 light += fl;
}
