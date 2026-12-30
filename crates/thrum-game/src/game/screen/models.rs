//! What one picture shows of each entity's model, for the host's rows and for a test's readings.
use crate::definition::clip::PlayedPose;
use crate::{
    Entity, Model, Pose3d, Transform3d,
    frame::{held::Shrink, model::ModelDressing, standing::Showing},
};
use thrum_core::Handle;

/// One entity's model in one picture, prediction and this screen's dressing included.
pub(in crate::game) struct ShownAs {
    pub(in crate::game) handle: Handle,
    pub(in crate::game) model: Model,
    pub(in crate::game) pose: Pose3d,
    /// The scale on each of the model's own axes, the entity's own scale included.
    pub(in crate::game) scale: [f32; 3],
    pub(in crate::game) hidden: bool,
    pub(in crate::game) own_eyes: bool,
    /// How a model in the player's hand is drawn from that pose.
    pub(in crate::game) held: Option<Shrink>,
    /// The clips an asset's model shows, or `None` at rest.
    pub(in crate::game) played: Option<PlayedPose>,
}

impl super::published::PublishedView<'_> {
    /// The model an entity shows in a picture, or `None` when it shows none.
    pub(in crate::game) fn shown_model(
        &self,
        showing: Showing<'_>,
        entity: Entity,
    ) -> Option<ShownAs> {
        let handle = showing.standing.handle(entity)?;
        let model = showing.standing.read::<Model>(handle)?;
        self.resolved_model(showing, entity, handle, model)
    }

    /// An extractor walking a bound model column has already resolved this identity.
    pub(in crate::game) fn resolved_model(
        &self,
        showing: Showing<'_>,
        entity: Entity,
        handle: Handle,
        model: Model,
    ) -> Option<ShownAs> {
        if showing.standing.trees()[0].is_disabled(entity) {
            return None;
        }
        let stood = showing.shown::<Transform3d>(handle, entity)?;
        Some(ShownAs {
            handle,
            played: self.played_pose(showing, entity, &model),
            model,
            pose: stood.pose,
            scale: stood.scale,
            hidden: stood.hidden,
            own_eyes: showing
                .poses
                .and_then(|looks| looks.models.get(entity))
                .is_none_or(ModelDressing::own_eyes),
            held: showing.shrink(stood.held),
        })
    }

    /// What an entity's model plays in a picture: the screen's clip, or the world's.
    pub(in crate::game) fn played_pose(
        &self,
        showing: Showing<'_>,
        entity: Entity,
        model: &Model,
    ) -> Option<PlayedPose> {
        let screened = showing.poses.and_then(|looks| {
            looks
                .models
                .get(entity)?
                .pose(self.presentation.eye().seconds)
        });
        screened.or_else(|| {
            let tick = showing.standing.animation_tick();
            let rate = self.definition.program().rate();
            let played = model.played?;
            Some(played.pose(tick, showing.alpha, rate))
        })
    }
}
