    // AO affects the ambient source only; direct Sun and local lights retain
    // their independent visibility and incident irradiance.
    // Material occlusion (the record's strength times the ORM texture's red) attenuates
    // ambient light alone. Flag bit 0 marks an occlusion-only texture, such as a greyscale
    // map with R = G = B, whose green and blue must not scale roughness or metalness.
    let orm_rm = select(orm.gb, vec2(1.0), (material.flags.x & 1u) != 0u);
    let turn_over = scene_two_sided_material && !front_facing;
    let rain_facing = select(normalize(input.normal), -normalize(input.normal), turn_over);
    let rained = evaluate_weather_surface(input.world_position, rain_facing,
        material.base.rgb*base.rgb, material.surface.z*orm_rm.y, material.surface.y*orm_rm.x,
        select(shading_normal, -shading_normal, turn_over), receiver.dx, receiver.dy, (material.flags.x >> 4u) & 7u);
    let surface_base = rained.base;
    let metalness = rained.metalness;
    let roughness = rained.roughness;
    var n = rained.normal;
    let surface_ao = mix(clamp(material.surface.x*orm.r, 0.0, 1.0), 1.0, smoothstep(0.20, 0.68, rained.snow));
    let weather_fresnel = rained.fresnel_scale;
    var v = vec3(0.0,0.0,-1.0);
    var h = light.half_vector_fresnel.xyz;
    var fresnel_power = light.half_vector_fresnel.w;
    if view_aux.flags.x == 1u {
        v = normalize(view.camera_xyz_time.xyz-input.world_position);
        let hv = light.direction_to_light.xyz+v;
        h = v;
        if dot(hv,hv)>0.000001 { h = normalize(hv); }
        let fp = clamp(1.0 - dot(v, h), 0.0, 1.0);
        let fp2 = fp * fp;
        fresnel_power = surface_sheen*weather_fresnel*(fp2*fp2*fp);
    }
    // Smooth interpolation can put a shading normal behind V on the visible
    // face: a front-facing triangle, or either face of a two-sided material
    // once its normal is oriented to the raster side above. Lift it just onto
    // V's visible side, so direct, local and environment lighting share a valid
    // normal and its tangential slope stays continuous through zero. Reflecting
    // it instead flips grazing slopes that face the Sun away from a camera
    // looking into it. Preserve real raster backfaces of one-sided materials and
    // the authored normal used above for geometric shadow bias. Keep the
    // projection branchless across neighbouring samples of a snow drift.
    // The sky and BRDF reject a normal on the far side of the tangent.
    if front_facing || scene_two_sided_material {
        let lift = max(0.0, 0.01 - dot(n, v));
        n = normalize(n + lift * v);
    }
