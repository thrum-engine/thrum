//! Package a local player's confirmed profile for the ordered lane.
use super::Storage;
use crate::{definition::profile::MAX_PROFILE_TRANSFER, save::SlotBytes};
pub(in crate::game) use crate::{
    definition::profile::{Intake, Spec},
    input::profile::{CHUNK, Input},
};
pub(in crate::game) fn packed(specs: &[Spec], storage: &Storage) -> Vec<u8> {
    let mut result = Vec::new();
    for (index, spec) in specs.iter().enumerate() {
        let remaining_headers = (specs.len() - index).saturating_mul(4);
        let loaded = storage
            .slot_bytes(spec.slot)
            .ok()
            .flatten()
            .filter(|value| value.0.len() <= spec.limit);
        if let Some(SlotBytes(bytes)) = loaded
            && result
                .len()
                .saturating_add(bytes.len())
                .saturating_add(remaining_headers)
                <= MAX_PROFILE_TRANSFER
        {
            result.extend(
                u32::try_from(bytes.len())
                    .expect("bounded profile")
                    .to_le_bytes(),
            );
            result.extend(bytes);
        } else {
            result.extend(0_u32.to_le_bytes());
        }
    }
    result
}
