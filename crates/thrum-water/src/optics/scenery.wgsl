// Without a falling film, the sign of the captured distance already
// classifies the source. Every registered body uses the ordinary trace.
fn registered_source(hit: GatherHit) -> bool {
    return hit.registered;
}

fn trace_source(
    origin: vec3f, ray: vec3f, interval: vec2f, body: OpticsBody, registered: bool, side: f32,
) -> GatherHit {
    return trace(origin, ray, interval, body, registered, vec2(0.0), side);
}
