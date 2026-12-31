use super::PreparedVisual;
use crate::runtime_host::slot::FrameSlot;

impl PreparedVisual {
    pub(crate) fn first_slot(&self) -> &FrameSlot {
        &self.scene.as_ref().expect("unpublished visual").slots[0]
    }
}
