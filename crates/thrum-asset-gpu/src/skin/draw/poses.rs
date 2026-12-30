//! Palette sampling, previous samples and the exact records read by the skin shaders.
use bytemuck::{Pod, Zeroable};
use glam::Mat4;
use std::sync::Arc;
use thrum_animation::Tier;
use thrum_asset::animation::SkinnedProduct;
use thrum_render::contribution::ContributionFrame;

use crate::records::FarRecord;
use crate::skin::{AnimationSample, AnimationStats, Locomoted};

#[repr(C)]
#[derive(Clone, Copy, PartialEq, Pod, Zeroable)]
pub(super) struct Header {
    pub(super) current_model: [[f32; 4]; 4],
    pub(super) history_model: [[f32; 4]; 4],
    pub(super) flags: [u32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(super) struct PaletteJoint {
    pub(super) current: [[f32; 4]; 4],
    pub(super) previous: [[f32; 4]; 4],
}

/// The published tick and fraction `locomoted` shows on `frame`.
pub(super) fn presented(locomoted: &Locomoted, frame: &ContributionFrame) -> (u64, f32) {
    locomoted
        .clock
        .as_ref()
        .map_or((frame.time.tick, frame.time.alpha), |clock| {
            clock(frame.time)
        })
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct PoseKey {
    clip_index: usize,
    seconds_bits: u32,
    clip_loop: bool,
    from: Option<(usize, u32, bool)>,
    blend_bits: u32,
    reach: [Option<[u32; 9]>; crate::MAX_LIMB_REACHES],
    model_bits: Option<[u32; 16]>,
    /// Published tick and presentation fraction of a pose from committed motion.
    tier: Tier,
    motion: Option<(u64, u32)>,
}

type Committed = Box<dyn Fn(u64) -> thrum_animation::Published + Send + Sync>;

/// A placement posed from committed motion: its body and the pose storage it samples into.
#[derive(Default)]
struct Moved {
    animator: Option<(thrum_animation::Animator<Committed>, u32)>,
    playback: Option<(u64, u32, thrum_animation::Playback)>,
    mid: thrum_animation::MidPose,
    pose: thrum_animation::Pose,
}

#[derive(Default)]
pub(super) struct Pose {
    key: Option<PoseKey>,
    palette: Vec<Mat4>,
}

#[derive(Default)]
pub(super) struct Poses {
    current: Pose,
    history: Pose,
    current_model: Mat4,
    history_model: Mat4,
    history_selected: bool,
    global: Vec<Mat4>,
    upload: Vec<PaletteJoint>,
    uploaded_key: Option<(PoseKey, PoseKey)>,
    header: Option<Header>,
    moved: Moved,
}

impl Moved {
    /// Advance the body only after admission. The body is made on first use, and again if the tick length changes.
    fn advance(
        &mut self,
        base_model: Mat4,
        locomoted: &Locomoted,
        locomotion: &Arc<thrum_animation::Locomotion>,
        frame: &ContributionFrame,
    ) {
        let dt = frame.time.tick_duration.as_secs_f32();
        if self
            .animator
            .as_ref()
            .is_none_or(|(_, bits)| *bits != dt.to_bits())
        {
            let committed = Arc::clone(&locomoted.committed);
            let source: Committed = Box::new(move |tick| committed(tick));
            let animator = thrum_animation::Animator::new(
                Arc::clone(locomotion),
                locomoted.entity,
                base_model,
                dt,
                locomoted.start,
                source,
            );
            let animator = match &locomoted.ground {
                Some(ground) => animator.on_ground(Arc::clone(ground)),
                None => animator,
            };
            self.animator = Some((animator, dt.to_bits()));
        }
    }

    fn phase(
        &mut self,
        source: &Locomoted,
        rig: &thrum_animation::Locomotion,
        base: Mat4,
        frame: &ContributionFrame,
    ) -> thrum_animation::ClipPhase {
        let (tick, alpha) = presented(source, frame);
        let dt = frame.time.tick_duration.as_secs_f32();
        let end = tick + 1;
        if self
            .playback
            .as_ref()
            .is_some_and(|(at, bits, _)| *at > end || *bits != dt.to_bits())
        {
            self.playback = None;
        }
        let (at, _, playback) = self.playback.get_or_insert_with(|| {
            let start = source.start;
            (
                start,
                dt.to_bits(),
                thrum_animation::Playback::new(
                    rig,
                    source.entity,
                    base,
                    dt,
                    start,
                    (source.committed)(start),
                ),
            )
        });
        while *at < end {
            *at += 1;
            playback.advance(rig, (source.committed)(*at));
        }
        playback.sample(rig, alpha)
    }
}

impl Pose {
    pub(super) fn same_sample(&self, other: &Self) -> bool {
        self.key == other.key
    }

    pub(super) fn palette(&self) -> &[Mat4] {
        &self.palette
    }

    // Keep the sampled current palette in place for repeated or held frames.
    pub(super) fn follow(&mut self, current: &Self) {
        if !self.same_sample(current) {
            self.palette.clone_from(&current.palette);
            self.key = current.key;
        }
    }
}

/// Only a placement requested by a camera or Sun layer reaches the sampler.
pub(super) struct Admitted<'a> {
    pub(super) frame: &'a ContributionFrame,
    pub(super) product: &'a SkinnedProduct,
    pub(super) sample: &'a AnimationSample,
    pub(super) locomotion: Option<(&'a Locomoted, &'a Arc<thrum_animation::Locomotion>)>,
    pub(super) base_model: Mat4,
    pub(super) model: Mat4,
    pub(super) tier: Tier,
    pub(super) reaches: bool,
    pub(super) far: bool,
    pub(super) may_continue: bool,
}

impl Poses {
    pub(super) fn current(&self) -> (&Pose, Mat4) {
        (&self.current, self.current_model)
    }

    pub(super) fn submitted(&mut self, selected: bool) {
        self.history_selected = selected;
        if selected {
            self.history.follow(&self.current);
            self.history_model = self.current_model;
        }
    }

    pub(super) fn record(
        &mut self,
        base_model: Mat4,
        source: &Locomoted,
        rig: &thrum_animation::Locomotion,
        model: Mat4,
        frame: &ContributionFrame,
    ) -> FarRecord {
        let phase = self.moved.phase(source, rig, base_model, frame);
        let clip = &rig.set().loops()[phase.clip];
        FarRecord {
            model: model.to_cols_array_2d(),
            clip: [
                clip.first,
                clip.frames,
                u32::from(clip.role() == thrum_asset::animation::LoopRole::Once),
            ],
            phase: phase.phase,
            views: [0; 4],
        }
    }

    pub(super) fn sample(
        &mut self,
        admitted: &Admitted<'_>,
        queue: &wgpu::Queue,
        storage: &wgpu::Buffer,
        stats: &mut AnimationStats,
    ) {
        let &Admitted {
            frame,
            product,
            sample,
            locomotion,
            model,
            base_model,
            tier,
            reaches,
            far,
            may_continue,
        } = admitted;
        let quantize = |clip_index: usize, raw_seconds: f32, looping: bool| {
            let clip = product
                .clips()
                .get(clip_index)
                .map_or_else(|| product.clip(), |clip| &**clip);
            let duration = clip.duration();
            let t = if looping {
                raw_seconds.rem_euclid(duration)
            } else {
                raw_seconds.clamp(0.0, duration)
            };
            if far { (t * 12.0).floor() / 12.0 } else { t }
        };
        let seconds = quantize(sample.clip_index, sample.clip_seconds, sample.clip_loop);
        let blend_from = sample.blend_from.map(|from| {
            let from_t = quantize(from.clip_index, from.seconds, from.looping);
            (from.clip_index, from_t, from.looping)
        });
        let blend = if far {
            (sample.blend.clamp(0.0, 1.0) * 12.0).round() / 12.0
        } else {
            sample.blend.clamp(0.0, 1.0)
        };
        let Poses {
            current,
            global,
            moved,
            ..
        } = self;
        let key = PoseKey {
            clip_index: sample.clip_index,
            seconds_bits: seconds.to_bits(),
            clip_loop: sample.clip_loop,
            from: blend_from.map(|(i, t, l)| (i, t.to_bits(), l)),
            blend_bits: blend.to_bits(),
            // Far poses hold between 12 Hz updates and skip limb placement.
            reach: if far {
                [None; crate::MAX_LIMB_REACHES]
            } else {
                sample.reach.map(|reach| reach.map(|r| r.key()))
            },
            model_bits: if far || !reaches {
                None
            } else {
                Some(model.to_cols_array().map(f32::to_bits))
            },
            tier,
            motion: locomotion.map(|(locomoted, _)| {
                let (tick, alpha) = presented(locomoted, frame);
                (tick, alpha.to_bits())
            }),
        };
        if let Some((locomoted, rig)) = locomotion {
            if current.key != Some(key) {
                let joints = product.skeleton().joints();
                let (tick, alpha) = presented(locomoted, frame);
                if tier == Tier::Near {
                    moved.advance(base_model, locomoted, rig, frame);
                    let (animator, _) = moved.animator.as_mut().expect("advanced body");
                    let (_, report) = animator.sample(tick, alpha, &mut moved.pose);
                    stats.locomotion_poses += report.locomotion_poses as usize;
                    stats.legs_solved += report.legs_solved as usize;
                    stats.ground_queries += report.ground_queries as usize;
                } else {
                    let phase = moved.phase(locomoted, rig, base_model, frame);
                    stats.locomotion_poses +=
                        moved.mid.interpolate(rig, phase, &mut moved.pose) as usize;
                }
                current.palette.clear();
                current
                    .palette
                    .extend(
                        moved
                            .pose
                            .model
                            .iter()
                            .zip(joints.iter())
                            .map(|(global, joint)| {
                                *global * Mat4::from_cols_array_2d(&joint.inverse_bind)
                            }),
                    );
                current.key = Some(key);
                stats.sampled_joints += current.palette.len();
            }
        } else if current.key != Some(key) {
            if let Some((from_clip, from_seconds, from_loop)) = blend_from {
                product.sample_clips(
                    from_clip,
                    from_seconds,
                    from_loop,
                    sample.clip_index,
                    seconds,
                    sample.clip_loop,
                    blend,
                    global,
                    &mut current.palette,
                );
            } else {
                product.sample_clip_from_rest(
                    sample.clip_index,
                    seconds,
                    sample.clip_loop,
                    blend,
                    global,
                    &mut current.palette,
                );
            }
            if !far {
                sample.apply_reach(product, model, global, &mut current.palette);
            }
            current.key = Some(key);
            stats.sampled_joints += current.palette.len();
        }
        self.current_model = model;
        self.upload(queue, storage, &key, may_continue, stats);
    }

    fn upload(
        &mut self,
        queue: &wgpu::Queue,
        storage: &wgpu::Buffer,
        key: &PoseKey,
        may_continue: bool,
        stats: &mut AnimationStats,
    ) {
        let valid = may_continue
            && self.history_selected
            && self.history.key.is_some_and(|old| old.tier == key.tier);
        let header = Header {
            current_model: self.current_model.to_cols_array_2d(),
            history_model: if valid {
                self.history_model
            } else {
                self.current_model
            }
            .to_cols_array_2d(),
            flags: [u32::from(valid), 0, 0, 0],
        };
        if self.header != Some(header) {
            queue.write_buffer(storage, 0, bytemuck::bytes_of(&header));
            self.header = Some(header);
        }
        let key = *key;
        let old_key = if valid {
            self.history.key.unwrap_or(key)
        } else {
            key
        };
        if self.uploaded_key != Some((key, old_key)) {
            let old = if valid {
                &self.history.palette
            } else {
                &self.current.palette
            };
            self.upload.clear();
            self.upload.extend(
                self.current
                    .palette
                    .iter()
                    .zip(old)
                    .map(|(current, previous)| PaletteJoint {
                        current: current.to_cols_array_2d(),
                        previous: previous.to_cols_array_2d(),
                    }),
            );
            let bytes = bytemuck::cast_slice(&self.upload);
            queue.write_buffer(storage, size_of::<Header>() as u64, bytes);
            stats.palette_bytes += bytes.len() as u64;
            self.uploaded_key = Some((key, old_key));
        }
    }
}
