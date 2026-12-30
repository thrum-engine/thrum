//! Two preparations compared as values, so the same bed and canopy can be shown to give the
//! same tree.

/// Floats compared bit for bit: negative zero differs from zero, as their bytes do.
pub(super) fn same_floats(a: &[f64], b: &[f64]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.to_bits() == y.to_bits())
}

pub(super) fn same_pairs(a: &[(f64, f64)], b: &[(f64, f64)]) -> bool {
    a.len() == b.len()
        && a.iter()
            .zip(b)
            .all(|(x, y)| same_floats(&[x.0, x.1], &[y.0, y.1]))
}

#[cfg(test)]
mod tests {
    use crate::{Canopy, Ground, Profile, Tree};

    #[test]
    fn negative_zero_differs_from_zero_as_its_bytes_do() {
        let heights = vec![0.2, 0.1, 0.3, 0.0, -0.1, 0.2, 0.3, 0.2, 0.4];
        let ground = Ground::new([0.0, 0.0], 0.5, [3, 3], heights).expect("valid grid");
        let tree = Tree::prepare(&ground, &Canopy::open(), &Profile::default()).expect("tree");
        let mut flipped = tree.clone();
        assert_eq!(flipped, tree);
        let zero = flipped
            .ground
            .heights
            .iter()
            .position(|h| h.to_bits() == 0.0_f64.to_bits())
            .expect("a zero height");
        flipped.ground.heights[zero] = -0.0;
        assert_ne!(flipped, tree, "negative zero in the ground differs");
    }
}
