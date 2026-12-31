fn overlay_direction(face: u32, uv: vec2<f32>) -> vec3<f32> {
    let q = 2.0 * uv - 1.0;
    var dir: vec3<f32>;
    switch face {
        case 0u: { dir = vec3(1.0, -q.y, -q.x); }
        case 1u: { dir = vec3(-1.0, -q.y, q.x); }
        case 2u: { dir = vec3(q.x, 1.0, q.y); }
        case 3u: { dir = vec3(q.x, -1.0, -q.y); }
        case 4u: { dir = vec3(q.x, -q.y, 1.0); }
        default: { dir = vec3(-q.x, -q.y, -1.0); }
    }
    return normalize(dir);
}
