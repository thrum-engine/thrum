//! Read GPU buffers and textures back to the CPU in a test, with one bounded wait.
//!
//! [`buffer`] and [`texture`] submit their own copy. A test that must read inside the encoder under test appends
//! the copy with [`Readback::buffer`] or [`Readback::texture`], submits that encoder itself, and passes the
//! submission to [`Readback::wait`]. Texture bytes come back tightly packed, without the copy's row padding.

use std::ops::{Bound, Range, RangeBounds};
use std::time::Duration;

/// The longest a readback waits for its submission before the test fails.
pub const WAIT: Duration = Duration::from_secs(120);

/// One mip level of a texture: all of its array layers or depth slices, or one of them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mip {
    /// Mip level.
    pub level: u32,
    /// One array layer, or one depth slice of a 3D texture; `None` reads them all.
    pub layer: Option<u32>,
}

impl Mip {
    /// Every layer or slice of one mip level.
    #[must_use]
    pub const fn level(level: u32) -> Self {
        Self { level, layer: None }
    }

    /// One layer or depth slice of one mip level.
    #[must_use]
    pub const fn layer(level: u32, layer: u32) -> Self {
        Self {
            level,
            layer: Some(layer),
        }
    }
}

/// How the staging buffer's rows map to the packed bytes returned.
#[derive(Clone, Copy, Debug)]
struct Rows {
    /// Bytes of one row of blocks, as returned.
    packed: usize,
    /// Bytes of one row in the staging buffer.
    padded: usize,
    /// Rows of blocks across every image read.
    count: usize,
}

/// A copy appended to an encoder, read once that encoder's submission completes.
#[must_use = "a readback reads nothing until it is waited on"]
pub struct Readback {
    staging: wgpu::Buffer,
    rows: Rows,
    /// The packed bytes to return, a range of the whole read.
    bytes: Range<usize>,
    /// Bytes skipped at the start of the staging buffer, for a buffer range that starts unaligned.
    lead: usize,
}

/// A submitted copy whose map callback was attached to its command encoder.
/// Keep the completion token and callback together until its bytes are read.
#[must_use = "wait for the submitted copy before reusing its staging buffer"]
pub struct Submitted {
    copy: Readback,
    submission: wgpu::SubmissionIndex,
    mapped: std::sync::mpsc::Receiver<Result<(), wgpu::BufferAsyncError>>,
}

impl Submitted {
    /// The submission that includes this copy.
    #[must_use]
    pub fn index(&self) -> &wgpu::SubmissionIndex {
        &self.submission
    }

    /// Wait for the submission and its map callback with the caller's timeout for each.
    ///
    /// # Panics
    /// Fails if either wait expires or the device or map reports an error.
    #[must_use]
    pub fn wait(self, device: &wgpu::Device, timeout: Duration) -> Vec<u8> {
        device
            .poll(wgpu::PollType::Wait {
                submission_index: Some(self.submission),
                timeout: Some(timeout),
            })
            .expect("readback submission");
        self.mapped
            .recv_timeout(timeout)
            .expect("readback callback")
            .expect("readback map");
        self.copy.packed_bytes()
    }

    /// Drive callbacks under the caller's watchdog, keeping its operation and frame identity.
    ///
    /// # Panics
    /// Fails on device or mapping failure, or if the producer disconnects.
    #[cfg(not(target_arch = "wasm32"))]
    #[must_use]
    pub fn wait_pending(self, device: &wgpu::Device, pending: super::progress::Pending) -> Vec<u8> {
        pending.mapped(device, self.mapped);
        self.copy.packed_bytes()
    }
}

fn bounds(range: &impl RangeBounds<u64>, len: u64) -> Range<u64> {
    let start = match range.start_bound() {
        Bound::Included(&start) => start,
        Bound::Excluded(&start) => start + 1,
        Bound::Unbounded => 0,
    };
    let end = match range.end_bound() {
        Bound::Included(&end) => end + 1,
        Bound::Excluded(&end) => end,
        Bound::Unbounded => len,
    };
    assert!(
        start <= end && end <= len,
        "readback range {start}..{end} outside {len} bytes"
    );
    start..end
}

fn usize_from(value: u64) -> usize {
    usize::try_from(value).expect("readback size fits in memory")
}

fn staging(device: &wgpu::Device, size: u64) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("test readback"),
        size: size.max(wgpu::COPY_BUFFER_ALIGNMENT),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    })
}

impl Readback {
    /// Read all bytes of an existing `MAP_READ` staging buffer. The caller has already
    /// encoded the copy. This retains a handle to the same allocation and unmaps it for reuse.
    pub fn staged(buffer: &wgpu::Buffer) -> Self {
        let len = usize_from(buffer.size());
        Self::contiguous(buffer.clone(), len, 0)
    }

