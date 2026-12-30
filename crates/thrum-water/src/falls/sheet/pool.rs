//! Spray launched where the incoming flow actually reaches the pool.

use super::{
    contact, film,
    section::{Vertex, section_vertex},
};
use crate::falls::segment::{COLUMNS, Segment};
const SPLASHES_PER_COLUMN: usize = 8;
pub(super) const SPLASHES_PER_SEGMENT: usize = COLUMNS * SPLASHES_PER_COLUMN;

// Store one pool contact per release site. The translucent draw expands
// its corners on the GPU. The depth-writing sheet never sees the spray.
pub(super) fn record(
    contacts: &mut Vec<Vertex>,
    mut foot: [Vertex; COLUMNS + 1],
    segment: &Segment,
) {
    // The last vertex of a wet film sits a little above the stone.
    // Use the physical contact, including the final part of the flight
    // available to adjust the landing for a wave in the pool.
    let mut reached = [true; COLUMNS + 1];
    for (i, v) in foot.iter_mut().enumerate() {
        v.across_fraction[1] = 0.0;
        if let Some(path) = segment.bends.as_ref().and_then(|b| b[i].as_ref()) {
            let Some(end) = path.landing() else {
                reached[i] = false;
                continue;
            };
            v.world_time = end.place.extend(end.time).to_array();
            v.velocity_along[..3].copy_from_slice(&end.velocity.to_array());
            if let Some(leg) = path.flights.iter().find(|f| f.end.distance >= end.distance) {
                v.across_fraction[1] = end.time - leg.start.time;
            }
        }
        v.world_time[1] = v.edge_receiver[1];
    }
    sources(contacts, &foot, &reached, segment.data.id);
}

#[expect(
    clippy::cast_precision_loss,
    reason = "the release key and site counts fit 16 bits"
)]
fn sources(
    contacts: &mut Vec<Vertex>,
    foot: &[Vertex; COLUMNS + 1],
    reached: &[bool; COLUMNS + 1],
    segment: u64,
) {
    // One release clock per strip and subcolumn, invariant under
    // resampling its path and splitting around moving wet boundaries.
    let key = (segment ^ (segment >> 32)) & 0xFFFF;
    let width = (foot[0].velocity_along[3] - foot[COLUMNS].velocity_along[3]).abs();
    for i in 0..COLUMNS {
        let (a, b) = (foot[i], foot[i + 1]);
        let split = contact::split(a, b);
        for lane in 0..SPLASHES_PER_COLUMN {
            // Interleave the three dense releases with the fine spray.
            // Sequential lane order would put all the dense ones on
            // the left-hand landing when a stone splits the stream.
            let slot = 5 * lane % SPLASHES_PER_COLUMN;
            let f = (slot as f32 + 0.5) / SPLASHES_PER_COLUMN as f32;
            let side = usize::from(f >= 0.5);
            if !reached[i + side] {
                continue;
            }
            let mut v = if !reached[i + 1 - side] {
                foot[i + side]
            } else if let Some([left, right]) = split {
                if side == 0 {
                    section_vertex([a, a, left], 0.5 + f)
                } else {
                    section_vertex([right, b, b], f - 0.5)
                }
            } else {
                section_vertex([a, b, b], 0.5 * f)
            };
            v.discharge[0] = key as f32;
            v.discharge[1] = width / SPLASHES_PER_SEGMENT as f32;
            v.discharge[2] = (lane * COLUMNS + i) as f32;
            v.across_fraction[3] = film::POOL;
            v.edge_receiver[3] = 0.;
            contacts.push(v);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bytemuck::Zeroable;

    #[test]
    #[expect(clippy::cast_precision_loss, reason = "a dozen columns")]
    fn split_sends_dense_and_fine_spray_to_both_landings_and_none_into_the_gap() {
        let foot = std::array::from_fn(|i| {
            let bank = if i < COLUMNS / 2 { -1.0 } else { 1.0 };
            Vertex {
                world_time: [i as f32, 0.0, bank * 4.0, 0.65],
                velocity_along: [0.0, -6.0, 1.0, i as f32],
                discharge: [0.0, 0.0, 0.0, 0.02],
                across_fraction: [1.0, 0.0, 0.0, 1.0],
                edge_receiver: [0.0, 0.0, 2.0, 1.0],
            }
        });
        let mut contacts = Vec::new();
        let mut reached = [true; COLUMNS + 1];
        sources(&mut contacts, &foot, &reached, 47);
        assert_eq!(contacts.len(), SPLASHES_PER_SEGMENT);
        let cut = COLUMNS / 2 - 1;
        let part = &contacts[cut * SPLASHES_PER_COLUMN..(cut + 1) * SPLASHES_PER_COLUMN];
        for side in [-1.0, 1.0] {
            let reaches = |p: &Vertex| p.world_time[2] * side > 3.9;
            assert_eq!(
                part.iter().copied().filter(reaches).count(),
                SPLASHES_PER_COLUMN / 2
            );
            assert!(part[1..4].iter().any(reaches));
            assert!(part[4..].iter().any(reaches));
        }

        // Trapping one interior column on the rock removes its two
        // half shares. Neither neighbour can spray on its behalf.
        reached[cut] = false;
        contacts.clear();
        sources(&mut contacts, &foot, &reached, 47);
        assert_eq!(contacts.len(), SPLASHES_PER_SEGMENT - SPLASHES_PER_COLUMN);
        assert!(
            contacts
                .iter()
                .all(|v| (v.velocity_along[3] - cut as f32).abs() >= 0.5)
        );

        let mut wet = Vertex::zeroed();
        wet.across_fraction[3] = -1.0;
        let mut strike = wet;
        strike.discharge = [0.1, 0.02, 1.0, 2.0];
        contacts.insert(2, wet);
        contacts.push(strike);
        assert_eq!(film::partition(&mut contacts), (1, 2));
        assert!(contacts[0].discharge[3] > 1.0);
        assert!(contacts[1].across_fraction[3] > -1.5);
        assert!(contacts[2..].iter().all(|v| v.across_fraction[3] < -1.5));
    }
}
