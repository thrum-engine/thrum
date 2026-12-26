// A thing that wears a game's surface shader, after that file, the scene's material table and live.wgsl.
// SHADED_CASTS, SHADED_MOVES, SHADED_GOES_ON and SHADED_MODEL precede this text, with `shaded_offset`,
// `shaded_ready`, which gives the file its clocks and values, and `shaded_on`, which tells it the pixel.
struct ShadedFrame {
    // This picture's clocks and those of the picture before it, each this screen's and the scene's.
    clocks: vec4<f32>,
    // Where the camera is, and what a glow of 1 is worth in the material table.
    eye_glow: vec4<f32>,
}
@group(3) @binding(6) var<uniform> shaded_frame: ShadedFrame;

struct ShadedVertex {
    @builtin(position) @invariant position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    // Its row of the material table, its row of values, and whether it stands mirrored.
    @location(1) @interpolate(flat) rows: vec3<u32>,
    @location(2) normal: vec3<f32>,
    @location(3) world: vec3<f32>,
    @location(4) clip_delta: vec4<f32>,
    @location(5) @interpolate(flat) history_valid: u32,
    @location(6) current_clip: vec4<f32>,
    // Where it is in its own axes, in metres, and in its mesh.
    @location(7) place: vec3<f32>,
    @location(8) mesh_place: vec3<f32>,
    @location(9) mesh_normal: vec3<f32>,
}

struct ShadedKept {
    @location(0) made: vec4<u32>,
    @location(1) motion: vec2<f32>,
}

// Metres that one step of the mesh is along each of its axes.
fn shaded_scale(by: LiveMatrix) -> vec3<f32> {
    return max(sqrt(by.x.xyz * by.x.xyz + by.y.xyz * by.y.xyz + by.z.xyz * by.z.xyz), vec3(1e-6));
}

struct ShadedPoint { place: vec3<f32>, normal: vec3<f32>, }

// The corner of a thing whose own corner is at `at` in its mesh, as the file moves it.
fn shaded_moved(by: LiveMatrix, scale: vec3<f32>, at: vec3<f32>, normal: vec3<f32>, uv: vec2<f32>) -> ShadedPoint {
    let place = at * scale;
    let facing = normalize(normal / scale);
    let offset = shaded_offset(PointSample(place, facing, uv, live_point(by, at)));
    if !SHADED_MOVES { return ShadedPoint(place, facing); }
    // The way it faces turns with the points beside it.
    let step = 0.01;
    let side = normalize(select(cross(facing, vec3(0.0, 1.0, 0.0)), cross(facing, vec3(1.0, 0.0, 0.0)),
        abs(facing.y) > 0.7));
    let up = cross(side, facing);
    let there = place + side * step;
    let above = place + up * step;
    let along = side * step + shaded_offset(PointSample(there, facing, uv, live_point(by, there / scale))) - offset;
    let over = up * step + shaded_offset(PointSample(above, facing, uv, live_point(by, above / scale))) - offset;
    let turned = cross(over, along);
    let size = dot(turned, turned);
    return ShadedPoint(place + offset, select(facing, turned * inverseSqrt(max(size, 1e-30)), size > 1e-16));
}

fn shaded_vertex(row: u32, at: vec3<f32>, before: vec3<f32>, normal: vec3<f32>, uv: vec2<f32>) -> ShadedVertex {
    let options = live_options(row);
    let values = options.x >> 16u;
    let by = live_matrix(row);
    let scale = shaded_scale(by);
    let facing = options.y >> 1u;
    var output: ShadedVertex;
    shaded_ready(values, false);
    let moved = shaded_moved(by, scale, at, normal, uv);
    output.uv = uv;
    output.rows = vec3(options.x & 0xffffu, values, select(0u, 1u, dot(cross(by.x.xyz, by.y.xyz), by.z.xyz) < 0.0));
    output.normal = live_normal(live_matrix(select(row, facing, facing != 0u)), moved.normal * scale);
    output.world = live_point(by, moved.place / scale);
    output.place = at * scale;
    output.mesh_place = at;
    output.mesh_normal = normal;
    if SHADED_CASTS {
        output.position = shaded_seen_from * vec4(output.world, 1.0);
        return output;
    }
    output.position = view.view_proj * vec4(output.world, 1.0);
    output.current_clip = view.unjittered_view_proj * vec4(output.world, 1.0);
    output.history_valid = options.y & 1u;
    var old_world = output.world;
    if output.history_valid != 0u {
        let old_by = live_matrix(row + 3u);
        var old_at = before;
        if SHADED_MOVES {
            shaded_ready(values, true);
            let old_scale = shaded_scale(old_by);
            let sample = PointSample(before * old_scale, normalize(normal / old_scale), uv, live_point(old_by, before));
            old_at += shaded_offset(sample) / old_scale;
        }
        old_world = live_point(old_by, old_at);
    }
    output.clip_delta = view.previous_view_proj * vec4(old_world, 1.0) - output.current_clip;
    return output;
}

@vertex fn shaded_mesh(@location(0) position: vec3<f32>, @location(1) normal_oct: vec2<f32>,
                       @location(2) uv: vec2<f32>, @location(7) row: u32) -> ShadedVertex {
    var normal = vec3(normal_oct, 1.0 - abs(normal_oct.x) - abs(normal_oct.y));
    let under = max(-normal.z, 0.0);
    normal = vec3(normal.xy + select(vec2(under), vec2(-under), normal.xy >= vec2(0.0)), normal.z);
    return shaded_vertex(row, position, position, normalize(normal), uv);
}

