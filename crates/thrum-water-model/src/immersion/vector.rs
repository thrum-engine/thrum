use std::array::from_fn;

pub(super) type Vector = [f64; 3];

pub(super) fn offset(a: Vector, b: Vector) -> Vector {
    from_fn(|i| a[i] - b[i])
}

pub(super) fn along(a: Vector, b: Vector, factor: f64) -> Vector {
    from_fn(|i| a[i] + b[i] * factor)
}

pub(super) fn cross([x, y, z]: Vector, [u, v, w]: Vector) -> Vector {
    [y * w - z * v, z * u - x * w, x * v - y * u]
}

pub(super) fn dot(a: Vector, b: Vector) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
