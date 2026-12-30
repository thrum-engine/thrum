//! Picture geometry and colour packing shared by the device writer and CPU checks.
use crate::frame::draw3d::Joint;
use glam::Vec3;
pub(in crate::game) fn half(value: f32) -> u32 {
    let value = value.clamp(0.0, 65_504.0);
    if value < 6.2e-5 {
        return 0;
    }
    // A half float has ten bits of fraction for 23, and its exponent starts 112 later.
    ((value.to_bits() + 0x0fff) >> 13)
        .saturating_sub(112 << 10)
        .min(0x7bff)
}

/// Two ways square to `normal`, as `drawn3d/quads.wgsl` finds them again.
pub(in crate::game) fn across(normal: Vec3) -> [Vec3; 2] {
    let (one, two) = normal.any_orthonormal_pair();
    [one, two]
}

/// How a straight piece of a line ends.
#[derive(Clone, Copy, Debug)]
pub(in crate::game) struct End {
    /// The way to one edge.
    pub(in crate::game) side: Vec3,
    /// How much wider it is there, so that a slanted end leaves the line as wide all along.
    pub(in crate::game) wider: f32,
}

/// The two ends of each straight piece. Where the line bends, the two pieces that meet share a slanted
/// edge. Where it turns back, that edge would lie along them, so each ends square.
pub(in crate::game) fn edges(joints: &[Joint], eye: Vec3) -> Vec<[End; 2]> {
    /// How much of a piece's own way a slanted edge keeps at least: the cosine of half the turn.
    const SLANT: f32 = 0.6;
    let place = |index: usize| Vec3::from_array(joints[index].at);
    let ways: Vec<Vec3> = (1..joints.len())
        .map(|index| (place(index) - place(index - 1)).normalize_or_zero())
        .collect();
    let mut last = Vec3::ZERO;
    let mut end = |joint: usize, own: Vec3, next: Option<&Vec3>| {
        let slanted = next.map_or(own, |next| (own + *next).normalize_or_zero());
        let along = if own == Vec3::ZERO || slanted.dot(own) >= SLANT {
            slanted
        } else {
            own
        };
        let away = joints[joint].up;
        let away = away.map_or(eye - place(joint), Vec3::from_array);
        let mut side = along.cross(away).normalize_or_zero();
        if side == Vec3::ZERO {
            // It runs straight at the eye, where any side is as good, and the last is no jump.
            side = if last == Vec3::ZERO {
                across(along)[0]
            } else {
                last
            };
        }
        last = side;
        let wider = along.dot(own).max(SLANT).recip();
        End { side, wider }
    };
    let pieces = ways.iter().enumerate().map(|(index, &own)| {
        let before = index.checked_sub(1).map(|before| &ways[before]);
        [
            end(index, own, before),
            end(index + 1, own, ways.get(index + 1)),
        ]
    });
    pieces.collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_half_float_is_within_a_thousandth() {
        let read = |bits: u32| {
            let (exponent, part) = (bits >> 10, bits & 0x3ff);
            f32::from(u16::try_from(1024 + part).unwrap())
                * 2.0_f32.powi(i32::try_from(exponent).unwrap() - 25)
        };
        for value in [1e-3, 0.1, 0.5, 0.999_9, 1.0, 3.7, 1234.0, 65_504.0] {
            let got = read(half(value));
            assert!((got / value - 1.0).abs() < 1e-3, "{value} became {got}");
        }
        assert_eq!([half(0.0), half(-3.0), half(1e-9)], [0; 3]);
        assert_eq!(half(1e9), half(65_504.0));
    }

    #[test]
    fn pieces_of_a_line_share_their_edge_and_keep_their_width_round_a_bend() {
        let joint = |at| Joint {
            at,
            up: None,
            fade: 1.0,
        };
        let joints = [[0.0; 3], [1.0, 0.0, 0.0], [1.0, 1.0, 0.0]].map(joint);
        let edges = edges(&joints, Vec3::new(1.0, 0.0, 50.0));
        let [End { side, wider }, next] = [edges[0][1], edges[1][0]];
        assert_eq!((side, wider), (next.side, next.wider), "one edge");
        // Halfway round a right angle, a line is wider by the root of two.
        assert!((wider - 2.0_f32.sqrt()).abs() < 1e-3, "{wider}");
        assert!(
            side.dot(Vec3::new(1.0, -1.0, 0.0).normalize()).abs() > 0.999,
            "{side}"
        );
        assert!(side.dot(edges[0][0].side) > 0.0 && side.dot(edges[1][1].side) > 0.0);
    }

    #[test]
    fn a_flat_trail_that_turns_back_ends_square_on_the_ground_it_lies_on() {
        let up = Vec3::new(0.0, 1.0, 0.1).normalize();
        // There and back along the same slight bend, by a last step of a hair, on ground that leans.
        let there = [[-1.0, 0.1], [-0.3, 0.05], [0.4, -0.02], [0.4002, -0.0201]];
        let back = [[0.35, -0.012], [-0.4, 0.055], [-1.0, 0.09]];
        let joints = there.iter().chain(&back).map(|&[x, z]| Joint {
            at: [x, -z * up.z / up.y, z],
            up: Some(up.to_array()),
            fade: 1.0,
        });
        let joints: Vec<_> = joints.collect();
        let width = 0.8;
        for (piece, ends) in joints.windows(2).zip(edges(&joints, Vec3::Y)) {
            let run = Vec3::from_array(piece[1].at) - Vec3::from_array(piece[0].at);
            for End { side, wider } in ends {
                let across = side.cross(run.normalize());
                assert!(
                    (across.length() * width * wider - width).abs() < 1e-3,
                    "{run} has {side}, {wider}"
                );
                assert!(
                    across.normalize().dot(up).abs() > 0.9999,
                    "{side} leaves the ground"
                );
            }
        }
        let turn = edges(&joints, Vec3::Y);
        let [there, back] = [turn[3][0], turn[3][1]];
        assert!(
            there.wider < 1.001 && back.wider < 1.1,
            "{there:?}, {back:?}"
        );
    }
}
