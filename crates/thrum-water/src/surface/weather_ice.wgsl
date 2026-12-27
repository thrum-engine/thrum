  // Layered lake/river ice: glacial slab, parallax cracks/bubbles, rim, thaw pools, powder snow, lightning.
  if water_ice_mask > 0.004 || water_ice_edge > 0.004 {
    let ws = shadows.weather_surface;
    let md = smoothstep(0.05, 0.72, ws.z);
    let px = max(length(dx), length(dy));
    let mac = 1.0 - smoothstep(0.18, 0.85, px);
    let mic = 1.0 - smoothstep(0.04, 0.30, px);
    let p0 = input.world.xz;
    let hi = normalize(l + v);
    let ipi = incident * 0.31830989;
    let sd = smoothstep(0.15, 0.92, ws.x) * (1.0 - 0.88 * md);
    // Soft wind-drifted powder coverage first so buried ice skips Voronoi & bubbles.
    var sm = -1.0; var sb = 0.0; var ss = 0.98;
    if sd > 0.02 && water_ice_mask > 0.35 {
      let wv = shadows.weather_wind.xy; let wl = length(wv);
      let wd = select(vec2(1.0, 0.0), wv / max(wl, 1e-4), wl > 0.05);
      let sa = dot(p0, wd); let sc = dot(p0, vec2(-wd.y, wd.x));
      let ed = select(0.0, rain_noise(p0 * 0.22 + vec2(9.1, 3.4)) - 0.5, ws.w >= 0.5);
      let dm = rain_noise(vec2(sa * 0.08, sc * 0.17) + vec2(2.4 + ed * 0.9, 6.1));
      let th = mix(0.84, 0.26, sd);
      if 0.72 * dm + 0.38 > th - 0.17 {
        let dr = rain_noise(vec2(sa * 0.24, sc * 0.56) + vec2(7.3, 1.8 + dm * 1.3));
        sm = 0.72 * dm + 0.28 * dr - th;
        sb = smoothstep(0.42, 0.82, water_ice_mask) * smoothstep(-0.17, 0.21, sm);
        if sb > 0.004 && ws.w >= 0.5 && mac > 0.005 {
          ss = 0.96 + 0.06 * rain_noise(vec2((sa + 0.35) * 0.24, sc * 0.56) + vec2(7.3, 1.8));
        }
      }
    }
    var ic = vec3(0.0); var cid = 0.5; var er = vec3(0.0); var ff = 0.02;
    if sb >= 0.96 && sd >= 0.85 && ws.z <= 0.05 && water_ice_edge < 0.004 {
      let ds = max(hi.y, 0.0) * max(hi.y, 0.0) * -0.62985 + 1.0;
      ic = vec3(0.79, 0.84, 0.90) * (ipi * ss) + sunlight * (0.004713 * max(l.y, 0.0) / (ds * ds));
    } else {
      er = paths.reflected / max(fresnel, 0.02);
      ff = water_fresnel(max(v.y, 0.0));
      let ray = refract(-v, vec3(0.0, 1.0, 0.0), 1.0 / 1.31);
      let par = ray.xz / max(-ray.y, 0.24);
      let tk = clamp(water_ice_mask * (0.48 + 0.52 * ws.y), 0.0, 1.0);
      // Domain-warped surface & parallax stress fractures (warp temps scoped here).
      var ck = vec4(0.0); var mc = 0.0; var midc = 0.0; var tn = 0.5;
      if mac > 0.005 {
        let aa = max(0.014, px * 0.22);
        let wa = vec2(rain_noise(p0 * 0.28 + vec2(1.7, 9.2)), rain_noise(p0 * 0.28 + vec2(8.3, 2.8))) - 0.5;
        tn = wa.y + 0.5;
        var wb = vec2(0.0);
        if ws.w >= 0.5 {
          wb = vec2(rain_noise(p0 * 1.35 + wa * 2.1 + vec2(5.1, 3.4)),
            rain_noise(p0 * 1.35 + wa * 2.1 + vec2(11.7, 6.9))) - 0.5;
        }
        let st = mat2x2(0.72, -0.28, 0.36, 1.18);
        let w0 = st * p0 + wa * 1.85 + wb * 0.46;
        let vm = weather_voronoi(w0 * 0.36);
        cid = mix(0.5, vm.y, mac);
        var gt = smoothstep(-0.32, 0.08, wa.x); var pn = 0.65 + 0.70 * vm.y;
        if ws.w >= 0.5 {
          gt = smoothstep(0.18, 0.58, rain_noise(w0 * 0.42 + vec2(3.1, 7.7)));
          pn = 0.55 + 0.90 * rain_noise(p0 * 1.15 + vec2(vm.y * 7.3, 2.1));
        }
        ck.x = (1.0 - smoothstep(0.0, 0.022 * pn + aa, vm.x)) * mac * (0.28 + 0.72 * gt);
        ck.y = (1.0 - smoothstep(0.0, 0.072 * pn + aa, vm.x)) * mac * (0.25 + 0.75 * gt);
        if ws.w >= 1.5 && mic > 0.005 {
          let mp = mat2x2(0.58, 0.81, -0.81, 0.58) * p0 + wa * 0.85 + wb * 0.52 + vec2(vm.y * 4.1, -vm.y * 3.3);
          mc = (1.0 - smoothstep(0.0, 0.024 + max(0.016, px * 0.48), weather_voronoi(mp * 1.25).x))
            * mic * smoothstep(0.32, 0.78, rain_noise(p0 * 0.78 + vec2(4.2, 7.8)));
        }
        if ws.w >= 0.5 {
          let w1 = w0 + st * (par * 0.10);
          let vd = weather_voronoi(w1 * 0.36).x;
          let df = mac * (0.30 + 0.70 * gt);
          ck.z = (1.0 - smoothstep(0.0, 0.048 + aa * 1.2, vd)) * df;
          ck.w = (1.0 - smoothstep(0.0, 0.145 + aa * 1.8, vd)) * df;
          if ws.w >= 2.5 && mic > 0.005 {
            midc = (1.0 - smoothstep(0.0, 0.036 + aa * 1.1, weather_voronoi(mix(w0, w1, 0.48) * 0.36).x))
              * mic * (0.30 + 0.70 * gt);
          }
        }
      }
      // Pale-glacial slab albedo + parallax trapped air bubbles + translucent icy-blue fissures.
      let p2a = p0 + par * 0.22;
      let pk = select(0.0, smoothstep(0.36, 0.74, rain_noise(p2a * 0.78 + vec2(3.7, 9.1))), mac > 0.005);
      let tone = clamp(0.35 * tk + 0.20 * (cid - 0.5) + 0.144 * pk * mac + 0.16 * tn, 0.0, 1.0);
      var alb = mix(vec3(0.38, 0.58, 0.72), vec3(0.62, 0.80, 0.90), tone);
      if mac > 0.005 && ws.w >= 0.5 && mic > 0.01 {
        let g = p2a * 3.5; let h = rain_random(vec2<i32>(floor(g)), 61u);
        let d = length((fract(g) - (0.28 + 0.44 * h.xy)) * vec2(1.0, 0.78 + 0.44 * h.z));
        let r = 0.10 + 0.14 * h.z; let m = pk * step(0.22, h.z) * mic;
        let rim = m * smoothstep(r * 0.75, r * 1.15, d) * (1.0 - smoothstep(r * 1.15, r * 1.55, d));
        var up = m * (1.0 - smoothstep(r * 0.35, r + px * 0.35, d)); var lo = 0.0;
        if ws.w >= 1.5 {
          let g2 = p2a * 6.8 + vec2(4.3, 7.1); let h2 = rain_random(vec2<i32>(floor(g2)), 73u);
          let r2 = 0.08 + 0.14 * h2.z;
          up = max(up, pk * (1.0 - smoothstep(r2 * 0.30, r2 + px * 0.65, length(fract(g2) - (0.26 + 0.48 * h2.xy))))
            * step(0.30, h2.z) * 0.88 * mic);
          let gb = (p0 + par * 0.28) * 4.1 + vec2(2.7, 5.9); let hb = rain_random(vec2<i32>(floor(gb)), 89u);
          let rb = 0.10 + 0.14 * hb.z;
          lo = pk * (1.0 - smoothstep(rb * 0.30, rb + px * 0.45, length(fract(gb) - (0.28 + 0.44 * hb.xy))))
            * step(0.20, hb.z) * mic;
        }
        alb = mix(alb, vec3(0.09, 0.29, 0.46), rim * 0.30 * tk);
        alb = mix(alb, vec3(0.66, 0.86, 0.96), lo * 0.72 * tk);
        alb = mix(alb, vec3(0.86, 0.94, 0.99), up * 0.86 * tk);
      }
      alb = mix(alb, vec3(0.09, 0.29, 0.46), ck.w * 0.52 * tk);
      alb = mix(alb, vec3(0.16, 0.54, 0.76), ck.z * 0.74 * tk);
      alb = mix(alb, vec3(0.28, 0.68, 0.88), midc * 0.64 * tk);
      let cs = 1.0 - 0.55 * md; let cf = clamp((ck.x + mc * 0.72) * cs, 0.0, 1.0);
      alb = mix(alb, vec3(0.72, 0.86, 0.95), ck.y * 0.16 * cs);
      alb = mix(alb, vec3(0.76, 0.89, 0.96), clamp(cf * (0.48 + 0.24 * tk), 0.0, 0.68));
      var ib = alb * ipi;
      let wd = max(0.0, row.level - row.bed);
      if OPTICS_ENABLED && wd < 0.70 {
        let sc = (1.0 - smoothstep(0.05, 0.70, wd)) * (1.0 - tk * 0.65) * 0.28;
        ib = mix(ib, paths.behind * exp(-vec3(0.85, 0.38, 0.24) * max(wd, 0.10)) + ib * 0.28, sc);
      }
      ib += sunlight * vec3(0.18, 0.48, 0.70) * (0.032 * (1.0 - 0.55 * md) * (0.4 + 0.6 * tk));
      var ni = vec3(0.0, 1.0, 0.0);
      if ws.w >= 0.5 && mic > 0.005 {
        let mn = (vec2(rain_noise(p0 * 4.2 + vec2(1.1, 6.4)), rain_noise(p0 * 4.2 + vec2(7.9, 2.3))) - 0.5)
          * (0.045 * mic * (1.0 - 0.7 * md));
        ni = normalize(vec3(mn.x, 1.0, mn.y));
      }
      let ifres = 0.018 + 0.982 * pow(1.0 - max(dot(ni, v), 0.0), 5.0);
      let ri = clamp(0.14 + 0.22 * cf + 0.20 * water_ice_edge, 0.12, 0.56);
      let a2 = ri * ri * ri * ri; let nh = max(dot(ni, hi), 0.0); let dn = nh * nh * (a2 - 1.0) + 1.0;
      let ispec = sunlight * min(14.0, a2 * 0.101859 / (dn * dn) * ifres);
      ic = mix(ib, er, clamp(ifres * 0.54 * (1.0 - 0.50 * cf) * (1.0 - 0.48 * md), 0.04, 0.48)) + ispec;
      // Active thaw: dark mirror-glossy domain-warped meltwater pools & capillary wet collar.
      var mp_w = 0.0;
      if ws.z > 0.05 {
        let on = smoothstep(0.05, 0.28, ws.z);
        let mw = vec2(rain_noise(p0 * 0.24 + vec2(11.3, 5.2)), rain_noise(p0 * 0.24 + vec2(4.7, 17.9))) - 0.5;
        let mp = mat2x2(0.85, -0.25, 0.35, 1.15) * p0 + mw * 2.3;
        let p1 = rain_noise(mp * 0.19 + vec2(6.1, 13.4));
        let p2 = rain_noise(mp * 0.58 + vec2(-mw.y * 1.5, mw.x * 1.5) + vec2(3.1, 14.7));
        var pf = 0.68 * p1 + 0.32 * p2;
        if ws.w >= 0.5 && mac > 0.005 { pf = 0.58 * p1 + 0.28 * p2 + 0.14 * rain_noise(mp * 1.45 + vec2(9.2, 2.6)); }
        pf += ck.y * 0.045;
        let pt = mix(0.75, 0.515, md);
        mp_w = smoothstep(pt - 0.032, pt + 0.028, pf) * on * water_ice_mask;
        let col = smoothstep(pt - 0.095, pt + 0.010, pf) * on * water_ice_mask;
        var wa = mix(vec3(0.09, 0.17, 0.24), vec3(0.15, 0.24, 0.32), tone);
        wa = mix(wa, vec3(0.045, 0.145, 0.23), ck.w * 0.34 * tk);
        wa = mix(wa, vec3(0.067, 0.227, 0.319), ck.z * 0.30 * tk);
        wa = mix(wa, vec3(0.24, 0.36, 0.44), ck.x * 0.14);
        let nhm = max(hi.y, 0.0); let dm = nhm * nhm * -0.9999985 + 1.0;
        let pfres = clamp(ff * mix(0.90, 1.06, paths.mirror_coverage), 0.035, 0.72);
        let mspec = sunlight * min(24.0, 2.29279e-7 / (dm * dm) * max(pfres, 0.04));
        ic = mix(ic, ic * vec3(0.78, 0.84, 0.89), md * 0.38);
        ic = mix(ic, ic * vec3(0.56, 0.65, 0.72), col * (1.0 - mp_w) * 0.72);
        ic = mix(ic, mix(wa * ipi, er, pfres) + mspec, mp_w * 0.96);
      }
      // Soft wind-drifted powder snow patches atop thick ice.
      if sd > 0.02 && water_ice_mask > 0.35 && sm + ck.x * 0.08 > -0.17 {
        let s = smoothstep(0.42, 0.82, water_ice_mask) * smoothstep(-0.17, 0.21, sm + ck.x * 0.08) * (1.0 - mp_w * 0.98);
        if s > 0.004 {
          let ds = max(hi.y, 0.0) * max(hi.y, 0.0) * -0.62985 + 1.0;
          let salb = mix(vec3(0.79, 0.84, 0.90), vec3(0.54, 0.60, 0.66), md);
          ic = mix(ic, salb * (ipi * ss) + sunlight * (0.004713 * max(l.y, 0.0) / (ds * ds)),
            clamp(s * mix(0.84, 1.0, sd), 0.0, 1.0));
        }
      }
    }
    light = mix(light, ic, water_ice_mask);
    // Frosted nucleation rim on freeze; dark reflective slushy margin on thaw.
    if water_ice_edge > 0.004 {
      let rc = rain_noise(p0 * 4.8 + vec2(cid * 3.1, -cid * 2.3)); let mr = smoothstep(0.05, 0.55, ws.z);
      light = mix(light, vec3(0.88, 0.94, 0.98) * ipi * 1.04, water_ice_edge * smoothstep(0.14, 0.70, rc) * (1.0 - mr) * 0.88);
      let sr = clamp(ff * mix(0.75, 0.95, paths.mirror_coverage), 0.04, 0.55);
      light = mix(light, mix(vec3(0.13, 0.21, 0.27) * ipi, er, sr), water_ice_edge * mr * (0.50 + 0.50 * rc) * 0.72);
    }
  }
  // Twilight-safe directional lightning flash reflection across dark storm waves and frozen lake ice.
  let wf = shadows.weather_flash.w;
  if wf > 0.001 {
    let tb = shadows.weather_flash.xz - input.world.xz; let bd = max(length(tb), 1.0); let bdir = tb / bd;
    let lf = normalize(vec3(bdir.x, clamp(shadows.weather_flash.y * 0.32 / bd, 0.16, 0.58), bdir.y));
    let nhf = max(dot(n, normalize(lf + v)), 0.0); let rf = reflect(-v, n);
    let az = max(dot(rf.xz / max(length(rf.xz), 1e-4), bdir), 0.0);
    let top = clamp(shadows.weather_flash.y / bd, 0.28, 0.95);
    let col = smoothstep(0.0, 0.07, rf.y) * (1.0 - smoothstep(top, top + 0.28, rf.y));
    let liq = 1.0 - water_ice_mask; let att = 1.0 / (1.0 + bd * bd / 18000.0);
    let spec = min((pow(az, mix(22.0, 68.0, liq)) * col * 0.95 + pow(az, mix(6.0, 14.0, liq)) * col * 0.24
      + pow(nhf, mix(42.0, 150.0, liq)) * 0.62) * att, 1.35) + 0.016 * att;
    light += vec3(0.68, 0.84, 1.08) * (wf * 732.1127 * spec * max(fresnel, 0.10));
  }
