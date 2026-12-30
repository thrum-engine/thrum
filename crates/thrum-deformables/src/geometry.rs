//! Arithmetic shared by the rest net, moving cloth and limb contacts.

use thrum_core::profile::Number;
use thrum_sim3d::Vector3;

#[inline]
pub(super) fn length(of: Vector3) -> Number {
    of.dot(of).sqrt()
}

/// `of` with a length of one, or zero.
pub(super) fn unit(of: Vector3) -> Vector3 {
    let long = length(of);
    if long > Number::literal(1e-12) {
        of / long
    } else {
        Vector3::ZERO
    }
}

/// Add the product of `left` and the row `right` to a matrix kept by columns.
pub(super) fn add_outer(to: &mut [Vector3; 3], left: Vector3, right: Vector3) {
    to[0] = to[0] + left * right.x;
    to[1] = to[1] + left * right.y;
    to[2] = to[2] + left * right.z;
}
