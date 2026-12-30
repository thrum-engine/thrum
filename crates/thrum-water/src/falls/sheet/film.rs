use super::super::runoff::Runoff;
use super::section::Vertex;

// The last component of the support distinguishes rock (-1), free
// flights (nonnegative), and pool impacts in the shared instance layout.
pub(super) const POOL: f32 = -2.0;

pub(super) fn strike(v: &Vertex) -> bool {
    let [_, depth, _, incoming] = v.discharge;
    incoming > 0.82 && depth > 0.0004
}

// Draw rock strikes with their returning spray, then the remaining
// wet footprints and lastly the pool. Return the two exclusive ends.
pub(super) fn partition(film: &mut [Vertex]) -> (u32, u32) {
    let (mut strikes, mut stone) = (0, 0);
    for i in 0..film.len() {
        if film[i].across_fraction[3] < -1.5 {
            continue;
        }

        film.swap(i, stone);
        if strike(&film[stone]) {
            film.swap(stone, strikes);
            strikes += 1;
        }
        stone += 1;
    }
    let count = |n: usize| n.try_into().expect("bounded film contacts");
    (count(strikes), count(stone))
}

// Deposit onto the surface at the same contacts that wet the rock.
// Several small solver steps can visit one footprint. Keep the first
// and every incoming strike, and avoid stacking a standing pool.
pub(super) fn record(buffer: &mut Vec<Vertex>, lip: Vertex, width: f32, path: &Runoff) {
    let flux = lip.discharge[0] * lip.discharge[3];
    let mut last = -1.0;
    let mut strike = path.spray.time;
    let mut jet = 0.0;
    for (p, normal, incoming) in path.contacts() {
        let speed = p.velocity.length();
        if incoming > 0.7 {
            strike = p.time;
            jet = incoming;
        } else if p.distance - last < 0.055 {
            continue;
        }
        last = p.distance;
        let depth = flux / speed.max(0.20);
        let head = jet * jet / 19.62;
        let age = p.time - strike;
        let radius =
            (width * 0.61 + (0.17 * head).min(0.21) + 0.46 * speed * age).clamp(0.08, 0.34);
        let film = depth * width / (2.0 * radius);
        let air = jet * (-4.2 * age).exp();
        buffer.push(Vertex {
            world_time: p.place.extend(p.time).to_array(),
            velocity_along: p.velocity.extend(lip.velocity_along[3]).to_array(),
            discharge: [radius, film, air, incoming],
            across_fraction: normal.extend(-1.0).to_array(),
            edge_receiver: [0.0; 4],
        });
    }
}
