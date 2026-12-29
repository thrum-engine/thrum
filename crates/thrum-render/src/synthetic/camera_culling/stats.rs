//! Per-slot culling counts beside the completion path. An untimed graph copy
//! moves the GPU-written instance count of each culling list, the camera's and
//! each Sun layer's, into the slot's own map buffer; the host maps it when it submits the slot and takes it if the
//! mapping has settled by the time the slot retires. Slot retirement never
//! waits on the mapping: a frame whose count is not ready reports none, and a
//! slot whose buffer is still mapping skips the copy and the map on its next
//! frame. No count depends on timestamps. Direct lists nothing and declares
//! no copy.

use crate::graph::PassBody;
use crate::pass_key::PassKey;
use std::sync::{
    Arc,
    atomic::{AtomicU8, Ordering},
};

use crate::capabilities::culling::CullMode;
use crate::graph::{
    Access, AccessKind, FrameGraph, GraphError, PassScope, ResourceDescriptor, ResourceId,
    ResourceScope,
};
use crate::synthetic::shadow::{ShadowPrepared, kept::SHEETS};
use crate::visibility::{ARGS_BYTES, VisibilityTarget, casters::CasterCulling};

/// Word index of `instance_count` in an indexed indirect argument record.
const COUNT_WORD: usize = 1;

const IDLE: u8 = 0;
const PENDING: u8 = 1;
const READY: u8 = 2;
const FAILED: u8 = 3;

/// The instances camera culling drew in one submitted frame, read back on
/// the completion path without timestamps. A Direct frame has none.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CullingCounts {
    /// The frame's culling mode, as prepared by the renderer.
    pub mode: CullMode,
    /// Active instance slots the frame tested.
    pub active: u32,
    /// Instances the colour draw drew: the frustum list, or Occlusion's
    /// final list.
    pub drawn: u32,
    /// Occlusion's depth prepass list (last frame's visible set in view).
    /// Zero for Frustum.
    pub prepass: u32,
    /// Instances listed for the Sun's depth layers this frame drew, each
    /// layer's added up. A scene that culls no casters reports none.
    pub casters: u32,
    /// The Sun's depth layers this frame drew. The others still held what they
    /// should.
    pub sun_layers: u32,
}

impl CullingCounts {
    /// Active slots the cull rejected: outside the view or, under Occlusion,
    /// hidden by this frame's depth.
    #[must_use]
    pub fn rejected(&self) -> u32 {
        self.active.saturating_sub(self.drawn)
    }
}

/// What one frame drew with, kept until its counts arrive.
#[derive(Clone, Copy)]
struct CountedDraws {
    mode: CullMode,
    active: u32,
    /// Argument records the frame wrote. Later ones are left from frames that
    /// drew more buckets.
    records: u32,
    /// For each Sun list, how many depth layers the frame drew from it.
    sun_layers: [u32; SHEETS],
}

/// One Sun list that is counted, and how many depth layers are drawn from it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::synthetic) struct CountedSun {
    /// Its place among the caster lists.
    pub(in crate::synthetic) list: usize,
    pub(in crate::synthetic) layers: u32,
}

/// One frame slot's count buffer and its mapping state.
pub(in crate::synthetic) struct CullingStats {
    buffer: wgpu::Buffer,
    /// The camera's lists, which the Sun's follow.
    lists: u64,
    suns: Vec<CountedSun>,
    /// Bytes of each list's argument records: one per bucket on the bucket
    /// route, whose drawn count is their sum.
    args_bytes: u64,
    mapping: Arc<AtomicU8>,
    frame: Option<CountedDraws>,
    /// This frame copies and maps: the buffer was free when it was encoded.
    armed: bool,
}

impl CullingStats {
    pub(in crate::synthetic) fn new(
        device: &wgpu::Device,
        mode: CullMode,
        args_bytes: u64,
        suns: Vec<CountedSun>,
    ) -> Option<Self> {
        let lists = match mode {
            CullMode::Direct => return None,
            CullMode::Frustum => 1,
            CullMode::Occlusion => 2,
        };
        Some(Self {
            buffer: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("camera culling counts"),
                size: (lists + suns.len() as u64) * args_bytes,
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            }),
            lists,
            suns,
            args_bytes,
            mapping: Arc::new(AtomicU8::new(IDLE)),
            frame: None,
            armed: false,
        })
    }
}

