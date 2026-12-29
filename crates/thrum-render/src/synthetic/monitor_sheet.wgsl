// Draw to just the requested rectangle, in the top left of each layer.
@group(0) @binding(0) var display: texture_2d<f32>;
@group(0) @binding(1) var before_tone: texture_2d<f32>;
@group(0) @binding(2) var<uniform> exposure: vec4<f32>;

struct Corner {
    @builtin(position) position: vec4<f32>,
    @location(0) @interpolate(flat) mode: u32,
}

@vertex fn vertex(@builtin(vertex_index) index: u32, @builtin(instance_index) mode: u32) -> Corner {
    let xy = vec2<f32>(vec2((index << 1u) & 2u, index & 2u));
    return Corner(vec4(xy * 2.0 - 1.0, 0.0, 1.0), mode);
}

struct Finished {
    @location(0) screen: vec4<f32>,
    @location(1) window: vec4<f32>,
}

fn linear_display(p: vec2<i32>) -> vec3<f32> {
    let c = textureLoad(display, p, 0).rgb;
    return select(pow((c + 0.055) / 1.055, vec3(2.4)), c / 12.92, c <= vec3(0.04045));
}

@fragment fn fragment(in: Corner) -> Finished {
    let side = i32(1u + (in.mode & 1u));
    let extent = vec2<i32>(textureDimensions(display));
    var p = vec2<i32>(in.position.xy) * side;
    if (in.mode & 2u) != 0u { p.x = extent.x - p.x - side; }
    var screen = vec3(0.0);
    var window = vec3(0.0);
    for (var y = 0; y < side; y++) {
        for (var x = 0; x < side; x++) {
            let at = p + vec2(x,y);
            screen += linear_display(at);
            let scene_at = at * vec2<i32>(textureDimensions(before_tone)) / extent;
            window += textureLoad(before_tone, scene_at, 0).rgb;
        }
    }
    let count = f32(side * side);
    return Finished(vec4(screen / count, 1.0), vec4(window / count, exposure.x));
}
