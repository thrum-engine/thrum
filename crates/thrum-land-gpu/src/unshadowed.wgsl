// A dry scene without Sun shadows binds no shadow maps.
fn ground_receives(plain: VertexOutput, _surface: vec4<f32>) -> VertexOutput {
    return plain;
}

fn grass_sun(_point: vec3<f32>, _slope: vec3<f32>) -> f32 {
    return 1.0;
}
