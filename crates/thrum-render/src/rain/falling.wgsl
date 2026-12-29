struct Lamp { at_reach: vec4<f32>, light_outer: vec4<f32>, toward_inner: vec4<f32> }
struct Falling {
    goes: vec4<f32>,
    snow_goes: vec4<f32>,
    boxes: array<vec4<f32>, 3>,
    snow_boxes: array<vec4<f32>, 3>,
    laps: vec4<u32>,
    snow_laps: vec4<u32>,
    air: vec4<f32>,
    medium: vec4<f32>,
    wind_meta: vec4<f32>,
    bolt: vec4<f32>,
    bolt_meta: vec4<u32>,
    lamps: array<Lamp, 8>,
}
