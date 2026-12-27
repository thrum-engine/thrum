struct SprayParcel {
    origin_time: vec4<f32>,
    drift_cover_seed: vec4<f32>,
}

// Below 448 are crest, impact and ordinary contact parcels. A free
// bow fan stores launch speed like a strike. The attached sheet uses
// the higher range to identify adjacent stations in the hull bank.
const BOW_FAN = 448.0;
