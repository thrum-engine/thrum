//! Bind the scene's current caster rows and acceleration structure to the lamp passes.

use super::{
    PreparedSynthetic, SceneContext, lamp_shadows, recording::PassRecording,
    shadow::caster::caster_box,
};
use crate::{error::RenderError, graph::CompiledPass};

impl SceneContext<'_> {
    pub(super) fn lamp_casters(&mut self, pass: &CompiledPass) -> Result<(), RenderError> {
        let prepared = self.prepared;
        let lamps = prepared
            .lamp_shadows
            .as_ref()
            .ok_or(RenderError::GraphPassMismatch)?;
        let image = self
            .graph_ids
            .lamp_faces
            .as_ref()
            .ok_or(RenderError::GraphPassMismatch)?;
        let scene = prepared
            .mesh_arena
            .buffers()
            .map(|buffers| (prepared.mounted.history.read_group(), &buffers.indices));
        let recording = PassRecording::new(
            pass,
            self.encoder,
            self.generation,
            self.timings.as_deref_mut(),
        );
        lamps.record_casters(
            recording,
            image,
            self.contribution.as_deref(),
            prepared.lamp_casters(lamps),
            scene,
        )
    }

    pub(super) fn lamp_maps(&mut self, pass: &CompiledPass) -> Result<(), RenderError> {
        let prepared = self.prepared;
        let lamps = prepared
            .lamp_shadows
            .as_ref()
            .ok_or(RenderError::GraphPassMismatch)?;
        lamps.record_maps(self.recording(pass), || prepared.lamp_structure_group())
    }
}

impl PreparedSynthetic {
    /// The casters that lamp maps draw, with the mesh each row draws now.
    fn lamp_casters<'a>(
        &'a self,
        lamps: &'a lamp_shadows::LampShadows,
    ) -> impl Iterator<Item = lamp_shadows::Caster<'a>> {
        let cube = &self.cube_draw;
        let cube = [
            cube.0.start,
            cube.0.end - cube.0.start,
            u32::try_from(cube.1).unwrap_or(0),
        ];
        (0..)
            .zip(self.instance_upload.active_rows())
            .filter_map(move |(row, (slot, instance))| {
                let mesh = match &self.bucket_route {
                    Some(route) if route.part_of(instance) == crate::hook::Part::Shaped => {
                        return None;
                    }
                    Some(route) => lamp_shadows::Caster::mesh_of(
                        self.mesh_arena.row(route.mesh_for_slot(slot))?,
                    ),
                    None => cube,
                };
                Some(lamp_shadows::Caster {
                    row,
                    instance,
                    mesh,
                    bounds: caster_box(self.caster_boxes.as_deref(), slot as usize),
                    carried: lamps.carries(slot),
                })
            })
    }
}
