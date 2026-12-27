// Single-dispatch separable 7x7 depth-aware bilateral blur in workgroup shared memory.
// Kernel weights [1, 2, 3, 4, 3, 2, 1] / 16 (convolved 4-box x 4-box) give exact 0.25 weight
// to every residue mod 4 in X and Y, annihilating 100% of the 4x4 pan-diagonal Bayer pattern
// while strictly stopping across sky/geometry and depth discontinuities.

struct ViewRecord {
    view_proj: mat4x4<f32>,
    previous_view_proj: mat4x4<f32>,
    camera_xyz_time: vec4<f32>,
    pre_exposure_inv_exposure_jitter: vec4<f32>,
    unjittered_view_proj: mat4x4<f32>,
    mip_bias: f32,
    jitter_phase: u32,
    hand: f32,
    padding: u32,
}

struct ViewAuxRecord {
    inverse_view_proj: mat4x4<f32>,
    viewport_inv_viewport: vec4<f32>,
    near_far: vec4<f32>,
    time: vec4<f32>,
    flags: vec4<u32>,
    subrectangle: vec4<f32>,
}

@group(0) @binding(0) var<uniform> view: ViewRecord;
@group(0) @binding(1) var<uniform> view_aux: ViewAuxRecord;
@group(2) @binding(0) var shaft_in: texture_2d<f32>;
@group(2) @binding(1) var shaft_out: texture_storage_2d<rgba16float, write>;

var<workgroup> tile_in: array<vec4<f32>, 196>;
var<workgroup> tile_h: array<vec4<f32>, 112>;

fn bilateral_depth_weight(d0: f32, d1: f32) -> f32 {
    let sky0 = d0 > 400.0;
    let sky1 = d1 > 400.0;
    if sky0 != sky1 { return 0.0; }
    if sky0 { return 1.0; }
    let rel = abs(d0 - d1) / max(min(d0, d1), 1.0);
    return 1.0 - smoothstep(0.08, 0.24, rel);
}

@compute @workgroup_size(8, 8)
fn fog_shafts_blur(
    @builtin(global_invocation_id) gid: vec3<u32>,
    @builtin(local_invocation_id) lid: vec3<u32>,
    @builtin(local_invocation_index) local_idx: u32,
    @builtin(workgroup_id) wg_id: vec3<u32>,
) {
    let full_dim = max(vec2<u32>(view_aux.viewport_inv_viewport.xy), vec2(1u));
    let half_dim = min((full_dim + vec2(1u)) >> vec2(1u), textureDimensions(shaft_out));
    let max_hp = vec2<i32>(half_dim) - vec2<i32>(1, 1);
    let wg_origin = vec2<i32>(wg_id.xy) * 8 - vec2<i32>(3, 3);

    // Stage 1: cooperatively load 14x14 tile (8x8 block + 3-texel apron on each side).
    for (var idx = local_idx; idx < 196u; idx += 64u) {
        let lx = i32(idx % 14u);
        let ly = i32(idx / 14u);
        let p = clamp(wg_origin + vec2<i32>(lx, ly), vec2<i32>(0, 0), max_hp);
        tile_in[idx] = textureLoad(shaft_in, p, 0);
    }
    workgroupBarrier();

    // Stage 2: 7-tap horizontal depth-aware tent7 blur into 14x8 intermediate tile.
    let weights = array<f32, 7>(1.0, 2.0, 3.0, 4.0, 3.0, 2.0, 1.0);
    for (var idx = local_idx; idx < 112u; idx += 64u) {
        let hx = i32(idx & 7u);
        let hy = i32(idx >> 3u);
        let row = hy * 14 + hx + 3;
        let center = tile_in[u32(row)];
        let cd = center.a;
        var sum = center.rgb * 4.0;
        var wsum = 4.0;
        for (var d = -3; d <= 3; d++) {
            if d == 0 { continue; }
            let s = tile_in[u32(row + d)];
            let w = weights[d + 3] * bilateral_depth_weight(cd, s.a);
            sum += s.rgb * w;
            wsum += w;
        }
        tile_h[idx] = vec4(sum / wsum, cd);
    }
    workgroupBarrier();

    // Stage 3: 7-tap vertical depth-aware tent7 blur into final half-res shaft buffer.
    let out_hp = vec2<i32>(gid.xy);
    if (out_hp.x < i32(half_dim.x)) && (out_hp.y < i32(half_dim.y)) {
        let lx = i32(lid.x);
        let ly = i32(lid.y);
        let center = tile_h[u32((ly + 3) * 8 + lx)];
        let cd = center.a;
        var sum = center.rgb * 4.0;
        var wsum = 4.0;
        for (var d = -3; d <= 3; d++) {
            if d == 0 { continue; }
            let s = tile_h[u32((ly + 3 + d) * 8 + lx)];
            let w = weights[d + 3] * bilateral_depth_weight(cd, s.a);
            sum += s.rgb * w;
            wsum += w;
        }
        textureStore(shaft_out, out_hp, vec4(sum / wsum, cd));
    }
}
