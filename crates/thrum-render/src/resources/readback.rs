//! Bounded asynchronous readback of an offscreen target's display output.

use std::sync::mpsc::{self, Receiver, TryRecvError};

use crate::{error::RenderError, records::EXPOSURE_SAMPLE_BYTES};
mod layout;
pub(crate) use layout::CaptureLayout;
pub use layout::{CaptureLimits, CaptureSource};
mod depth_plane;
use depth_plane::DepthReadback;
pub(crate) use depth_plane::RasterCamera;
pub use depth_plane::{DepthPlane, SurfacePoint};
mod copy_timing;
pub(crate) use copy_timing::CopyTiming;

/// One bounded asynchronous raw pixel readback slot, reusable after collection.
/// The prepared source determines the stored format and bytes per pixel.
pub struct PixelReadback {
    layout: CaptureLayout,
    exposure_words: Option<[u32; 8]>,
    has_exposure: bool,
    buffer: wgpu::Buffer,
    generation: u64,
    copy_timing: Option<CopyTiming>,
    copy_timing_requested: bool,
    resolving_copy_timing: bool,
    pending: Option<Receiver<Result<(), wgpu::BufferAsyncError>>>,
    /// Where the same submission's depth goes, when the capture asked for it.
    depth: Option<DepthReadback>,
}
impl PixelReadback {
    pub(crate) fn check(&self, generation: u64, layout: CaptureLayout) -> Result<(), RenderError> {
        if self.pending.is_some() {
            return Err(RenderError::Readback);
        }
        if self.generation != generation || self.layout != layout {
            return Err(RenderError::StaleTarget);
        }
        Ok(())
    }

    pub(crate) fn attach_timer(&mut self, timer: Option<CopyTiming>) {
        self.copy_timing = timer;
    }

    pub(crate) fn take_timer(&mut self) -> Option<CopyTiming> {
        self.copy_timing.take()
    }

    /// Copy the submission's opaque depth beside its pixels.
    pub(crate) fn with_depth(mut self, device: &wgpu::Device, extent: [u32; 2]) -> Self {
        self.depth = Some(DepthReadback::new(device, extent));
        self
    }

    pub(crate) fn depth_buffer(&self) -> Option<wgpu::Buffer> {
        self.depth.as_ref().map(|depth| depth.buffer.clone())
    }

    pub(crate) fn depth_recorded(
        &mut self,
        encoder: &wgpu::CommandEncoder,
        drawn: [u32; 2],
        camera: RasterCamera,
    ) {
        if let Some(depth) = &mut self.depth {
            depth.recorded(encoder, drawn, camera);
        }
    }

    /// The submission's depth, once: ready when its pixels are, or soon after.
    pub(crate) fn try_collect_depth(
        &mut self,
    ) -> Result<std::task::Poll<Option<DepthPlane>>, RenderError> {
        match &mut self.depth {
            None => Ok(std::task::Poll::Ready(None)),
            Some(depth) => Ok(depth
                .try_collect()?
                .map_or(std::task::Poll::Pending, |plane| {
                    std::task::Poll::Ready(Some(plane))
                })),
        }
    }

    pub(crate) fn exposure_gpu_words(&self) -> Option<[u32; 8]> {
        self.exposure_words
    }

    pub(crate) fn set_copy_timing_requested(&mut self, requested: bool) {
        self.copy_timing_requested = requested;
    }

