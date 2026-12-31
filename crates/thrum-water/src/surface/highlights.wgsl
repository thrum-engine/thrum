    if !hollow_surface {
        let local=transpose(frame);
        let sun_glint=solar_glitter(slope,covariance,local*v,local*l,water.long_covariance[5].w);
        // Preserve the solar trail but bound unresolved sub-pixel
        // flashes before they reach the half-float scene and history.
        light+=sunlight*min(48.,sun_glint);
    } else {
        let h=normalize(l+v);let nh=max(dot(n,h),0.0);let nl=max(dot(n,l),0.0);
        let r2=roughness*roughness;let a2=r2*r2;let denom=nh*nh*(a2-1.0)+1.0;let d=a2/(3.14159265*denom*denom);
        let gv=2.0*nv/(nv+sqrt(a2+(1.0-a2)*nv*nv));
        let gl=2.0*nl/(nl+sqrt(a2+(1.0-a2)*nl*nl));
        let fh=water_fresnel(max(dot(v,h),0.0));
        var glint = d*gv*gl*fh/(4.0*nv+0.00001);
        // Broaden the capillary lobe at grazing illumination so it
        // resolves the curved front over several pixels.
        let wide = max(a2, mix(0.0169, 0.0324, low_sun));
        let wdenom = nh*nh*(wide-1.0)+1.0;
        let wd = wide / (3.14159265 * wdenom * wdenom);
        let wg_v = 2.0*nv / (nv + sqrt(wide + (1.0-wide)*nv*nv));
        let wg_l = 2.0*nl / (nl + sqrt(wide + (1.0-wide)*nl*nl));
        glint = mix(glint, wd*wg_v*wg_l*fh/(4.0*nv+0.00001), mix(0.36, 0.70, low_sun));
        let peak=mix(0.25,0.0065,low_sun);
        light += sunlight * (glint / (1.0 + glint / peak));
    }
    let uv=input.clip.xy*view_aux.viewport_inv_viewport.zw;
    if FOAM_ENABLED {
        // The film is on the oriented free surface. Its sky view and
        // projected sunlight differ from the irradiance in a deep column.
        if whitewater.y>0.0 {
            var film_normal=n;
            if dot(grain.xy,grain.xy)>0.0 {
                film_normal=normalize(n-grain.x*frame[0]-grain.y*frame[2]);
            }
            let film=environment_diffuse(film_normal)+foam_beam*max(0.,dot(film_normal,l));
            let diffuse = film * froth(whitewater.z) * (1. + 0.40 * grain.z);
            var layer = diffuse;
            if grain.w > 0. {
                // A wet patch can reflect the boat as well as the sky.
                // Reuse the filtered path. The whole interface bounds
                // the specular energy that survives the bubble layer.
                let single = water_fresnel(abs(dot(film_normal, v)));
                let share = grain.w * min(1., 0.38 * single / max(0.05, fresnel));
                layer = (1. - share * fresnel) * diffuse + share * paths.reflected;
            }
            light = mix(light, layer, whitewater.y);
        }
    }
