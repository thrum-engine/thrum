    if PLUNGING_SURF && use_sheet_normal {
        let axis=vec2(water.long_covariance[2].w,water.long_covariance[3].w);
        let window=sky_window(axis,input.rest_tangent_x,input.rest_tangent_z,input.crest_slope);
        // A finite solar disc, half an angular quantization step and the
        // unresolved slope variance of the edge as seen from this pixel.
        let spread=sqrt(variance+0.01081*0.01081);
        sunlight *= sky_fraction(window,l,spread);
        // A glint needs an uninterrupted path through air. Light scattered
        // by the bulk also arrives through the opposing sheet. Estimate
        // its slant depth from the measured second face where available,
        // falling back to one RMS elevation over the trough.
        let support=length(input.exit_plane.xyz);
        let separation=2.0*input.exit_plane.w/max(0.001,support-input.exit_plane.w);
        let gap=mix(water.scatter.w+max(0.,row.level-input.world.y),separation,smoothstep(0.05,0.98,support));
        let cosine=sqrt(1.0-(1.0-l.y*l.y)/(1.333*1.333));
        let direct=sky_fraction(window,l,max(spread,0.5));
        let through=sheet_transmission(gap/cosine)*(1.0-water_fresnel(max(l.y,0.0)));
        incident=sky_light+incident_beam*max(l.y,0.0)*mix(through,vec3(1.),direct);
        // A highlight needs a clear solar disc, but whitewater also
        // receives the light transmitted by the roof. Apply the second
        // Fresnel loss on leaving that same locally parallel sheet.
        let escape=through*(1.-water_fresnel(max(l.y,0.)));
        foam_beam=mix(incident_beam*escape,incident_beam,sky_fraction(window,l,spread));
        passage.window=window;
        passage.width=sqrt(0.01081*0.01081+variance/f32(max(2u,water.overlay.w)));
        passage.water_light=incident*water.scatter.rgb/3.14159265;
        passage.attenuation=sheet_transmission(gap);
    }
    var h:Hollow;
    var opposite_variance=0.;
    if CAVITY_NODES>0u && PLUNGING_SURF && OPTICS_ENABLED && use_sheet_normal && water.overlay.w>=4u {
        h=hollow_at(input.world,frame[1]);
        if FOAM_ENABLED && h.support>0. && (whitewater.y>0. || whitewater.x*plume.x>0.) {
            let wet=attached_water(h);
            whitewater.y*=wet;
            plume.x*=wet;
        }
        let bands=vec3(water.recovery[0].w,water.recovery[1].w,water.recovery[2].w);
        opposite_variance=tail+0.5*dot(bands,row.gains.yzw*row.gains.yzw)+0.5*variance;
    }
    var reflected=reflected_sky(slope, covariance, transpose(frame) * v, frame,passage);
    let fresnel=clamp(reflected.w,0.0,1.0);
    if h.support>0. {
        let ray=reflect(-v,n);
        let wall=first_wall(h,ray,1.);
        if wall.weight>0. {
            let footprint=sqrt(max(1.e-6,variance));
            let cover=wall.weight*smoothstep(0.,2.*footprint,-dot(ray,wall.normal));
            let bounce=across_hollow(input.world,ray,wall,row.level,opposite_variance,l,incident_beam,incident);
            reflected=vec4(mix(reflected.rgb,bounce*fresnel,cover),fresnel);
        }
    }
