use super::{Falls, active};
use bytemuck::{Pod, Zeroable};
use thrum_water_model::{FallSegment, Impulse, Map, PatternLoop, Plunge, PlungeProfile};

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct Source {
    pub place_axis: [f32; 4],
    pub footprint_rate: [f32; 4],
}

struct Impact {
    segment: FallSegment,
    plunge: Plunge,
}

#[derive(Default)]
pub(crate) struct Plunges {
    key: Option<([u64; 2], std::time::Duration)>,
    impacts: Vec<Impact>,
    pub births: Vec<Source>,
    profile: PlungeProfile,
}

impl Plunges {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "world coordinates and birth rates are sent to the foam shader"
    )]
    pub(crate) fn record(
        &mut self,
        falls: &Falls,
        map: &Map,
        tick: std::time::Duration,
        waves: bool,
        rebuilt: Option<Vec<Vec<super::Segment>>>,
    ) -> bool {
        let key = (map.query_revision(), tick);
        if self.key == Some(key) {
            return false;
        }
        self.key = Some(key);
        self.profile = PlungeProfile {
            tick: tick.as_secs_f64(),
            ..falls.profile.plunge
        };
        self.impacts.clear();
        self.births.clear();
        let paths = rebuilt.unwrap_or_else(|| active(falls, map).collect());
        for source in paths.into_iter().flatten() {
            let Some(plunge) = source.arrival() else {
                continue;
            };
            if plunge.drop <= 0.0 {
                continue;
            }
            let segment = source.data;
            let birth = segment.births(&self.profile, &plunge);
            let [a, b] = segment.lip.map(glam::DVec2::from_array);
            let axis = (b - a).normalize_or_zero().as_vec2();
            // Preserve the split in W/m². The foam pass converts each
            // share into its own units after spreading it over the grid.
            let gain = 1.0 / (birth.width * birth.length).max(1e-9);
            self.births.push(Source {
                place_axis: [birth.place[0] as f32, birth.place[1] as f32, axis.x, axis.y],
                footprint_rate: [
                    birth.width as f32,
                    birth.length as f32,
                    (birth.air * gain) as f32,
                    (birth.foam * gain) as f32,
                ],
            });
            if waves && self.profile.wave_share > 0.0 {
                self.impacts.push(Impact { segment, plunge });
            }
        }
        true
    }

    pub(crate) fn impulses(&self, tick: u64) -> impl Iterator<Item = Impulse> + '_ {
        self.impacts.iter().map(move |impact| {
            let launch = impact.segment.launch_speed;
            impact.segment.impulse(
                &self.profile,
                &|along, down| {
                    let birth = if launch > 0.0 {
                        down / launch
                    } else {
                        // A drop straight down still has a departure time.
                        (tick as f64 * self.profile.tick - impact.plunge.time)
                            .rem_euclid(thrum_sea_model::LOOP_SECONDS)
                    };
                    packet(along, birth)
                },
                &moments(),
                &impact.plunge,
                tick,
            )
        })
    }
}

// Release time labels the falling water. Changing the launch velocity
// changes the time of flight, not the identity of every parcel in the loop.
// The sheet takes the same two bands of travelling waves as the plunge.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(super) struct Band {
    cycles: [f32; 4],
    across: [f32; 4],
    weight: [f32; 4],
}

pub(super) const BANDS: [Band; 2] = [
    Band {
        cycles: [757., 1109., 1597., 2293.],
        across: [0.172, -0.293, 0.431, -0.612],
        weight: [0.081, 0.104, 0.095, 0.072],
    },
    Band {
        cycles: [2833., 3761., 5113., 7457.],
        across: [-0.755, 1.53, -2.13, 3.28],
        weight: [0.053, 0.046, 0.032, 0.017],
    },
];

// Distinct non-zero whole harmonics close on the loop. Each sine has
// mean zero and variance 1/2. Cross terms vanish for any spatial phase,
// so changing river level never requires sampling the whole loop again.
fn moments() -> PatternLoop {
    let squares = BANDS
        .iter()
        .flat_map(|band| band.weight)
        .map(|w| f64::from(w).powi(2));
    PatternLoop {
        mean: 0.0,
        deviation: (0.5 * squares.sum::<f64>()).sqrt(),
    }
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "matches the sheet shader's bounded f32 phase"
)]
fn packet(along: f64, birth: f64) -> f64 {
    let u = along as f32;
    let clock = (birth / thrum_sea_model::LOOP_SECONDS) as f32;
    let mut result = 0.0;
    for (band, bend) in BANDS
        .iter()
        .zip([0.31 * (2.31 * u).sin(), 0.073 * (8.65 * u).sin()])
    {
        for i in 0..4 {
            let phase = band.cycles[i] * clock + band.across[i] * (u + bend);
            result += band.weight[i] * (std::f32::consts::TAU * phase.fract()).sin();
        }
    }
    f64::from(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use thrum_sea_model::LOOP_SECONDS;

    #[test]
    fn travelling_packets_keep_their_power_and_delay_on_the_whole_loop() {
        for (rate, along, delay) in [(30, 0.0, 0.0), (60, 184.8, 1.288), (120, -73.3, 0.547)] {
            let mut sum = 0.;
            let mut power = 0.;
            let count = thrum_water_model::loop_ticks(1.0 / f64::from(rate));
            for tick in 0..count {
                let t = (tick as f64 / f64::from(rate) - delay).rem_euclid(LOOP_SECONDS);
                let pressure = packet(along, t) / moments().deviation;
                sum += pressure;
                power += pressure * pressure;
            }
            assert!((sum / count as f64).abs() < 0.0001);
            assert!((power / count as f64 - 1.0).abs() < 0.0001);
            assert!((packet(along, LOOP_SECONDS) - packet(along, 0.)).abs() < 0.001);
        }
    }
}
