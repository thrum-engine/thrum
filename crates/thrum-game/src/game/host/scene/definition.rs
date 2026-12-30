//! A host assembles a scene's display and sound settings alongside the
//! runtime declarations. Only the plan crosses into the rule compiler.
use crate::{
    data::value::ValueRef,
    definition::{shader::ShaderAsset, view::NeedKind},
    execution::scene::{Plan, check},
    frame::FrameCallback,
};
#[cfg(feature = "dev")]
use std::any::TypeId;

#[derive(Default)]
pub(crate) struct Definition {
    pub(crate) plan: Plan,
    /// Types carried by a scene or its phases can require the spatial SDK even in a 2D game.
    pub(super) spatial_data: bool,
    /// How people at one machine share the picture, if the scene says.
    pub(crate) split: Option<crate::Split>,
    pub(crate) frames: Vec<FrameCallback>,
    pub(crate) shader: Option<ShaderAsset>,
    pub(crate) models: Vec<crate::ModelAsset>,
    pub(crate) camera: Option<crate::Camera2d>,
    pub(crate) camera3d: Option<crate::Camera3d>,
    pub(crate) sky: Option<crate::Sky>,
    #[cfg(feature = "dev")]
    pub(crate) lines: crate::ids::tuning::Lines,
    pub(crate) acoustics: Option<crate::Acoustics>,
    /// The lens the scene starts with, and the text the display draws it with.
    pub(crate) lens: Option<(crate::Lens, crate::definition::lens::Glass)>,
    /// The grade the scene starts with.
    pub(crate) grade: Option<crate::Grade>,
    pub(crate) music: Option<crate::MusicAsset>,
    pub(crate) background: Option<crate::Color>,
    pub(crate) lighting: Option<crate::Lighting2d>,
    pub(crate) max_particles: Option<usize>,
    pub(crate) context: Option<crate::InputContext>,
}

impl Definition {
    /// Whether the scene says it shows a 3D world: a `Camera3d`, a sky, a ground, acoustics, a
    /// lens or a grade.
    pub(crate) fn is_3d(&self) -> bool {
        self.camera3d.is_some()
            || self.sky.is_some()
            || self.plan.ground.is_some()
            || self.acoustics.is_some()
            || self.lens.is_some()
            || self.grade.is_some()
    }

    pub(crate) fn needs_spatial(&self) -> bool {
        self.is_3d()
            || self.spatial_data
            || !self.models.is_empty()
            || self
                .frames
                .iter()
                .flat_map(|frame| &frame.needs)
                .any(|need| need.spatial || need.kind == NeedKind::Deep)
            || check::needs_spatial_set(&self.plan)
    }

    pub(crate) fn declares_weather(&self, shared: &[ValueRef]) -> bool {
        self.plan
            .resources
            .iter()
            .chain(shared)
            .any(|value| value.any().is::<crate::Weather>())
    }

    /// Hand-built games have no checked rule files. Preserve water for any
    /// declaration that can change the level, including inactive phases.
    #[cfg(not(thrum_flat))]
    pub(crate) fn can_edit_level(&self) -> bool {
        check::signatures(&self.plan).any(crate::rule::access::Signature::edits_level3d)
    }

    /// The frame functions that take a value of the screen, by its type.
    #[cfg(feature = "dev")]
    pub(crate) fn setters(&self) -> Vec<(TypeId, &'static str)> {
        let each = |frame: &FrameCallback| {
            let name = frame.name;
            frame
                .screen_types()
                .map(move |kind| (kind, name))
                .collect::<Vec<_>>()
        };
        self.frames.iter().flat_map(each).collect()
    }
}