// The rest of a pose moves with the bones, after the file moved the point of the skin at rest.
@vertex fn shaded_skin(input: LiveSkin, @location(7) row: u32) -> ShadedVertex {
    let options = live_options(row);
    let by = live_pose(options.z, input.joint, input.weight);
    let position = live_point(by, input.position);
    var before = position;
    if (options.y & 1u) != 0u {
        before = live_point(live_pose(options.w, input.joint, input.weight), input.position);
    }
    var output = shaded_vertex(row, position, before, live_normal(by, input.normal), input.uv);
    // What is drawn on somebody stays on them as they move.
    output.place = input.position * shaded_scale(live_matrix(row));
    return output;
}

struct ShadedMade { surface: Surface, facing: vec3<f32>, open: f32, }

fn shaded_plain(input: ShadedVertex) -> VertexOutput {
    return VertexOutput(input.position, input.uv, input.rows.x, input.normal, input.world, input.clip_delta,
        input.history_valid, input.current_clip, vec2(0.0));
}

// What the file makes of a point. A corner that only casts asks it too, for the holes.
fn shaded_made(input: ShadedVertex, front_facing: bool) -> ShadedMade {
    let own = shaded_own(input);
    let front = front_facing != (input.rows.z != 0u);
    let side = select(-1.0, 1.0, front);
    let facing = normalize(input.normal) * side;
    let glow = own.material.emissive_cutoff.rgb / shaded_frame.eye_glow.w;
    let given = Surface(own.material.base.rgb, own.normal * side, own.material.surface.y,
        own.material.surface.z, glow, true);
    shaded_ready(input.rows.y, false);
    shaded_on(input.position.xy);
    let made = shade_surface(SurfaceSample(given, input.place, facing, input.uv, input.world,
        normalize(shaded_frame.eye_glow.xyz - input.world), front));
    return ShadedMade(made, facing, own.material.surface.x);
}

fn shaded_octahedral(direction: vec3<f32>) -> vec2<f32> {
    let size = abs(direction.x) + abs(direction.y) + abs(direction.z);
    // A direction of no length, or of none that is a number, faces up.
    if !(size > 1e-20) || size > 1e30 { return vec2(0.0, 1.0); }
    let flat = direction / size;
    let folded = (1.0 - abs(flat.yx)) * select(vec2(-1.0), vec2(1.0), flat.xy >= vec2(0.0));
    return select(folded, flat.xy, flat.z >= 0.0);
}

// Three lights of one exponent, as the format of that name has them.
fn shaded_glow(light: vec3<f32>) -> u32 {
    // `max` first: whatever is no number is dark.
    let held = min(max(light, vec3(0.0)), vec3(65408.0));
    let most = max(held.x, max(held.y, held.z));
    var exponent = max(-16, i32(floor(log2(max(most, 1e-9))))) + 16;
    var step = exp2(f32(exponent - 24));
    if u32(floor(most / step + 0.5)) == 512u { exponent += 1; step *= 2.0; }
    let parts = vec3<u32>(min(floor(held / step + 0.5), vec3(511.0)));
    return parts.x | (parts.y << 9u) | (parts.z << 18u) | (u32(exponent) << 27u);
}

@fragment fn shaded_kept(input: ShadedVertex, @builtin(front_facing) front_facing: bool) -> ShadedKept {
    let made = shaded_made(input, front_facing);
    let surface = made.surface;
    if !surface.there { discard; }
    let colour = sqrt(clamp(surface.color, vec3(0.0), vec3(1.0)));
    let facing = vec2<u32>(round(shaded_octahedral(made.facing) * 511.0 + 511.0));
    let parts = vec2<u32>(round(clamp(vec2(surface.metal, made.open), vec2(0.0), vec2(1.0)) * 31.0));
    var kept: ShadedKept;
    kept.made = vec4(
        pack4x8unorm(vec4(colour, clamp(surface.roughness, 0.04, 1.0))),
        pack2x16snorm(shaded_octahedral(surface.normal)),
        shaded_glow(surface.glow),
        facing.x | (facing.y << 10u) | (parts.x << 20u) | (parts.y << 25u)
            | select(0u, 0x40000000u, SHADED_MODEL) | select(0u, 0x80000000u, SHADED_GOES_ON));
    let current = input.current_clip;
    let delta = input.clip_delta;
    let previous_w = current.w + delta.w;
    kept.motion = vec2(65504.0);
    if input.history_valid != 0u && current.w > 0.0 && previous_w > 0.0 {
        let difference = (delta.xy * current.w - current.xy * delta.w) / (current.w * previous_w);
        kept.motion = clamp(difference * vec2(0.5, -0.5) * view_aux.viewport_inv_viewport.xy,
            vec2(-65504.0), vec2(65504.0));
    }
    return kept;
}

// The holes alone, for a shadow and for whoever asks what is at a pixel.
@fragment fn shaded_holes(input: ShadedVertex, @builtin(front_facing) front_facing: bool) {
    if !shaded_made(input, front_facing).surface.there { discard; }
}
