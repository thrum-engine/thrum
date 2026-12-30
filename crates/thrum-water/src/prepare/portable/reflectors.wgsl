// Both ray directions use the same production body and scenery lookup.
struct View { view_proj: mat4x4f, camera_xyz_time: vec4f }
struct ViewAux { viewport_inv_viewport: vec4f }
var<private> view: View;
var<private> view_aux: ViewAux;
fn environment_storage_scale() -> f32 { return 1.0; }

@fragment fn probe(@builtin(position) pixel: vec4f) -> @location(0) vec4f {
    let mask = optics_mask(vec2u(pixel.xy));
    let ray = normalize(vec3(pixel.xy, 1.0));
    let hits = trace_sources(view.camera_xyz_time.xyz, ray, 20.0, mask, pixel.z);
    return vec4(hits.body.distance, hits.body.edge, hits.scenery.distance, hits.scenery.edge);
}
