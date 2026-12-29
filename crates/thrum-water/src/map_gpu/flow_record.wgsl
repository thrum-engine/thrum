struct MapRecord {
    origin_spacing_margin: vec4<f32>,
    size_count_sea: vec4<u32>,
    swash: vec4<f32>,
    bodies: array<BodyRecord, BODY_LIMIT>,
    lake_mask: vec4u,
    lake_stages: array<vec4f, 16>,
    flow_layers: array<vec4<u32>, BODY_LIMIT>,
}
