    // A dielectric interface splits the reflected and transmitted paths by R.
    // The environment lends its filtered radiance; its opaque-material DFG is not R.
    let bent_n=select(normalize(vec3(-slope.x+reduced.x,1.,-slope.y+reduced.y)),n,use_sheet_normal||hollow_surface);
    let paths=water_optical_paths(row,input.world,vec2<u32>(input.clip.xy),n,v,covariance,reflected.rgb,fresnel,hollow_surface,input.body,bent_n);
