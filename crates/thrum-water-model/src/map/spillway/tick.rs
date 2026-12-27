//! One inventory for the fronts and the lower pool. The imposed lake
//! supplies the inlet and accepts reverse drainage. Render samples can
//! share an endpoint without advancing any of its fronts.
use super::{
    Map, SpillPatch, Spillway,
    channel::Strip,
    discharge,
    transit::{Column, Pulse, Stream},
};
use std::sync::Arc;

#[derive(Default)]
pub(in crate::map) struct Channel {
    streams: Vec<Stream>,
    pub(super) patches: [Option<SpillPatch>; 2],
    pub(super) held: [f64; 2],
}

struct Supply {
    side: usize,
    high: f64,
    low: f64,
    width: f64,
    seconds: f64,
}

impl Supply {
    fn pulse(&self, strip: &Strip) -> Pulse {
        if self.high <= strip.crest || self.seconds == 0. {
            return Pulse::default();
        }
        let head = self.high - strip.crest;
        let rate = self.width * discharge(head, self.low - strip.crest);
        Pulse {
            volume: rate * self.seconds,
            head,
            seconds: self.seconds,
        }
    }
}

struct Landing {
    strip: usize,
    side: usize,
    volume: f64,
    head: f64,
}

impl Spillway {
    pub(super) fn tick(&self, map: &mut Map, dt: f64) -> Result<f64, super::WaterError> {
        let (flow, old) = map.spill.as_ref().expect("checked flow");
        let bodies = [self.source, self.receiver];
        let levels = bodies.map(|id| map.bodies[id].level + map.bodies[id].stage.value);
        let [lake, pond] = levels;
        let side = usize::from(lake > pond);
        let high = levels[1 - side];
        let low = levels[side];
        let open = self
            .strips
            .partition_point(|strip| high > low && strip.crest < high);
        if dt == 0.
            || (open == 0 && old.streams.is_empty() && old.patches.iter().all(Option::is_none))
        {
            return Ok(0.);
        }
        let width = map.bed.spacing;
        let volume = self.volume(pond);
        let ceiling = self.volume(lake.max(self.crest()));
        // The channel may be carrying most of a small release. Reserve
        // space in the receiving bowl for that water before admitting more.
        let room = if side == 1 {
            ceiling - volume - old.held[1]
        } else {
            volume - ceiling
        };
        let rate = self.strips[..open]
            .iter()
            .map(|s| width * discharge(high - s.crest, low - s.crest))
            .sum::<f64>();
        let seconds = if rate > 0. {
            dt.min(room.max(0.) / rate)
        } else {
            0.
        };
        let supply = Supply {
            side,
            high,
            low,
            width,
            seconds,
        };
        let mut next = Channel::default();
        let mut landed = Vec::new();
        let mut columns = [Vec::new(), Vec::new()];
        let mut previous = old.streams.iter().peekable();
        // Keep only paths with moving water, in (strip, side) order.
        let count = open.max(old.streams.last().map_or(0, |s| s.strip + 1));
        for (i, strip) in self.strips[..count].iter().enumerate() {
            for (to, &level) in levels.iter().enumerate() {
                let before = previous.next_if(|s| (s.strip, s.side) == (i, to));
                let pulse = if to == supply.side {
                    supply.pulse(strip)
                } else {
                    Pulse::default()
                };
                if before.is_none() && pulse.volume == 0. {
                    continue;
                }
                if pulse.volume > 0. && pulse.seconds >= dt {
                    let mouth = &strip.paths[to][0];
                    let face = &strip.paths[1 - to][0];
                    columns[1 - to].push(Column {
                        cell: face.cell,
                        direction: mouth.direction,
                        volume: 0.,
                        speed: (crate::GRAVITY * pulse.head * (2. / 3.)).sqrt(),
                        upper: high,
                        arrival: -pulse.volume / (width * dt),
                    });
                }
                let mut stream = Stream::new(i, to);
                let landed_now = stream.route(before, strip, level, dt, pulse);
                let held = stream.volume();
                next.held[to] += held;
                if landed_now.volume > 0. {
                    landed.push(Landing {
                        strip: i,
                        side: to,
                        volume: landed_now.volume,
                        head: landed_now.head(),
                    });
                }
                if held > 0. {
                    next.streams.push(stream);
                }
            }
        }
        let transfer = (rate * dt).min(room.max(0.)).copysign(lake - pond);
        let pool_and_supply = volume + old.held[1] + transfer;
        let target = self.fill(&mut next, pool_and_supply, &mut landed);
        let body = &map.bodies[self.receiver];
        let stage = (target - body.level).clamp(body.stage.min, body.stage.max);
        let pond = body.level + stage;
        next.collect(&self.strips, map, bodies, [lake, pond], landed, columns, dt);
        // Preserve the single-patch reader's view of the receiving side.
        if side == 1 {
            next.patches.swap(0, 1);
        }
        // Only water reaching the imposed lake has left the system.
        let received = self.volume(pond) - volume + next.held.iter().sum::<f64>()
            - old.held.iter().sum::<f64>();
        map.spill = Some((Arc::clone(flow), Arc::new(next)));
        let revision = map.spatial_revision;
        map.set_stage(self.receiver, stage)?;
        if revision == map.spatial_revision {
            // Moving channel, unchanged pool. Upload the compact patch.
            map.spatial_revision = revision.wrapping_add(1);
        }
        Ok(received)
    }

