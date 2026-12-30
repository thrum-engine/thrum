//! The advancing and receding edges of the sheet follow the time of
//! flight at each column. Keep one row per station until the last water
//! from that survey lands. Expand only the strip still in the air.
use super::{
    contact,
    section::{Vertex, section_vertex},
};
use crate::falls::segment::COLUMNS;
use crate::falls::{plunge::residence, release::Ages};
type Delays = [f32; COLUMNS + 1];

pub(super) type Row = [Vertex; COLUMNS + 1];

pub(super) struct Curtain {
    pub id: u64,
    pub group: usize,
    pub rows: Vec<Row>,
}

fn at(mut a: Vertex, b: Vertex, t: f32) -> Vertex {
    // When cutting below the lip, interpolate air from zero at launch.
    if b.across_fraction[3] > 0.0 && t > 0.0 {
        a.discharge[1] = a.discharge[1].max(0.0);
    }
    section_vertex([a, b, b], 0.5 * t)
}

// The last water to leave breaks into strands. Give the moving
// pressure crests a longer reach than the troughs. Sample the pressure
// once at departure so the same strands lead all the way to the pool.
struct Rim {
    age: f32,
    spread: [f32; COLUMNS + 1],
}

impl Rim {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "flight times in shader seconds"
    )]
    fn new(lip: &Row, now: f64, age: f64, duration: f64) -> Self {
        let age_limit = (0.46 * duration) as f32;
        let birth = (now - age).rem_euclid(thrum_sea_model::LOOP_SECONDS);
        let age = age as f32;
        let scale = (0.032 + age * 0.19).clamp(0.032, 0.21);
        let spread = std::array::from_fn(|i| {
            let along = lip[i].velocity_along[3];
            let pressure = crate::falls::plunge::packet(f64::from(along), birth) as f32;
            (scale * (1.0 - 2.8 * pressure).clamp(0.24, 1.8)).min(age_limit)
        });
        Self { age, spread }
    }

    fn fringe(&self, column: usize, time: f32) -> f32 {
        1.0 - ((time - self.age).abs() / self.spread[column].max(1e-6)).min(1.0)
    }
}

impl Curtain {
    fn cut(&self, column: usize, age: f32) -> Vertex {
        let i = self
            .rows
            .partition_point(|r| r[column].world_time[3] <= age);
        if i == 0 || i == self.rows.len() {
            return self.rows[i.saturating_sub(1)][column];
        }
        let [a, b] = [self.rows[i - 1][column], self.rows[i][column]];
        let t = (age - a.world_time[3]) / (b.world_time[3] - a.world_time[3]);
        at(a, b, t)
    }