impl CullingStats {
    /// Declare the untimed copy of each culling list's argument records,
    /// after the passes that write them. Direct declares nothing.
    pub(in crate::synthetic) fn append(
        graph: &mut FrameGraph,
        lists: &[ResourceId],
        args_bytes: u64,
    ) -> Result<(), GraphError> {
        if lists.is_empty() {
            return Ok(());
        }
        let bytes = u64::try_from(lists.len()).unwrap_or(u64::MAX) * args_bytes;
        let destination = graph.resource(
            ResourceDescriptor::Buffer {
                bytes,
                usage: wgpu::BufferUsages::COPY_DST,
            },
            ResourceScope::Imported { initialized: false },
        )?;
        let mut accesses: Vec<Access> = lists
            .iter()
            .map(|args| Access::new(args.clone(), 0..args_bytes, AccessKind::CopyRead))
            .collect();
        accesses.push(Access::new(destination, 0..bytes, AccessKind::CopyWrite));
        graph.declare(
            PassKey::CullingStats,
            PassBody {
                scope: PassScope::View(1),
                pipeline: None,
                accesses,
                external_side_effect: true,
            },
        );
        Ok(())
    }
}

/// A frame `PreparedSynthetic::submit_counted` recorded, submitted and
/// mapped, holding its target until the counts are taken.
#[must_use = "take the counts, or the next counted frame discards them"]
pub struct CountedFrame<'target> {
    stats: Option<&'target mut CullingStats>,
    submission: wgpu::SubmissionIndex,
}

impl<'target> CountedFrame<'target> {
    pub(super) fn new(
        stats: Option<&'target mut CullingStats>,
        submission: wgpu::SubmissionIndex,
    ) -> Self {
        Self { stats, submission }
    }

    /// The submission to wait on before taking the counts.
    #[must_use]
    pub fn submission(&self) -> &wgpu::SubmissionIndex {
        &self.submission
    }

    /// The frame's counts once the device has been polled past the
    /// submission and the mapping has settled. `None` for Direct, a failed
    /// or still pending mapping, or a frame whose earlier mapping had not
    /// settled when it was armed.
    #[must_use]
    pub fn take(self) -> Option<CullingCounts> {
        self.stats?.take()
    }
}

impl CullingStats {
    pub(super) fn armed(&self) -> bool {
        self.armed
    }

    pub(super) fn copy(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        drawn: &VisibilityTarget,
        prepass: Option<&VisibilityTarget>,
        casters: Option<&CasterCulling>,
    ) {
        if !self.armed {
            // Still mapping an earlier frame, or a capture.
            return;
        }
        let suns = casters.into_iter().flat_map(|casters| {
            self.suns
                .iter()
                .filter_map(move |sun| casters.arguments(sun.list))
        });
        let lists = std::iter::once(drawn)
            .chain(prepass)
            .map(VisibilityTarget::args)
            .chain(suns);
        for (index, args) in (0..).zip(lists) {
            encoder.copy_buffer_to_buffer(
                args,
                0,
                &self.buffer,
                index * self.args_bytes,
                self.args_bytes,
            );
        }
    }

    pub(super) fn arm(&mut self, requested: bool) {
        self.armed = match self.mapping.load(Ordering::Acquire) {
            PENDING => {
                self.frame = None;
                false
            }
            state => {
                if state == READY {
                    self.buffer.unmap();
                }
                self.frame = None;
                self.mapping.store(IDLE, Ordering::Release);
                requested
            }
        };
    }

