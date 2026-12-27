fn sky_uv(direction: vec3<f32>, sun: vec3<f32>) -> vec2<f32> {
    var azimuth=0.0;
    if dot(direction.xz,direction.xz)>1e-10 {
        // The determinant and dot product share a length factor.
        // atan2 cancels it and wraps the relative angle in one step.
        // Keep the +X meridian used by sky_view_ray at the zenith.
        let axis=select(vec2(1.,0.),sun.xz,dot(sun.xz,sun.xz)>1e-10);
        azimuth=atan2(dot(direction.xz,vec2(-axis.y,axis.x)),dot(direction.xz,axis));
    }