    fn neighbour<'a>(&self, others: &'a [Self]) -> Option<&'a Self> {
        others
            .iter()
            .find(|peer| peer.id == self.id && peer.group == self.group)
    }

    fn edge(&self, age: f32, delay: &Delays, same: Option<&Self>, newer: bool) -> Row {
        std::array::from_fn(|i| {
            let age = age - delay[i];
            let v = self.cut(i, age);
            let Some(peer) = same else { return v };
            let w = peer.cut(i, age);
            // Join sheets while the same stream is in free flight. Do
            // not stretch a film between opposite sides of a boulder.
            if v.edge_receiver[3] + w.edge_receiver[3] == 0.0
                && (v.world_time[3] - w.world_time[3]).abs() < 1e-4
            {
                if newer { at(v, w, 0.5) } else { at(w, v, 0.5) }
            } else {
                v
            }
        })
    }

    pub(super) fn draw(
        &self,
        output: &mut Vec<Vertex>,
        now: f64,
        history: &[(Ages, impl AsRef<[Curtain]>)],
        index: usize,
    ) {
        let ages = history[index].0;
        // Spray can remain aloft long after the last of the curtain lands.
        if self.rows.last().is_some_and(|foot| {
            foot.iter()
                .all(|v| f64::from(v.world_time[3]) + crate::falls::plunge::ROLL < ages.youngest)
        }) {
            return;
        }
        // A continuous change in head still has just one leading
        // and one trailing edge, across all of its measurements.
        let mut wet = ages;
        for (span, survey) in history[..index].iter().rev() {
            if self.neighbour(survey.as_ref()).is_none() {
                break;
            }
            wet.youngest = span.youngest;
        }
        for (span, survey) in &history[index + 1..] {
            if self.neighbour(survey.as_ref()).is_none() {
                break;
            }
            wet.oldest = span.oldest;
        }
        self.write(
            output,
            ages,
            (now, wet),
            history[..index].last().map_or(&[], |(_, s)| s.as_ref()),
            history.get(index + 1).map_or(&[], |(_, s)| s.as_ref()),
        );
    }

    #[expect(
        clippy::cast_possible_truncation,
        reason = "flight times in shader seconds"
    )]
    fn write(
        &self,
        output: &mut Vec<Vertex>,
        ages: Ages,
        (now, wet): (f64, Ages),
        newer: &[Self],
        older: &[Self],
    ) {
        let first = ages.youngest as f32;
        let last = ages.oldest as f32;
        let older = self.neighbour(older);
        let newer = self.neighbour(newer);
        if !last.is_finite() && !first.is_finite() {
            for pair in self.rows.windows(2) {
                stitch(output, &pair[0], &pair[1]);
            }
            return;
        }
        let delay: Delays =
            std::array::from_fn(|i| residence(f64::from(self.rows[0][i].velocity_along[3])) as f32);
        let head = last
            .is_finite()
            .then(|| self.edge(last, &delay, older, false));
        let tail = first
            .is_finite()
            .then(|| self.edge(first, &delay, newer, true));
        let duration = wet.oldest - wet.youngest;
        let make_rim = |age: f64| {
            age.is_finite()
                .then(|| Rim::new(&self.rows[0], now, age, duration))
        };
        let leading = make_rim(wet.oldest);
        let trailing = make_rim(wet.youngest);
        let middle = f64::midpoint(wet.youngest, wet.oldest) as f32;
        let clipped = |row: &Row| -> Row {
            std::array::from_fn(|i| {
                let t = row[i].world_time[3] + delay[i];
                let mut v = if t <= first {
                    tail.as_ref().expect("finite tail")[i]
                } else if t >= last {
                    head.as_ref().expect("finite head")[i]
                } else {
                    row[i]
                };
                // A free edge loses its depth to separating strands.
                // Keep the full sheet where an earlier release meets it.
                let age = v.world_time[3] + delay[i];
                let fade = |rim: &Rim| rim.fringe(i, age);
                let rim = leading
                    .as_ref()
                    .map_or(0., fade)
                    .max(trailing.as_ref().map_or(0., fade));
                v.edge_receiver[0] += 1.32 * rim;
                v.discharge[3] *= 1. - 0.98 * rim * rim;
                v
            })
        };
        let mut previous = None;
        for pair in self.rows.windows(2) {
            if pair[1]
                .iter()
                .zip(delay)
                .all(|(v, d)| v.world_time[3] + d <= first)
            {
                continue;
            }
            if pair[0]
                .iter()
                .zip(delay)
                .all(|(v, d)| v.world_time[3] + d >= last)
            {
                break;
            }
            let top = previous.get_or_insert_with(|| clipped(&pair[0]));
            let bottom = clipped(&pair[1]);
            // A short pulse can fit between two stations. Keep its
            // core even if both sampled edges have feathered to zero.
            if first < middle
                && middle < last
                && (0..=COLUMNS).any(|i| {
                    let half = 0.28 * duration as f32;
                    let middle = middle - delay[i];
                    top[i].world_time[3] < middle - half && bottom[i].world_time[3] > middle + half
                })
            {
                let mid = clipped(&std::array::from_fn(|i| {
                    let [a, b] = [pair[0][i], pair[1][i]];
                    let middle = middle - delay[i];
                    if middle <= a.world_time[3] {
                        a
                    } else if middle >= b.world_time[3] {
                        b
                    } else {
                        at(
                            a,
                            b,
                            (middle - a.world_time[3]) / (b.world_time[3] - a.world_time[3]),
                        )
                    }
                }));
                stitch(output, top, &mid);
                stitch(output, &mid, &bottom);
            } else {
                stitch(output, top, &bottom);
            }
            *top = bottom;
        }
    }
}
fn stitch(vertices: &mut Vec<Vertex>, top: &[Vertex; COLUMNS + 1], bottom: &[Vertex; COLUMNS + 1]) {
    for i in 0..COLUMNS {
        let [a, b, c, d] = [top[i], top[i + 1], bottom[i], bottom[i + 1]];
        if [a, b, c, d].iter().all(|v| v.edge_receiver[3] >= 1.0) {
            continue;
        }
        let upper = contact::split(a, b);
        let lower = contact::split(c, d);
        if upper.is_none() && lower.is_none() {
            vertices.extend([a, b, c, b, d, c]);
            continue;
        }
        let middle = |u, v| [section_vertex([u, u, v], 0.75); 2];
        let [e, f] = upper.unwrap_or_else(|| middle(a, b));
        let [g, h] = lower.unwrap_or_else(|| middle(c, d));
        vertices.extend([a, e, c, e, g, c, f, b, h, b, d, h]);
    }
}

#[cfg(test)]
mod tests {
    use super::super::transit::Survey;
    use super::*;
    use bytemuck::Zeroable;

