    // The same impulse that bends the normal must also move the
    // waterline. Use the submitted wake for motion across skipped frames.
    let wake = wake_at(vertex.xy, 0.0).x;
    var old_wake = 0.0;
    if track_history && water.level_dt_reset.z == 0.0 {
        old_wake = accepted_wake_height(vertex.xy);
    }
    let world = vec3(vertex.x, levels.x + rain.x + wake, vertex.y);
    let old_rain = rain.x - rain.y * water.level_dt_reset.y;
    let old_world = vec3(vertex.x, levels.y + old_rain + old_wake, vertex.y);
    let current = view.unjittered_view_proj * vec4(world, 1.0);
    let previous = view.previous_view_proj * vec4(old_world, 1.0);
