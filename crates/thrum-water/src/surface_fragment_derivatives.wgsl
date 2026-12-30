    let use_projected_footprint = PROJECTED_WATER_FOOTPRINT && project_footprint;
    let footprint = water_footprint(input, use_projected_footprint);
    let dx = footprint.dx;
    let dy = footprint.dy;
    let sheet_area = footprint.area;
    var wake_lap = 0.;
    // The projected footprint needs the centre and two neighbours,
    // in that order. Only the centre supplies the Laplacian.
    var samples: array<vec4f, 3>;
    for (var i = 0u; i < select(1u, 3u, use_projected_footprint); i++) {
        var rest = input.rest;
        if i != 0u { rest += select(dx, dy, i == 2u); }
        var lap = 0.;
        samples[i] = wake_surface(rest, &lap);
        if i == 0u { wake_lap = lap; }
    }
    let wake = samples[0];
    let wake_slope = wake.yz;
    var wake_dx: vec2<f32>;
    var wake_dy: vec2<f32>;
    if use_projected_footprint {
        wake_dx = samples[1].yz - wake_slope;
        wake_dy = samples[2].yz - wake_slope;
    } else {
        wake_dx = dpdx(wake_slope);
        wake_dy = dpdy(wake_slope);
    }
