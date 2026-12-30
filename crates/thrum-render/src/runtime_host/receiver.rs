//! Keep the proposed Sun-path layout apart from the one fitted to the live
//! renderer. A rejected camera, compilation or mesh transfer leaves the
//! previous binding installed and the same request available for retry.

use crate::sun_path::SunPathProvider;
use std::sync::Arc;
#[cfg(not(thrum_flat))]
use {
    super::renderer::PreparedRenderer,
    crate::{
        error::frame::FrameError,
        solid::Solid,
        synthetic::{FrameLighting, PreparedSynthetic, SyntheticScene},
    },
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Repreparation {
    Ready,
    Draining,
    Restoring,
}

#[derive(Default)]
pub(crate) struct ReceiverPreparation {
    requested: Option<Proposal>,
    #[cfg(all(target_arch = "wasm32", not(thrum_flat)))]
    pending: Option<Pending>,
}

struct Proposal {
    owner: Arc<()>,
    provider: SunPathProvider,
}

#[cfg(not(thrum_flat))]
pub(crate) struct Receiver(Solid<PreparedSynthetic>);

// Browser validation scopes resolve on a later event-loop turn.
#[cfg(all(target_arch = "wasm32", not(thrum_flat)))]
type Pending = std::pin::Pin<Box<dyn Future<Output = Result<Receiver, FrameError>>>>;

impl ReceiverPreparation {
    pub(crate) fn stage(
        &mut self,
        owner: &mut Arc<()>,
        active: Option<SunPathProvider>,
        change: impl FnOnce(Option<&mut SunPathProvider>),
    ) {
        let mut provider = self
            .requested
            .take()
            .filter(|proposal| Arc::ptr_eq(&proposal.owner, owner))
            .map(|proposal| proposal.provider)
            .or(active);
        // Detach old extent and visual preparations even on a failed feature rebuild.
        *owner = Arc::new(());
        change(provider.as_mut());
        self.requested = provider
            .filter(|value| Some(*value) != active)
            .map(|provider| Proposal {
                owner: Arc::clone(owner),
                provider,
            });
    }

    pub(crate) fn needs_build(&self) -> bool {
        self.requested.is_some()
    }

    #[cfg(all(target_arch = "wasm32", not(thrum_flat)))]
    pub(crate) fn waiting(&mut self, owner: &Arc<()>) -> bool {
        if self
            .requested
            .as_ref()
            .is_some_and(|request| !Arc::ptr_eq(owner, &request.owner))
        {
            *self = Self::default();
        }
        self.pending.is_some()
    }

    #[cfg(all(target_arch = "wasm32", not(thrum_flat)))]
    pub(crate) fn poll(&mut self) -> Result<Option<Receiver>, FrameError> {
        let mut context = std::task::Context::from_waker(std::task::Waker::noop());
        let Some(pending) = self.pending.as_mut() else {
            return Ok(None);
        };
        if let std::task::Poll::Ready(result) = pending.as_mut().poll(&mut context) {
            self.pending = None;
            return result.map(Some);
        }
        Ok(None)
    }
}

#[cfg(not(thrum_flat))]
impl ReceiverPreparation {
    /// Build a complete receiver on the active device. The native caller waits
    /// here. The browser polls the same build from its next animation frame.
    pub(crate) fn prepare(
        &mut self,
        prepared: &PreparedRenderer,
        recipe: &SyntheticScene,
        queue: &wgpu::Queue,
        lighting: FrameLighting,
    ) -> Result<Option<Receiver>, FrameError> {
        let previous = prepared.require_3d()?;
        let capabilities = previous.capabilities().clone();
        let selection = previous.ray_structure_selection();
        let exposure = previous.fallback_exposure();
        let mut scene = recipe.clone();
        let queue = queue.clone();
        scene.sun_path = Some(self.requested.as_ref().expect("changed receiver").provider);
        #[cfg(not(target_arch = "wasm32"))]
        let retained = previous.retained_ray_meshes();
        #[cfg(target_arch = "wasm32")]
        let retained = None;
        let build = Box::pin(async move {
            PreparedSynthetic::prepare_host_candidate(
                &capabilities,
                &queue,
                &scene,
                lighting,
                exposure,
                retained,
                selection,
            )
            .await
            .map(|next| Receiver(Solid::new(next)))
            .map_err(|error| FrameError::gpu("Sun-path lighting layout", error))
        });
        #[cfg(not(target_arch = "wasm32"))]
        {
            pollster::block_on(build).map(Some)
        }
        #[cfg(target_arch = "wasm32")]
        {
            self.pending = Some(build);
            Ok(None)
        }
    }

    pub(crate) fn commit(
        &mut self,
        Receiver(mut next): Receiver,
        current: &mut PreparedRenderer,
        queue: &wgpu::Queue,
    ) -> Result<(PreparedRenderer, SunPathProvider), FrameError> {
        let previous = current.require_3d_mut()?;
        next.interface_inputs.clone_from(&previous.interface_inputs);
        next.inherit_submitted_view(previous);
        #[cfg(not(target_arch = "wasm32"))]
        if next
            .stage_mesh_rows(previous, queue)
            .map_err(|error| FrameError::gpu("Sun-path mesh rows", error))?
        {
            next.commit_mesh_rows(previous);
        }
        #[cfg(target_arch = "wasm32")]
        let _ = queue;
        let binding = self.requested.take().expect("prepared receiver");
        Ok((PreparedRenderer::ThreeD(next), binding.provider))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_a_retry_of_the_same_installation_keeps_a_proposed_provider() {
        let mut build = ReceiverPreparation::default();
        let active = SunPathProvider::new("optical", 16, 4);
        let mut owner = Arc::new(());
        build.stage(&mut owner, Some(active), |slot| {
            *slot.unwrap() = active.disabled();
        });
        assert!(build.needs_build());
        build.stage(&mut owner, Some(active), |slot| {
            assert_eq!(slot.as_deref(), Some(&active.disabled()));
        });
        assert!(build.needs_build());
        owner = Arc::new(());
        build.stage(&mut owner, Some(active), |slot| {
            assert_eq!(slot.as_deref(), Some(&active));
        });
        assert!(!build.needs_build());
    }
}
