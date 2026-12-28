        return CascadeMotion(base - residual * renewal.x,
            base - residual * renewal.y, current, renewal.z, renewal.w, current);
    }
    let axis = u32(track.w) - 1u;
    var coordinate = point;
    coordinate[axis] = track.x;
    var drift = vec2(0.0);
    drift[axis] = track.y;
    return CascadeMotion(cascade_departure(coordinate, drift, seconds), point, drift, track.z, 0.0, vec2(0.0));
}
