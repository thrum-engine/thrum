fn spray_seconds() -> f32 { return 0.; }
// Each uniform describes one admitted impact. Generate the same rim lanes
// directly, without allocating a rolling bank of spray particles.
struct DirectContact {
    parcel: SprayParcel,
    travel: vec4f,
}
struct ImpactGroup {
    clock_wind: vec4f,
    contacts: array<DirectContact, IMPACT_LIMIT>,
}
@group(3) @binding(9) var<uniform> impact_group: ImpactGroup;
fn spray_parameters() -> vec4f { return impact_group.clock_wind; }

@vertex fn spray_vertex(@builtin(vertex_index) vertex: u32, @builtin(instance_index) instance: u32) -> SprayVertex {
    let blank = SprayVertex(vec4(2.0, 2.0, 0.0, 1.0), vec2(0.0), 0.0, vec3(0.0), 0.0);
    let strike = impact_group.contacts[instance / FAN_COUNT];
    let contact = strike.parcel;
    let load = contact.drift_cover_seed;
    let launch = impact_launch(max(0.02, load.x), load.y, load.z);
    let age = contact.origin_time.w;
    let life = select(1.08, 2., load.w < 0.);
    if age < 0.0 || age >= life || launch.z <= 0.01 {return blank;}
    let radius = select(launch.x, load.w, load.w < 0.);
    let burst = SprayParcel(contact.origin_time, vec4f(radius, launch.yz, 192. + max(0.,load.w)));
    return impact_vertex(burst, strike.travel, instance, vertex, age, life, blank);
}
