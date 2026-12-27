fn gaussian_lower_tail(x: f32) -> f32 {
    return 0.5 * (1.0 + sign(x) * sqrt(1.0 - exp(-0.63662 * x * x)));
}
// Approximate the inverse of gaussian_lower_tail for a one-sided
// interval, clipping only the two infinite tails.
fn film_quantile(cover:f32)->f32 {
    let c=2.*cover-1.;
    return sign(c)*sqrt(-1.57079633*log(max(1.e-7,1.-c*c)));
}

// A breaking wave carries patches of air in the water and film on
// its surface. Resolve the same large eddies in both. The smaller
// bubbles along their edges contribute only to the film's fine detail.
fn swash_cover(stocks:vec4<f32>,material:vec4<f32>, active_face:f32,
        grain:ptr<function,vec4<f32>>,plume:ptr<function,vec2<f32>>)->f32 {
    let air=clamp(stocks.x,0.,1.);
    let film=stocks.y+stocks.z;
    if max(film, air)<=0.0001 {return film;}
    let young=stocks.y/max(0.0001,film);
    let drained=1.-young;
    let fresh=select(1.-(1.-active_face)*drained*drained,active_face,RUNUP_SURF);
    // Air contributes to the film as it surfaces in transport. Until
    // then it scatters the transmitted light below the surface.
    let overlap=select(smoothstep(0.,0.22,air),1.,RUNUP_SURF);
    let fraction=mix(min(film,1.),1.-exp(-film),overlap);
    let label=material.xy;
    let size=material.z;
    // Filter each eddy over the pixel and half its travel in a frame.
    // The overturning face can move many bubbles but only a fraction of
    // a large eddy. Rotate successive scales to break up the lattice.
    let rotation=mat2x2(vec2(0.8,0.6),vec2(-0.6,0.8));
    let inv_sigma=sqrt(12.)*35./26.;
    let blur2=size*size+0.25*material.w*material.w;
    let frequencies=vec3(0.76,1.96,5.08);
    let weights=sqrt(vec3(0.39,0.32,0.21))*inverseSqrt(vec3(1.)+(7./13.)*frequencies*frequencies*blur2);
    let a0=foam_grain(label*frequencies.x+71.);
    let a1=foam_grain(rotation*(label*frequencies.y+0.85*a0.yz)-11.);
    let curl=vec2(a1.z,-a1.y);
    let a2=foam_grain(label*frequencies.z+1.23*curl+vec2(a1.x,a0.x));
    let offset=inv_sigma*dot(weights,vec3(a0.x,a1.x,a2.x)-0.5);
    let gain=inverseSqrt(1.-dot(weights,weights));
    if air>0.0001 {
        // Air is concentrated at impact and diluted as it rises.
        // Clumps overlap at high concentration. Dividing by their
        // area preserves the mean volume, even as the lens recedes.
        let void_fraction=mix(0.05,0.18,max(active_face,young));
        let clump=void_fraction*AIR_SCALE/AIR_COLUMN;
        let area=max(air,1.-exp(-air/clump));
        let occupied=gaussian_lower_tail((film_quantile(area)-offset)*gain);
        *plume=vec2(occupied,1./area);
    }
    if fraction<=0.0001 || fraction>=1. {return fraction;}
    let local=gaussian_lower_tail((film_quantile(fraction)-0.90*offset)*inverseSqrt(1.-0.81*dot(weights,weights)));
    let tilt=weights.x*a0.yz+weights.y*(transpose(rotation)*a1.yz)+weights.z*a2.yz;
    *grain=vec4(0.68*tilt,0.58*clamp(-offset,-1.,1.),0.32*young);
    if local<=0.0001 || local>=0.999 || size>=0.8 {return local;}
    let frequency=4.;
    let contrast=inverseSqrt(1.+(7./13.)*frequency*frequency*0.25*material.w*material.w);
    // The local bubble field spans a foam cell down to the
    // 2.5 mm mean bubble diameter. Keep its unresolved variance
    // even on a magnified crest. A zero-width contour gives
    // connected lines on the face even at tiny film fractions.
    var place=label*frequency+vec2(0.69,0.37)*a2.x;
    var mean=0.;
    var variance=0.;
    var diameter=frequency*size;
    // Six logarithmic bands from 4 to 400 cycles per metre.
    // The projected area per logarithmic radius interval is
    // proportional to r^3 n(r). Above the Hinze scale the bubble
    // spectrum gives r^(-1/3). Fade toward the older clustered
    // pattern as air drains from the roller.
    // Integrate the last band statistically even at the lens.
    let scale=2.51188643; // 100^(1/5)
    let ratio=vec2(0.54116953,1.35935639);
    var power=vec2(0.47065274,0.06768084);
    let share=vec2(1.-fresh,fresh);
    // Independent fresh and drained contributions add in variance.
    let fractions=select(share*share,share,RUNUP_SURF);
    var axes=mat2x2(vec2(1.,0.),vec2(0.,1.));
    var normal=vec2(0.);
    for(var i=0u;i<5u;i++) {
        if diameter>=2. {break;}
        let q=diameter*diameter;
        let retained=(1.-smoothstep(0.25,2.,diameter))*inverseSqrt(1.+(7./13.)*q);
        let a=sqrt(dot(power,fractions))*retained*contrast;
        power*=ratio;
        let sample=foam_grain(place);
        mean+=a*(sample.x-0.5);
        normal+=a*(transpose(axes)*sample.yz);
        axes=rotation*axes;
        variance+=a*a;
        place=rotation*place*scale+vec2(21.3,-13.7);
        diameter*=scale;
    }
    // Give a fully resolved isotropic bubble field unit mean square slope.
    let strength=select(active_face,max(active_face,0.5*young*local),RUNUP_SURF);
    *grain+=vec4(normal*(1.18*strength),0.,0.);
    return gaussian_lower_tail((film_quantile(local)-inv_sigma*mean)*inverseSqrt(1.-variance));
}