    fn contiguous(staging: wgpu::Buffer, len: usize, lead: usize) -> Self {
        Self {
            staging,
            rows: Rows {
                packed: len,
                padded: len,
                count: 1,
            },
            bytes: 0..len,
            lead,
        }
    }

    /// Append a copy of `range` of `buffer`, which needs `COPY_SRC`, to `encoder`.
    ///
    /// # Panics
    /// Fails if `range` lies outside the buffer.
    pub fn buffer(
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        buffer: &wgpu::Buffer,
        range: impl RangeBounds<u64>,
    ) -> Self {
        let range = bounds(&range, buffer.size());
        // Copies start and end on the copy alignment; the extra bytes are dropped on return.
        let align = wgpu::COPY_BUFFER_ALIGNMENT;
        let start = range.start / align * align;
        let end = range.end.div_ceil(align) * align;
        let staging = staging(device, end - start);
        if end > start {
            encoder.copy_buffer_to_buffer(buffer, start, &staging, 0, end - start);
        }
        Self::contiguous(
            staging,
            usize_from(range.end - range.start),
            usize_from(range.start - start),
        )
    }

    /// Append a copy of one mip, or one layer of it, of a 2D, 3D or array `texture`, which needs `COPY_SRC`,
    /// to `encoder`. `range` selects bytes of the packed read: rows of blocks, then layers or slices.
    ///
    /// # Panics
    /// Fails if the mip or layer is outside the texture, the format has no single copyable aspect, or `range`
    /// lies outside the packed bytes.
    pub fn texture(
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        texture: &wgpu::Texture,
        mip: Mip,
        range: impl RangeBounds<u64>,
    ) -> Self {
        let format = texture.format();
        assert!(
            mip.level < texture.mip_level_count(),
            "mip {} of a {}-level texture",
            mip.level,
            texture.mip_level_count()
        );
        let size = texture
            .size()
            .mip_level_size(mip.level, texture.dimension())
            .physical_size(format);
        let layers = size.depth_or_array_layers;
        let (first, layer_count) = match mip.layer {
            Some(layer) => {
                assert!(
                    layer < layers,
                    "layer {layer} of {layers} at mip {}",
                    mip.level
                );
                (layer, 1)
            }
            None => (0, layers),
        };
        let block_bytes = format
            .block_copy_size(None)
            .expect("readback reads a format with one copyable aspect");
        let (block_width, block_height) = format.block_dimensions();
        let packed = size.width / block_width * block_bytes;
        let padded = packed.next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let rows_per_image = size.height / block_height;
        let count = rows_per_image * layer_count;
        let staging = staging(device, u64::from(padded) * u64::from(count));
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture,
                mip_level: mip.level,
                origin: wgpu::Origin3d {
                    x: 0,
                    y: 0,
                    z: first,
                },
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &staging,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded),
                    rows_per_image: Some(rows_per_image),
                },
            },
            wgpu::Extent3d {
                depth_or_array_layers: layer_count,
                ..size
            },
        );
        let rows = Rows {
            packed: packed as usize,
            padded: padded as usize,
            count: count as usize,
        };
        let total = (rows.packed * rows.count) as u64;
        let bytes = bounds(&range, total);
        Self {
            staging,
            rows,
            bytes: usize_from(bytes.start)..usize_from(bytes.end),
            lead: 0,
        }
    }

    /// Attach the map to the encoder holding this copy and submit it. Use this when
    /// the test observes publication and copy completion on the same queue.
    pub fn submit(self, queue: &wgpu::Queue, encoder: wgpu::CommandEncoder) -> Submitted {
        let (send, mapped) = std::sync::mpsc::channel();
        encoder.map_buffer_on_submit(&self.staging, wgpu::MapMode::Read, .., move |result| {
            drop(send.send(result));
        });
        let submission = queue.submit([encoder.finish()]);
        Submitted {
            copy: self,
            submission,
            mapped,
        }
    }

    /// Wait at most [`WAIT`] for `submission`, the one holding this copy, and return the packed bytes.
    ///
    /// # Panics
    /// Fails if the submission does not complete within [`WAIT`] or the staging buffer cannot be mapped.
    #[must_use]
    pub fn wait(self, device: &wgpu::Device, submission: wgpu::SubmissionIndex) -> Vec<u8> {
        let (send, receive) = std::sync::mpsc::channel();
        self.staging
            .map_async(wgpu::MapMode::Read, .., move |result| {
                send.send(result)
                    .expect("readback waits for its map callback");
            });
        if let Err(error) = device.poll(wgpu::PollType::Wait {
            submission_index: Some(submission),
            timeout: Some(WAIT),
        }) {
            panic!("readback submission did not complete within {WAIT:?}: {error}");
        }
        let mapped = receive
            .try_recv()
            .or_else(|_| {
                // The submission is done; one more poll runs a map callback the wait left queued.
                device
                    .poll(wgpu::PollType::Poll)
                    .expect("poll after readback submission");
                receive.try_recv()
            })
            .expect("readback map callback after its submission completed");
        mapped.expect("readback staging buffer mapped");
        self.packed_bytes()
    }

    /// Read an already submitted copy without blocking the event loop that runs its map callback.
    /// The caller supplies a monotonic clock and a timer to await between polls. The timeout starts
    /// after registration. A result delivered during the last suspension still wins.
    ///
    /// # Panics
    /// Fails if polling or mapping fails, the callback disconnects or the timeout expires.
    pub async fn wait_async<I, F>(
        self,
        device: &wgpu::Device,
        timeout: Duration,
        now: impl Fn() -> I,
        pause: impl FnMut() -> F,
    ) -> Vec<u8>
    where
        I: Ord + std::ops::Add<Duration, Output = I>,
        F: Future<Output = ()>,
    {
        let (tx, rx) = std::sync::mpsc::channel();
        self.staging
            .map_async(wgpu::MapMode::Read, .., move |result| {
                tx.send(result).expect("map caller");
            });
        let deadline = now() + timeout;
        crate::wait::until_async("map timed out", deadline, now, pause, || {
            device.poll(wgpu::PollType::Poll).expect("poll map");
            match rx.try_recv() {
                Ok(result) => {
                    result.expect("map");
                    Some(())
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => None,
                Err(error) => panic!("map callback: {error}"),
            }
        })
        .await;
        self.packed_bytes()
    }

    /// Drive callbacks for this staging buffer's own copy, guarded by its submission identity.
    ///
    /// # Panics
    /// Panics on device polling or mapping failure, or if the producer disconnects.
    #[cfg(not(target_arch = "wasm32"))]
    #[must_use]
    pub fn wait_pending(
        self,
        device: &wgpu::Device,
        submission: &wgpu::SubmissionIndex,
        operation: &'static str,
    ) -> Vec<u8> {
        let pending = super::progress::Pending::new(operation, format_args!("copy {submission:?}"));
        let (send, receive) = std::sync::mpsc::channel();
        self.staging
            .map_async(wgpu::MapMode::Read, .., move |result| {
                drop(send.send(result));
            });
        pending.mapped(device, receive);
        self.packed_bytes()
    }

    fn packed_bytes(self) -> Vec<u8> {
        let view = self
            .staging
            .get_mapped_range(..)
            .expect("readback staging range");
        let Rows {
            packed,
            padded,
            count,
        } = self.rows;
        let mut out = Vec::with_capacity(self.bytes.len());
        // Walk only the rows that hold the requested bytes.
        let first = self.bytes.start / packed.max(1);
        for row in first..count {
            let row_start = row * packed;
            if row_start >= self.bytes.end {
                break;
            }
            let from = self.bytes.start.max(row_start) - row_start;
            let to = self.bytes.end.min(row_start + packed) - row_start;
            let base = self.lead + row * padded;
            out.extend_from_slice(&view[base + from..base + to]);
        }
        drop(view);
        self.staging.unmap();
        out
    }
}

