//! Replace a scene while preserving the surface and render owner.

use std::{
    sync::{Arc, atomic::Ordering},
    time::Instant,
};

use thrum_render::{present::SurfaceProfile, runtime::staging::PreparedScene};

use super::{
    ForegroundLease, InlineLifecycle, MobileGame, Owner, PrepareGpu, SceneReady, SceneRequest,
};

impl<G: MobileGame> Owner<G> {
    pub(super) fn replace_scene(
        &mut self,
        request: &SceneRequest,
    ) -> Result<Option<SceneReady<G>>, String> {
        let gpu = self
            .gpu
            .as_mut()
            .ok_or("iOS render owner is not prepared")?;
        let background = || self.signals.background.load(Ordering::Acquire);
        let epoch = self.lease.epoch();
        let extent = self.lease.observed_extent();
        if background() || extent.contains(&0) || gpu.destroyed || gpu.watch.is_lost() {
            return Ok(None);
        }
        gpu.request_epoch.store(epoch, Ordering::Release);
        // The last scene's GPU packets must retire before its host goes away.
        let retired = gpu.host.poll_completed();
        if gpu.watch.is_lost() {
            return Ok(None);
        }
        retired.map_err(|error| error.to_string())?;
        if gpu.host.pending_frames() != 0 {
            return Ok(None);
        }
        let origin = Instant::now();
        // A vetoed preparation must not leave its pending uploads in the
        // live scene. Only a published candidate can resume them.
        let capabilities = gpu
            .host
            .device_capabilities()
            .clone()
            .with_submission_lease(ForegroundLease {
                lease: Arc::clone(&self.lease),
                request_epoch: Arc::clone(&gpu.request_epoch),
                background: Arc::clone(&self.signals.background),
            });
        let candidate = pollster::block_on(gpu.host.prepare_replacement::<crate::GameError, _>(
            request.footprint.at(extent),
            async |site| {
                let prepared = self
                    .game
                    .prepare(
                        PrepareGpu {
                            device: site.device,
                            queue: site.queue,
                            capabilities: &capabilities,
                            surface: SurfaceProfile {
                                format: gpu.format,
                                extent,
                            },
                        },
                        origin,
                        crate::ios::notify_world,
                        Some(request.clone()),
                        self.diagnostics,
                    )
                    .await?;
                let (host, presentation, ready) = SceneReady::split(prepared, origin);
                Ok((host, (presentation, ready)))
            },
        ));
        if background() || gpu.watch.is_lost() || !self.lease.is_current(epoch) {
            if let Ok(proposal) = candidate {
                proposal.cancel().map_err(|error| error.to_string())?;
            }
            return Ok(None);
        }
        // Only publication holds the lease. A refused or interrupted preparation
        // drops its resources before the previous scene's targets are restored.
        let mut candidate = Some(candidate.map_err(|error| error.to_string())?);
        let installed = self.lease.section(epoch, |_| {
            if background() || gpu.watch.is_lost() {
                return None;
            }
            candidate.take().map(PreparedScene::install)
        });
        let Some(Some((mut previous, (presentation, ready)))) = installed else {
            if let Some(proposal) = candidate {
                proposal.cancel().map_err(|error| error.to_string())?;
            }
            return Ok(None);
        };
        drop(candidate);
        gpu.host_extent = extent;
        gpu.presentation = presentation;
        gpu.inline_lifecycle = InlineLifecycle::default();
        if let Err(error) = self
            .capture
            .cancel(&mut previous, &self.signals, "scene replaced")
        {
            self.capture.failed(&mut previous, &self.signals, &error);
        }
        self.origin = origin;
        Ok(Some(ready))
    }
}