    fn curtain(speed: f32) -> Curtain {
        let rows = [-0.12, 0.0, 0.2, 0.6, 0.8].map(|t| {
            std::array::from_fn(|i| {
                let mut v = Vertex::zeroed();
                v.discharge[3] = 0.1;
                v.world_time = [
                    f32::from(u16::try_from(i).unwrap()),
                    3.2 - 4.9 * t * t,
                    speed * t,
                    t,
                ];
                v
            })
        });
        Curtain {
            group: 0,
            id: 8,
            rows: rows.to_vec(),
        }
    }

    fn extent(vertices: &[Vertex]) -> (f32, f32) {
        vertices
            .iter()
            .map(|v| v.world_time[3])
            .fold((f32::INFINITY, f32::NEG_INFINITY), |(first, last), t| {
                (first.min(t), last.max(t))
            })
    }

    #[test]
    fn closing_a_gate_releases_the_tail_from_the_lip_even_between_stations() {
        let mut vertices = Vec::new();
        let sheet = curtain(1.7);
        let ages = Ages {
            youngest: 0.32,
            oldest: 0.50,
        };
        sheet.write(&mut vertices, ages, (1., ages), &[], &[]);
        let (first, last) = extent(&vertices);
        assert!((first - 0.32).abs() < 1e-5 && (last - 0.5).abs() < 1e-5);
        assert_eq!(vertices.len(), COLUMNS * 12);
        assert!(
            vertices
                .iter()
                .any(|v| v.discharge[3] > 0.099 && v.edge_receiver[0] < 0.01)
        );
        for v in &vertices {
            if (v.world_time[3] - first).abs() < 1e-5 || (v.world_time[3] - last).abs() < 1e-5 {
                assert!(v.discharge[3] < 0.003);
            }
        }
        vertices.clear();
        sheet.write(
            &mut vertices,
            Ages {
                youngest: 0.81,
                oldest: f64::INFINITY,
            },
            (
                1.,
                Ages {
                    youngest: f64::NEG_INFINITY,
                    oldest: f64::INFINITY,
                },
            ),
            &[],
            &[],
        );
        assert!(vertices.is_empty());
    }

    #[test]
    fn a_short_pulse_spreads_across_the_lip_without_changing_its_duration() {
        let mut sheet = curtain(1.7);
        for row in &mut sheet.rows {
            for (i, v) in row.iter_mut().enumerate() {
                v.velocity_along[3] = 0.21 * f32::from(u16::try_from(i).unwrap());
            }
        }
        let mut vertices = Vec::new();
        let ages = Ages {
            youngest: 0.412,
            oldest: 0.532,
        };
        sheet.write(&mut vertices, ages, (1., ages), &[], &[]);
        let mut earliest = f32::INFINITY;
        let mut latest = f32::NEG_INFINITY;
        for i in 0..=u16::try_from(COLUMNS).unwrap() {
            let lane: Vec<_> = vertices
                .iter()
                .filter(|v| (v.world_time[0] - f32::from(i)).abs() < 1e-5)
                .copied()
                .collect();
            let (last, first) = extent(&lane);
            assert!(
                (first - last - 0.12).abs() < 1e-5,
                "lane {i} {last}..{first}"
            );
            assert!(lane.iter().any(|v| v.discharge[3] > 0.06));
            let offset = residence(f64::from(lane[0].velocity_along[3]));
            assert!((f64::from(first) + offset - ages.oldest).abs() < 1e-5);
            earliest = earliest.min(first);
            latest = latest.max(first);
        }
        assert!(latest - earliest > 0.08 && latest <= 0.5321);
    }

    #[test]
    fn two_launch_speeds_meet_at_one_moving_fold() {
        let mut vertices = Vec::new();
        let wet = |speed| {
            let mut survey = Survey::default();
            survey.curtains.push(curtain(speed));
            survey
        };
        let old = wet(1.3);
        let new = wet(1.9);
        let history = [
            (
                Ages {
                    youngest: f64::NEG_INFINITY,
                    oldest: 0.41,
                },
                &new,
            ),
            (
                Ages {
                    youngest: 0.41,
                    oldest: f64::INFINITY,
                },
                &old,
            ),
        ];
        new.curtains[0].draw(&mut vertices, 1., &history, 0);
        let (first, last) = extent(&vertices);
        assert!(first < 0. && (last - 0.41).abs() < 1e-5);
        let n = vertices.len();
        old.curtains[0].draw(&mut vertices, 1., &history, 1);
        for i in 0..=u16::try_from(COLUMNS).unwrap() {
            let at_fold = |v: &&Vertex| {
                (v.world_time[0] - f32::from(i)).abs() < 1e-5
                    && (v.world_time[3] - 0.41).abs() < 1e-5
            };
            let newer = vertices[..n].iter().find(at_fold).unwrap();
            let older = vertices[n..].iter().find(at_fold).unwrap();
            assert_eq!(newer.world_time, older.world_time);
        }
    }
}