/// Map a test's already-submitted staging buffer without polling or waiting.
/// Call this from the submission callback when the test needs to observe the
/// asynchronous delivery path. The buffer is unmapped before `publish` runs.
/// A cancelled or failed map delivers `None`.
pub fn map_submitted_buffer(
    staging: &wgpu::Buffer,
    publish: impl FnOnce(Option<Vec<u8>>) + wgpu::WasmNotSend + 'static,
) {
    let buffer = staging.clone();
    staging.map_async(wgpu::MapMode::Read, .., move |result| {
        let bytes = if result.is_ok() {
            let bytes = buffer
                .get_mapped_range(..)
                .ok()
                .map(|mapped| mapped.to_vec());
            buffer.unmap();
            bytes
        } else {
            None
        };
        publish(bytes);
    });
}

/// Read `range` of `buffer`, which needs `COPY_SRC`, on a submission of its own.
///
/// # Panics
/// As [`Readback::buffer`] and [`Readback::wait`].
#[must_use]
pub fn buffer(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    buffer: &wgpu::Buffer,
    range: impl RangeBounds<u64>,
) -> Vec<u8> {
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("test readback"),
    });
    let readback = Readback::buffer(device, &mut encoder, buffer, range);
    let submission = queue.submit([encoder.finish()]);
    readback.wait(device, submission)
}

/// Read one mip, or one layer of it, of `texture`, which needs `COPY_SRC`, on a submission of its own.
/// `range` selects bytes of the packed read.
///
/// # Panics
/// As [`Readback::texture`] and [`Readback::wait`].
#[must_use]
pub fn texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
    mip: Mip,
    range: impl RangeBounds<u64>,
) -> Vec<u8> {
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("test readback"),
    });
    let readback = Readback::texture(device, &mut encoder, texture, mip, range);
    let submission = queue.submit([encoder.finish()]);
    readback.wait(device, submission)
}

#[cfg(test)]
mod tests;