    pub(crate) fn cancel_unsubmitted(&mut self) {
        // The caller has dropped the unsubmitted encoder. Its deferred map
        // action never ran, so there is no GPU mapping to unmap or wait for.
        self.pending = None;
        if let Some(depth) = &mut self.depth {
            depth.cancel();
        }
        if let Some(timer) = &mut self.copy_timing {
            let _ = timer.timings.cancel_unsubmitted(self.generation);
        }
    }
    pub(crate) fn copy_texture(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        texture: &wgpu::Texture,
        exposure: Option<&wgpu::Buffer>,
    ) -> Result<(), RenderError> {
        if self.layout.extent() != [texture.width(), texture.height()] {
            return Err(RenderError::TargetExtent);
        }
        let mut timer = self
            .copy_timing
            .as_mut()
            .filter(|_| self.copy_timing_requested);
        if let Some(timer) = &mut timer {
            timer.marker(self.generation, encoder, &self.buffer, false)?;
        }
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &self.buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(self.layout.row_bytes()),
                    rows_per_image: Some(self.layout.extent()[1]),
                },
            },
            wgpu::Extent3d {
                width: self.layout.extent()[0],
                height: self.layout.extent()[1],
                depth_or_array_layers: 1,
            },
        );
        let pixel_bytes = u64::from(self.layout.row_bytes()) * u64::from(self.layout.extent()[1]);
        self.has_exposure = exposure.is_some();
        if let Some(exposure) = exposure {
            encoder.copy_buffer_to_buffer(
                exposure,
                0,
                &self.buffer,
                pixel_bytes,
                EXPOSURE_SAMPLE_BYTES,
            );
        } else {
            encoder.clear_buffer(&self.buffer, pixel_bytes, Some(EXPOSURE_SAMPLE_BYTES));
        }
        if let Some(timer) = timer {
            timer.marker(self.generation, encoder, &self.buffer, true)?;
        }
        let (send, receive) = mpsc::channel();
        encoder.map_buffer_on_submit(&self.buffer, wgpu::MapMode::Read, .., move |result| {
            let _ = send.send(result);
        });
        self.pending = Some(receive);
        Ok(())
    }

    pub(crate) fn new(
        device: &wgpu::Device,
        generation: u64,
        layout: CaptureLayout,
        label: &str,
    ) -> Self {
        Self {
            layout,
            exposure_words: None,
            has_exposure: false,
            buffer: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: layout.staging_bytes(),
                usage: wgpu::BufferUsages::COPY_DST
                    | wgpu::BufferUsages::MAP_READ
                    | if device
                        .features()
                        .contains(wgpu::Features::MAPPABLE_PRIMARY_BUFFERS)
                    {
                        wgpu::BufferUsages::COPY_SRC
                    } else {
                        wgpu::BufferUsages::empty()
                    },
                mapped_at_creation: false,
            }),
            generation,
            pending: None,
            depth: None,
            copy_timing: None,
            copy_timing_requested: false,
            resolving_copy_timing: false,
        }
    }
    pub(crate) fn finish_copy_timing(
        &mut self,
        encoder: &wgpu::CommandEncoder,
    ) -> Result<(), RenderError> {
        if self.copy_timing_requested
            && let Some(timer) = &mut self.copy_timing
        {
            timer.timings.finish_render(self.generation, encoder)?;
        }
        self.resolving_copy_timing = false;
        Ok(())
    }
    pub(crate) fn copy_timing_ready_to_resolve(&self) -> bool {
        self.copy_timing_requested
            && !self.resolving_copy_timing
            && self
                .copy_timing
                .as_ref()
                .is_some_and(|timer| timer.timings.ready_to_resolve())
    }
    pub(crate) fn resolve_copy_timing(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
    ) -> Result<(), RenderError> {
        if self.copy_timing_ready_to_resolve() {
            self.resolving_copy_timing = self
                .copy_timing
                .as_mut()
                .expect("ready timer")
                .timings
                .resolve_if_ready(self.generation, encoder)?;
        }
        Ok(())
    }
    pub(crate) fn copy_duration(&mut self) -> Result<std::task::Poll<Option<f64>>, RenderError> {
        let Some(timer) = self
            .copy_timing
            .as_mut()
            .filter(|_| self.copy_timing_requested)
        else {
            return Ok(std::task::Poll::Ready(None));
        };
        Ok(timer.collect(self.generation)?.map(Some))
    }
    /// Nonblocking collection, removing row padding. The caller polls the device.
    /// # Errors
    /// Refuses stale generations, failed mapping or a disconnected completion callback.
    pub fn try_collect(&mut self, generation: u64) -> Result<Option<Vec<u8>>, RenderError> {
        let mut pixels = Vec::new();
        self.try_collect_into(generation, &mut pixels)
            .map(|ready| ready.then_some(pixels))
    }

    pub(crate) fn try_collect_into(
        &mut self,
        generation: u64,
        pixels: &mut Vec<u8>,
    ) -> Result<bool, RenderError> {
        if self.generation != generation {
            return Err(RenderError::StaleTarget);
        }
        let Some(pending) = &self.pending else {
            return Ok(false);
        };
        match pending.try_recv() {
            Err(TryRecvError::Empty) => return Ok(false),
            Err(TryRecvError::Disconnected) | Ok(Err(_)) => {
                self.pending = None;
                return Err(RenderError::Readback);
            }
            Ok(Ok(())) => {}
        }
        self.pending = None;
        let mapped = self
            .buffer
            .slice(..)
            .get_mapped_range()
            .map_err(|_| RenderError::Readback)?;
        pixels.clear();
        pixels.reserve(
            self.layout.extent()[0] as usize
                * self.layout.extent()[1] as usize
                * self.layout.source().bytes_per_pixel() as usize,
        );
        let pixel_bytes = self.layout.row_bytes() as usize * self.layout.extent()[1] as usize;
        self.exposure_words = self.has_exposure.then(|| {
            std::array::from_fn(|index| {
                let offset = pixel_bytes + index * 4;
                u32::from_le_bytes(
                    mapped[offset..offset + 4]
                        .try_into()
                        .expect("complete exposure word"),
                )
            })
        });
        for row in mapped[..pixel_bytes].chunks_exact(self.layout.row_bytes() as usize) {
            pixels.extend_from_slice(
                &row[..self.layout.extent()[0] as usize
                    * self.layout.source().bytes_per_pixel() as usize],
            );
        }
        drop(mapped);
        self.buffer.unmap();
        Ok(true)
    }
}

#[cfg(test)]
mod tests;