    fn fill(&self, channel: &mut Channel, total: f64, landed: &mut Vec<Landing>) -> f64 {
        // If a pool rises over a section, absorb its remaining water
        // once. Each repeat retires at least one section.
        loop {
            let level = self.level((total - channel.held[1]).max(0.));
            let mut absorbed = 0.;
            for stream in channel.streams.iter_mut().filter(|s| s.side == 1) {
                let delivery = stream.drain(&self.strips[stream.strip], level);
                if delivery.volume > 0. {
                    absorbed += delivery.volume;
                    landed.push(Landing {
                        strip: stream.strip,
                        side: 1,
                        volume: delivery.volume,
                        head: delivery.head(),
                    });
                }
            }
            if absorbed == 0. {
                return level;
            }
            channel.held[1] = (channel.held[1] - absorbed).max(0.);
        }
    }
}

impl Channel {
    fn collect(
        &mut self,
        strips: &[Strip],
        map: &Map,
        ids: [usize; 2],
        levels: [f64; 2],
        landed: Vec<Landing>,
        mut columns: [Vec<Column>; 2],
        dt: f64,
    ) {
        self.streams.retain(|stream| stream.volume() > 0.);
        for stream in &self.streams {
            columns[stream.side].extend(stream.columns(
                &strips[stream.strip],
                &map.bed,
                levels[stream.side],
            ));
        }
        for item in landed {
            let strip = &strips[item.strip];
            let path = &strip.paths[item.side];
            let level = levels[item.side];
            let k = super::transit::exposed(path, level, item.head);
            let step = &path[k];
            let rate = item.volume / (map.bed.spacing * dt);
            let speed = step.speed(item.head);
            let part = if map.bed.heights[step.neighbour] >= level {
                0.
            } else if map.bed.heights[step.cell] >= level {
                1.
            } else {
                step.share
            };
            for (cell, weight) in [(step.cell, 1. - part), (step.neighbour, part)] {
                if weight > 0. && speed > 0. && level > map.bed.heights[cell] {
                    columns[item.side].push(Column {
                        cell,
                        direction: step.direction,
                        volume: 0.,
                        speed,
                        upper: strip.crest + item.head,
                        arrival: rate * weight,
                    });
                }
            }
        }
        self.patches = std::array::from_fn(|i| {
            SpillPatch::sample(&map.bed, ids[i], ids[1 - i], levels[i], &columns[i])
        });
    }
}
