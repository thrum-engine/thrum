    if PLUNGING_SURF && OPTICS_ENABLED && use_sheet_normal {
        // Continue the refracted sightline to the opposite face of a
        // plunging jet. Its local exit plane was measured on the same
        // retarded section as the drawn surface. A ray that misses the
        // plane or reflects internally retains the deep-water path.
        let support = length(input.exit_plane.xyz);
        if support > 0.06 && h.support<1. {
            let exterior = input.exit_plane.xyz/support;
            let ray = refract(-v,n,1.0/1.333);
            let incidence = dot(exterior,ray);
            let cosine2 = 1.0-1.333*1.333*(1.0-incidence*incidence);
            if incidence>0.0 && cosine2>0.0 {
                let air=refract(ray,-exterior,1.333);
                let separation=2.0*input.exit_plane.w/max(0.001,support-input.exit_plane.w);
                let distance=separation/incidence;
                let attenuation=sheet_transmission(distance);
                let single=jet_scatter(ray,l,exterior,separation,distance,attenuation);
                let sky=environment_sky_radiance(air);
                let visibility=smoothstep(0.06,0.93,support)*smoothstep(0.0,0.075,air.y);
                // Replace a complete path only where the second interface
                // opens to the sky. At grazing incidence the Fresnel loss
                // hands the light back to the internal continuation.
                let visible=visibility*(1.0-water_fresnel(sqrt(cosine2)))*(1.-h.support);
                let jet=sky_light*water.scatter.rgb/3.14159265*(1.0-attenuation)
                    +incident_beam*single + sky*attenuation;
                light=mix(light,paths.reflected+(1.0-fresnel)*mix(jet,bubbles.xyz,bubbles.w),visible);
            }
        }
        if h.support>0. {
            let ray=sheet_ray;
            let incidence=dot(wall.normal,ray);
            if wall.weight>0. && incidence>0. {
                let separation=incidence*wall.travel;
                let attenuation=sheet_transmission(wall.travel);
                // In-plane Snell differential for entry normal rotation.
                let a=1.-nv/(1.333*max(0.001,-dot(n,ray)));
                let fan=0.5*variance*a*a;
                let rear=exit_wind(h,wall,ray,input.world,row.gains.yzw,max(length(dx),length(dy)),
                    fan,tail,max(0.,opposite_variance-0.5*variance));
                let single=jet_scatter(ray,l,rear.xyz,separation,wall.travel,attenuation);
                let exit=escape_cone(ray,rear.xyz,rear.w+fan);
                let sky=environment_sky_radiance(select(vec3(0.,1.,0.),exit.xyz,exit.w>0.));
                var open=exit.w;
                if open>0. {
                    let origin=h.point+section_point(h,ray)*(wall.travel/h.cell);
                    open*=sky_from_barrel(h,origin,exit.xyz,rear.w+fan);
                }
                let facet=1.333*ray-l;
                let solar=through_sun(ray,rear.xyz,l,rear.w+fan*1.333*1.333/dot(facet,facet));
                let source=sky_light*water.scatter.rgb/3.14159265;
                let bounce=incident*water.scatter.rgb/3.14159265;
                let through=mix(bounce,sky,open)+incident_beam*min(48.,solar);
                let jet=source*(1.-attenuation)+incident_beam*single+through*attenuation;
                light=mix(light,paths.reflected+(1.-fresnel)*mix(jet,bubbles.xyz,bubbles.w),
                    wall.weight*smoothstep(0.,0.22,incidence));
            }
        }
    }
