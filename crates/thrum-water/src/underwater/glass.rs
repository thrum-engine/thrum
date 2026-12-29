//! A camera behind glass. Wetness follows points on the glass, not motion
//! vectors in the scene. The optical cut and the water height stay untouched.
use super::history::History;
use thrum_render::{
    contribution::{
        AfterOpaqueImages, AfterOpaqueKind, AfterOpaquePass, ContributionFrame, EffectAccess,
        EffectCadence, EffectGraph, EffectTime, SceneSurface,
    },
    graph::{AccessKind, ResourceDescriptor, ResourceScope},
    runtime::{ComputePipeline, RenderPipeline},
};

mod pipeline;

const WET: &str = "water on camera glass";
const DRAW: &str = "water through wet glass";
const WIDTH: u32 = 256;
const HEIGHT: u32 = 144;
// View, clock, drainage phase and two GPU verdicts, then two pages
// of (signed distance, time since crossing) at quarter resolution.
const FLAGS: u64 = 40;
const BYTES: u64 = FLAGS + 8 + (WIDTH as u64 / 4) * (HEIGHT as u64 / 4) * 8 * 2;
const DRAIN: f32 = 0.60;
// Two capillary lengths. This also covers the river's 3 mm meniscus.
pub(super) const CONTACT_REACH: f32 = 2. * 0.002_72;

#[derive(Clone, Copy)]
struct Exposure {
    time: EffectTime,
    remaining: f32,
}

impl Exposure {
    fn step(self, now: EffectTime) -> Option<f32> {
        let then = self.time;
        if then.epoch != now.epoch
            || then.timeline != now.timeline
            || then.tick_duration != now.tick_duration
        {
            return None;
        }
        let ticks = u16::try_from(now.tick.checked_sub(then.tick)?).ok()?;
        let elapsed = (f32::from(ticks) + now.alpha - then.alpha) * now.tick_duration.as_secs_f32();
        (0.0..DRAIN).contains(&elapsed).then_some(elapsed)
    }
}

pub(crate) struct Glass {
    state: wgpu::Buffer,
    light: wgpu::Texture,
    wet: ComputePipeline,
    refract: ComputePipeline,
    draw: RenderPipeline,
    capture: wgpu::BindGroup,
    image: wgpu::BindGroup,
    layout: wgpu::BindGroupLayout,
    image_layout: wgpu::BindGroupLayout,
    accepted: Option<Exposure>,
    recorded: Option<Exposure>,
    side: u32,
}

impl Glass {
    fn pass(capture: bool) -> AfterOpaquePass {
        AfterOpaquePass {
            name: if capture { WET } else { DRAW }.into(),
            kind: if capture {
                AfterOpaqueKind::Compute
            } else {
                AfterOpaqueKind::Render
            },
            cadence: EffectCadence::Skippable,
            accesses: Vec::new(),
            depth: false,
            write_depth: false,
            refraction: false,
            images: if capture {
                AfterOpaqueImages::Capture(&[])
            } else {
                AfterOpaqueImages::None
            },
        }
    }

    pub(crate) fn sizes(&self) -> [(String, u64); 2] {
        [
            (WET.into(), self.state.size()),
            (DRAW.into(), u64::from(WIDTH * HEIGHT) * 8),
        ]
    }

    pub(crate) fn declare(
        &self,
        graph: &mut EffectGraph,
        cut: EffectAccess,
        coverage: EffectAccess,
    ) {
        let state = EffectAccess {
            resource: graph.resources.len(),
            range: 0..BYTES,
            kind: AccessKind::StorageWrite,
            view: None,
            history: None,
        };
        graph.resources.push((
            ResourceDescriptor::Buffer {
                bytes: BYTES,
                usage: self.state.usage(),
            },
            ResourceScope::Persistent {
                owner: 0x676c_6173,
                epoch: 0,
                initialized: true,
            },
        ));
        let light = EffectAccess {
            resource: graph.resources.len(),
            range: 0..1,
            kind: AccessKind::StorageWrite,
            view: Some(wgpu::TextureViewDimension::D2),
            history: None,
        };
        graph.resources.push((
            ResourceDescriptor::of_texture(&self.light),
            ResourceScope::Persistent {
                owner: 0x676c_6174,
                epoch: 0,
                initialized: true,
            },
        ));
        let mut wet = Self::pass(true);
        wet.accesses
            .extend([cut, coverage, state.clone(), light.clone()]);
        let mut draw = Self::pass(false);
        draw.accesses.extend([
            EffectAccess {
                kind: AccessKind::VertexRead,
                range: FLAGS..FLAGS + 8,
                ..state
            },
            EffectAccess {
                kind: AccessKind::SampledRead,
                ..light
            },
        ]);
        graph.after_opaque.extend([wet, draw]);
    }

