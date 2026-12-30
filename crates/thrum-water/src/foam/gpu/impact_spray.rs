//! Ballistic spray on shallow still water. One launch per admitted strike,
//! replayed by the vertex shader for its lifetime. No scrolling foam field.
use super::settings::{FAN_COUNT, IMPACT_LIMIT};
use crate::interaction::Kick;
use bytemuck::{Pod, Zeroable};
use thrum_render::{binding, contribution::EffectTime, runtime::PipelineDevice};
use thrum_water_model::Map;

const LIFE: f32 = 1.08;
pub(super) const CAVITY_LIFE: f32 = 2.;

#[repr(C)]
#[derive(Clone, Copy, Default, Pod, Zeroable)]
struct Contact {
    position_age: [f32; 4],
    load: [f32; 4],
    travel: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Default, Pod, Zeroable)]
struct Group {
    clock_wind: [f32; 4],
    contacts: [Contact; IMPACT_LIMIT],
}

#[derive(Clone, Copy, Default)]
struct Bank {
    previous: Option<(EffectTime, u64)>,
    ticks: [u64; IMPACT_LIMIT],
    remaining: [f32; IMPACT_LIMIT],
    data: Group,
    count: usize,
}

impl Bank {
    #[expect(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        reason = "only short relative ages, a 16-bit phase and local metre values are sent to the shader"
    )]
    fn stage(
        &self,
        time: EffectTime,
        generation: u64,
        wind: [f32; 2],
        hits: &[Kick],
        mut level: impl FnMut([f64; 2]) -> Option<f64>,
    ) -> Self {
        let mut next = Self {
            previous: Some((time, generation)),
            ..Self::default()
        };
        next.data.clock_wind = [0., 0., wind[0], wind[1]];
        let same = self.previous.is_some_and(|(old, g)| {
            g == generation
                && old.epoch == time.epoch
                && old.timeline == time.timeline
                && old.tick_duration == time.tick_duration
                && old.tick <= time.tick
        });
        let age = |tick, remaining: f32| {
            (time.tick.saturating_sub(tick) as f32 + time.alpha - 1. + remaining)
                * time.tick_duration.as_secs_f32()
        };
        // Keep the most recent contacts on overload. On a read-only
        // capture draw the submitted endpoint without admitting hits.
        if !time.capture {
            for kick in hits.iter().rev() {
                if next.count == IMPACT_LIMIT {
                    break;
                }
                let hit = kick.impulse;
                let path = kick.spray_path();
                let Some(y) = level(path.place) else {
                    continue;
                };
                let [x, z] = path.place;
                let (momentum, sweep) = kick.spray();
                let phase = ((hit.tick.wrapping_mul(40503) ^ hit.id) & 65535) as f32 / 65536.;
                let remaining = path.remaining.unwrap_or_default();
                next.push(
                    hit.tick,
                    remaining,
                    Contact {
                        position_age: [x as f32, y as f32, z as f32, age(hit.tick, remaining)],
                        travel: path.travel,
                        load: [
                            hit.radius as f32,
                            momentum,
                            kick.work_j.min(f64::from(f32::MAX)) as f32,
                            if kick.cavity > 0. {
                                -kick.cavity
                            } else if sweep > 0. {
                                sweep
                            } else {
                                phase
                            },
                        ],
                    },
                );
            }
        }
        if same {
            for i in 0..self.count {
                let tick = self.ticks[i];
                let mut hit = self.data.contacts[i];
                let remaining = self.remaining[i];
                hit.position_age[3] = age(tick, remaining);
                next.push(tick, remaining, hit);
            }
        }
        next
    }

    fn push(&mut self, tick: u64, remaining: f32, contact: Contact) {
        let life = if contact.load[3] < 0. {
            CAVITY_LIFE
        } else {
            LIFE
        };
        if self.count < IMPACT_LIMIT && contact.position_age[3] < life {
            self.ticks[self.count] = tick;
            self.remaining[self.count] = remaining;
            self.data.contacts[self.count] = contact;
            self.count += 1;
        }
    }
}

pub(crate) struct ImpactSpray {
    buffer: wgpu::Buffer,
    wind: [f32; 2],
    submitted: Bank,
    recorded: Bank,
}

impl ImpactSpray {
    pub(crate) fn new(device: &PipelineDevice, wind: [f32; 2]) -> Self {
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("still water impact launches"),
            size: size_of::<Group>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self {
            buffer,
            wind,
            submitted: Bank::default(),
            recorded: Bank::default(),
        }
    }

    pub(crate) fn layout() -> wgpu::BindGroupLayoutEntry {
        binding::uniform(9, wgpu::ShaderStages::VERTEX, size_of::<Group>() as u64)
    }
    pub(crate) fn entry(&self) -> wgpu::BindGroupEntry<'_> {
        wgpu::BindGroupEntry {
            binding: 9,
            resource: self.buffer.as_entire_binding(),
        }
    }

    pub(crate) fn source() -> String {
        format!("const IMPACT_LIMIT = {IMPACT_LIMIT}u; const FAN_COUNT = {FAN_COUNT}u;\n")
            + include_str!("../parcel.wgsl")
            + include_str!("../impact_launch.wgsl")
            + include_str!("../impact_vertex.wgsl")
    }

    pub(crate) fn record(
        &mut self,
        queue: &wgpu::Queue,
        time: EffectTime,
        generation: u64,
        map: &Map,
        hits: &[Kick],
    ) {
        self.recorded = self
            .submitted
            .stage(time, generation, self.wind, hits, |place| {
                map.sample(place)
                    .filter(|h| h.depth > 0.)
                    .map(|h| h.row.level)
            });
        if self.recorded.count > 0 {
            queue.write_buffer(&self.buffer, 0, bytemuck::bytes_of(&self.recorded.data));
        }
    }

    pub(crate) fn submit(&mut self) {
        if self
            .recorded
            .previous
            .is_some_and(|(time, _)| !time.capture)
        {
            self.submitted = self.recorded;
        }
    }
    pub(crate) fn instances(&self) -> u32 {
        u32::try_from(self.recorded.count).expect("bounded impact count") * FAN_COUNT
    }
}

#[cfg(test)]
mod tests;
