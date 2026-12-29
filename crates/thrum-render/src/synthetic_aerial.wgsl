@group(1) @binding(4) var aerial_scatter: texture_2d_array<f32>;
@group(1) @binding(5) var aerial_transmittance: texture_2d_array<f32>;
@group(1) @binding(6) var aerial_sampler: sampler;
@group(1) @binding(7) var<uniform> aerial_frame: Atmosphere;

fn aerial_observer() -> Atmosphere { return aerial_frame; }