    pub(crate) fn record(
        &mut self,
        queue: &wgpu::Queue,
        frame: &ContributionFrame,
        admitted: bool,
        history: &History,
    ) {
        let step = self
            .accepted
            .filter(|_| history.history_valid())
            .and_then(|e| e.step(frame.time).map(|dt| (e, dt)));
        let dt = step.map_or(0., |(_, dt)| dt);
        let remaining = if admitted {
            DRAIN
        } else {
            step.map_or(0., |(e, t)| (e.remaining - t).max(0.))
        };
        self.recorded = Some(Exposure {
            time: frame.time,
            remaining,
        });
        if remaining <= 0. {
            return;
        }
        self.side = history.next_side();
        let [w, h] = frame.render_extent;
        let old_page = step.is_some_and(|(e, _)| e.remaining > 0.);
        let flags = u32::from(step.is_some()) + 2 * u32::from(old_page);
        queue.write_buffer(
            &self.state,
            0,
            bytemuck::cast_slice(&[w, h, self.side, flags]),
        );
        let m = glam::Mat4::from_cols_array_2d(&frame.view_proj).transpose();
        let right = m.x_axis.truncate().normalize_or_zero();
        let up = m.y_axis.truncate().normalize_or_zero();
        #[expect(clippy::cast_precision_loss, reason = "viewport dimensions")]
        let aspect = w as f32 / h.max(1) as f32;
        // A common periodic phase at contact moves the patches between
        // swims without reseeding the droplets as they drain.
        let time = frame.time;
        let millis = (time.tick_duration.as_nanos() % 32_000_000_000) * u128::from(time.tick)
            % 32_000_000_000
            / 1_000_000;
        let period = std::f32::consts::TAU / 32.;
        let seconds = f32::from(u16::try_from(millis).expect("32 second period")) * 0.001
            + time.alpha * time.tick_duration.as_secs_f32();
        queue.write_buffer(
            &self.state,
            16,
            bytemuck::cast_slice(&[dt, aspect, -right.y, up.y, period * seconds, period]),
        );
        // A cancelled draw can only have cleared the unsubmitted side.
        queue.write_buffer(&self.state, FLAGS + 4 * u64::from(self.side), &[0; 4]);
    }

    pub(crate) fn submitted(&mut self, advanced: bool) {
        if advanced {
            self.accepted = self.recorded.take();
        }
    }

    pub(crate) fn settled(&self) -> bool {
        self.accepted.is_none_or(|film| film.remaining <= 0.) && !self.runs()
    }

    pub(crate) fn runs(&self) -> bool {
        self.recorded.is_some_and(|e| e.remaining > 0.)
    }

    pub(crate) fn encode(&self, pass: &mut wgpu::ComputePass<'_>) {
        pass.set_pipeline(&self.wet);
        pass.set_bind_group(2, &self.capture, &[]);
        pass.dispatch_workgroups(WIDTH.div_ceil(32), HEIGHT.div_ceil(32), 1);
        pass.set_pipeline(&self.refract);
        pass.dispatch_workgroups(WIDTH.div_ceil(8), HEIGHT.div_ceil(8), 1);
    }

    pub(crate) fn draw(&self, pass: &mut wgpu::RenderPass<'_>) {
        let flag = FLAGS + 4 * u64::from(self.side);
        pass.set_pipeline(&self.draw);
        pass.set_bind_group(2, &self.image, &[]);
        pass.set_vertex_buffer(0, self.state.slice(flag..flag + 4));
        pass.draw(0..3, 0..1);
    }
}