    pub(super) fn map(
        &mut self,
        mode: CullMode,
        active: u32,
        records: u32,
        shadow: Option<&ShadowPrepared>,
    ) {
        if !std::mem::take(&mut self.armed) {
            return;
        }
        // Every list belongs to the same recording. Snapshot their layer counts
        // under one guard and release it before asking the device to map.
        let mut sun_layers = [0; SHEETS];
        if let Some(shadow) = shadow.filter(|_| !self.suns.is_empty()) {
            let kept = shadow.kept();
            for (count, sun) in sun_layers.iter_mut().zip(&self.suns) {
                if kept.draws(sun.list) {
                    *count = sun.layers;
                }
            }
        }
        self.frame = Some(CountedDraws {
            mode,
            active,
            records,
            sun_layers,
        });
        self.mapping.store(PENDING, Ordering::Release);
        let mapping = Arc::clone(&self.mapping);
        self.buffer
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |result| {
                let state = if result.is_ok() { READY } else { FAILED };
                mapping.store(state, Ordering::Release);
            });
    }

    pub(super) fn take(&mut self) -> Option<CullingCounts> {
        if self.mapping.load(Ordering::Acquire) == PENDING {
            return None;
        }
        let state = self.mapping.swap(IDLE, Ordering::AcqRel);
        let frame = self.frame.take();
        if state != READY {
            return None;
        }
        let stride = usize::try_from(self.args_bytes / ARGS_BYTES).unwrap_or(0);
        let counts = self
            .buffer
            .slice(..)
            .get_mapped_range()
            .ok()
            .and_then(|bytes| {
                let word = |index: usize| {
                    bytes
                        .get(index * 4..index * 4 + 4)
                        .and_then(|word| word.try_into().ok())
                        .map_or(0, u32::from_le_bytes)
                };
                // Each list's records, summed over buckets.
                frame.map(|frame| {
                    let count = |list: usize| {
                        (0..stride.min(frame.records as usize))
                            .map(|record| word((list * stride + record) * 5 + COUNT_WORD))
                            .fold(0_u32, u32::saturating_add)
                    };
                    CullingCounts {
                        mode: frame.mode,
                        active: frame.active,
                        drawn: count(0),
                        prepass: if self.lists > 1 { count(1) } else { 0 },
                        casters: (self.lists..)
                            .zip(frame.sun_layers)
                            .take(self.suns.len())
                            .map(|(at, layers)| {
                                count(usize::try_from(at).unwrap_or(0)).saturating_mul(layers)
                            })
                            .fold(0, u32::saturating_add),
                        sun_layers: frame.sun_layers.iter().sum(),
                    }
                })
            });
        self.buffer.unmap();
        counts
    }
}

/// Test hooks for a mapping callback that has not arrived.
#[cfg(test)]
mod hooks {
    use super::{AtomicU8, IDLE, Ordering, PENDING};
    use crate::synthetic::OffscreenTarget;
    use std::sync::Arc;

    impl OffscreenTarget {
        /// Hide this slot's real mapping state behind a pending one, and
        /// return the state the real callback writes.
        pub(crate) fn defer_culling_mapping(&mut self) -> Option<Arc<AtomicU8>> {
            let stats = self.culling_stats.as_mut()?;
            Some(std::mem::replace(
                &mut stats.mapping,
                Arc::new(AtomicU8::new(PENDING)),
            ))
        }

        /// Make a deferred mapping's real state visible to the host.
        pub(crate) fn reveal_culling_mapping(&mut self, real: &AtomicU8) {
            if let Some(stats) = self.culling_stats.as_mut() {
                stats
                    .mapping
                    .store(real.load(Ordering::Acquire), Ordering::Release);
            }
        }

        /// Whether a deferred mapping's real callback has not arrived yet.
        pub(crate) fn culling_mapping_pending(real: &AtomicU8) -> bool {
            real.load(Ordering::Acquire) == PENDING
        }

        /// Hold this slot's count buffer as if its mapping were pending.
        pub(crate) fn stall_culling_stats(&mut self, stalled: bool) {
            if let Some(stats) = self.culling_stats.as_mut() {
                let state = if stalled { PENDING } else { IDLE };
                stats.mapping.store(state, Ordering::Release);
            }
        }
    }
}
