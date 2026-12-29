    let diffuse=(1.0-t)*ao*(1.0-metalness)*base*(vec3(1.0)-ess)*far_field/3.14159265359
        + t*transmission.rgb*ao*(1.0-metalness)*base*(vec3(1.0)-ess)*behind/3.14159265359;
    // A hit on the previous picture is already lit. Only the sky part
    // of the reflection loses light to contact and the local horizon.
    let environment_open_sky=surface_open_sky(far_field,n);
    let ssr = reflected_light(world_position,n,v,ray,r,pixel_position);
    let env_share = (1.0 - ssr.a) * (environment_open_sky*environment);
    let hit_share = ssr.a * ssr.rgb;
    // Single-scatter GGX energy loss is retained; aerial and pre-exposure are
    // applied once by the caller after direct, indirect and emissive combine.
