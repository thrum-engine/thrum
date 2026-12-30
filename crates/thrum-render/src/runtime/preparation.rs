//! Publish prepared scenes against the current frame owner. A contribution
//! being staged may be held by the caller or already attached to this world.

use crate::runtime_host::{prepare::ScenePublication, targets::Destination};
#[cfg(not(target_arch = "wasm32"))]
use crate::{
    capabilities::RayStructureSelection,
    contribution::{ContributionPasses, FeatureEntry},
    error::frame::FrameError,
    runtime_host::prepare::{
        PreparedScene, ScenePublicationTarget, SceneTransition, TransitionInputs,
        is_candidate_transition, prepare_3d_transition, prepare_scene, rebuild_3d_contribution,
        refusal, validate_attempt,
    },
};

impl<W: super::FrameWorld, V: super::SceneSource<W::Page>> super::RenderWorld<W, V> {
    /// What this host's pictures are shown on.
    pub(super) fn destination(&self) -> Destination {
        self.presenter.as_ref().into()
    }
}

impl<W: super::FrameWorld, V: super::SceneSource<W::Page>> super::RenderWorld<W, V> {
    /// Install a validated replacement. Returns whether its contribution was already prepared.
    pub(super) fn install_scene_publication(&mut self, publication: ScenePublication) -> bool {
        match publication {
            ScenePublication::Legacy(scene, view) => {
                self.install_prepared_for_display(scene.prepared);
                self.discard_split();
                self.active.slots = scene.slots;
                if let Some(view) = view {
                    *self.scene.view_for_commit() = view;
                }
                false
            }
            #[cfg(not(target_arch = "wasm32"))]
            ScenePublication::Candidate(staged) => {
                let contribution_prepared = staged.includes_contribution();
                self.commit_3d_transition(staged, || true);
                contribution_prepared
            }
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl<W: super::FrameWorld, V: super::SceneSource<W::Page>> super::RenderWorld<W, V> {
    pub(super) fn stage_attached_3d_transition(
        &mut self,
        selection: RayStructureSelection,
        detached: Option<PreparedScene>,
        inputs: TransitionInputs<'_>,
    ) -> Result<SceneTransition, FrameError> {
        let contribution = self.contribution.take();
        let result = self.stage_3d_transition(selection, detached, inputs, contribution.as_deref());
        self.contribution = contribution;
        result
    }

    pub(super) fn commit_3d_transition(
        &mut self,
        staged: SceneTransition,
        current: impl FnOnce() -> bool,
    ) -> bool {
        let mut contribution = self.contribution.take();
        let committed = self.commit_with(staged, current, contribution.as_deref_mut());
        self.contribution = contribution;
        committed
    }

    /// Commit a transition whose contribution the host does not hold.
    fn commit_with(
        &mut self,
        staged: SceneTransition,
        current: impl FnOnce() -> bool,
        contribution: Option<&mut dyn FeatureEntry>,
    ) -> bool {
        if self.prepared.three_d().is_none() || staged.scene.prepared.three_d().is_none() {
            return false;
        }
        let refusal = staged.refusal();
        let committed = staged.commit(
            ScenePublicationTarget {
                prepared: &mut self.prepared,
                slots: &mut self.active.slots,
                view: self.scene.view_for_commit(),
                contribution,
            },
            current,
            |previous, prepared, inherit_rows| {
                if inherit_rows
                    && let (Some(next), Some(old)) =
                        (prepared.three_d_mut(), previous.three_d_mut())
                {
                    next.commit_mesh_rows(old);
                }
                prepared.initialize_display(&self.queue, self.display_headroom);
            },
        );
        if committed {
            self.discard_split();
            // What was said holds while the scene is prepared without the rays that were refused.
            let without = self.prepared.three_d().is_some_and(|scene| {
                scene.ray_structure_selection() == RayStructureSelection::UnsupportedContribution
            });
            self.ray_refusal = refusal.or(self.ray_refusal.take().filter(|_| without));
        }
        committed
    }

    pub(super) fn stage_3d_transition(
        &mut self,
        selection: RayStructureSelection,
        mut detached: Option<PreparedScene>,
        inputs: TransitionInputs<'_>,
        contribution: Option<&dyn FeatureEntry>,
    ) -> Result<SceneTransition, FrameError> {
        let refused = std::cell::RefCell::new(None);
        let refused = &refused;
        pollster::block_on(prepare_3d_transition(
            selection,
            |error| inputs.capabilities.rays_failed(error),
            async |selection| {
                let mut scene = match detached.take() {
                    Some(scene)
                        if scene.prepared.three_d().is_some_and(|next| {
                            next.ray_structure_selection() == selection
                                && self
                                    .prepared
                                    .three_d()
                                    .is_some_and(|current| next.can_refresh_mesh_rows(current))
                        }) =>
                    {
                        scene
                    }
                    _ => {
                        validate_attempt(inputs.capabilities, selection, async || {
                            let mut scene = self.scene.recipe().clone();
                            scene.view = inputs.frame.view;
                            prepare_scene(
                                inputs.capabilities,
                                inputs.queue,
                                &scene,
                                inputs.frame.lighting,
                                inputs.exposure,
                                inputs.extent,
                                inputs.presenter.into(),
                                ContributionPasses::default(),
                                crate::timing::ContributionOwners::default(),
                                crate::contribution::EffectGraph::default(),
                                if selection == RayStructureSelection::Enabled
                                    && **inputs.capabilities.device()
                                        == **self.prepared.capabilities().device()
                                {
                                    self.prepared.require_3d()?.retained_ray_meshes()
                                } else {
                                    None
                                },
                                selection,
                                self.interface_inputs(),
                            )
                            .await
                        })
                        .await?
                    }
                };
                let (view, contribution, inherit_rows) =
                    validate_attempt(inputs.capabilities, selection, async || {
                        let member = if let Some(contribution) =
                            contribution.filter(|contribution| {
                                is_candidate_transition(selection)
                                    && contribution.supports_candidate_preparation()
                            }) {
                            let staged = scene.stage_contribution(
                                contribution,
                                inputs.queue,
                                self.scene.recipe(),
                                inputs.extent,
                                inputs.presenter,
                            );
                            Some(staged.inspect_err(|error| {
                                *refused.borrow_mut() = Some(refusal(contribution, error));
                            })?)
                        } else {
                            scene.bind_presenter(inputs.presenter)?;
                            None
                        };
                        let (view, inherit_rows) = self
                            .refresh_replacement(&mut scene, inputs.queue, inputs.frame)?
                            .into_parts();
                        Ok((view, member, inherit_rows))
                    })
                    .await?;
                Ok(SceneTransition::new(
                    scene,
                    view,
                    contribution,
                    inherit_rows,
                    refused.borrow_mut().take(),
                ))
            },
        ))
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl<W: super::FrameWorld, V: super::SceneSource<W::Page>> super::RenderWorld<W, V> {
    pub(super) fn attach_ray_admitted_contribution(
        &mut self,
        mut contribution: Box<dyn FeatureEntry>,
    ) -> Result<(), FrameError> {
        let admission = self
            .scene
            .recipe()
            .ray_admission(self.prepared.capabilities());
        self.prepare_scene_again(admission, Some(contribution.as_mut()))?;
        self.contribution = Some(contribution);
        self.contribution_error = None;
        Ok(())
    }

    /// Prepare the scene again from its current requests with `selection` and the contribution
    /// with it, and draw it from the next frame, with new histories. A contribution that cannot
    /// prepare beside its accepted state is prepared in place, on the scene that traces rays. If it
    /// refuses that scene, the scene is prepared without rays and keeps what the refusal said.
    pub(super) fn prepare_scene_again(
        &mut self,
        selection: RayStructureSelection,
        mut contribution: Option<&mut dyn FeatureEntry>,
    ) -> Result<(), FrameError> {
        let capabilities = self.prepared.capabilities().clone();
        let extent = self.active.render_extent;
        let frame = self.replacement_frame(extent)?;
        let queue = self.queue.clone();
        let exposure = self.prepared.require_3d()?.fallback_exposure();
        let presenter = self.presenter.take();
        let staged = self.stage_3d_transition(
            selection,
            None,
            TransitionInputs {
                capabilities: &capabilities,
                queue: &queue,
                extent,
                presenter: presenter.as_ref(),
                frame: &frame,
                exposure,
            },
            contribution.as_deref(),
        );
        self.presenter = presenter;
        let mut staged = staged?;
        if !staged.includes_contribution()
            && let Some(contribution) = contribution.as_deref_mut()
        {
            let rebuilt = rebuild_3d_contribution(
                &mut staged.scene.prepared,
                contribution,
                &queue,
                self.scene.recipe(),
                extent,
                self.presenter.as_ref(),
                crate::features::surface::Rebuild::Attachment,
            );
            match rebuilt {
                Ok(Some(slots)) => staged.scene.slots = slots,
                Ok(None) => {}
                Err(error) if selection == RayStructureSelection::Enabled => {
                    drop(staged);
                    return self.retry_without_rays(contribution, &error);
                }
                Err(error) => return Err(error),
            }
        }
        self.commit_with(staged, || true, contribution);
        self.visual_owner = std::sync::Arc::new(());
        self.reset_replacement_history();
        if let Some(governor) = &mut self.governor {
            governor.refresh();
        }
        Ok(())
    }

    /// Prepare the scene without the rays that the contribution refused with `error`.
    pub(super) fn retry_without_rays(
        &mut self,
        contribution: &mut dyn FeatureEntry,
        error: &FrameError,
    ) -> Result<(), FrameError> {
        let said = refusal(contribution, error);
        self.prepare_scene_again(
            RayStructureSelection::UnsupportedContribution,
            Some(contribution),
        )?;
        self.ray_refusal = Some(said);
        Ok(())
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod contribution_preparation;
