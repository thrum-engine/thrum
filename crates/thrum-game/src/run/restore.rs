//! Match-only profile and lobby restoration.
use crate::{Error, Result, definition::save::SlotBytes};
use crate::{
    Player,
    definition::{
        lobby::{LobbyCheckpoint, lobby_tick},
        profile::Spec,
        restore::RestoredValue,
    },
    runtime::{Authority, AuthorityState, Candidate},
};
pub(crate) fn apply_profile(
    specs: &[Spec],
    state: &mut AuthorityState,
    player: Player,
    mut packed: &[u8],
    catalog: &crate::content::Catalog,
) {
    for spec in specs {
        let bytes = packed.split_at_checked(4).and_then(|(size, rest)| {
            let size = u32::from_le_bytes(size.try_into().ok()?) as usize;
            let (bytes, remainder) = rest.split_at_checked(size)?;
            packed = remainder;
            (size != 0 && size <= spec.limit).then(|| SlotBytes(bytes.to_vec()))
        });
        if let Some(value) = state.resources.edit_profile(spec) {
            spec.assign(value, player, bytes.as_ref(), catalog);
        }
    }
}

pub(crate) fn read_checkpoint(
    authority: &Authority,
    candidate: &Candidate,
    tick: u64,
) -> Result<RestoredValue> {
    let missing = || Error::invalid("Continue", "the lobby has no compatible checkpoint");
    let checkpoint = candidate
        .state
        .resources
        .get::<LobbyCheckpoint>()
        .filter(|save| save.held())
        .ok_or_else(missing)?;
    let decoder = authority
        .program
        .save_decoders
        .ordered()
        .iter()
        .find(|&&decoder| checkpoint.matches(decoder))
        .ok_or_else(missing)?;
    (decoder.read)(
        &checkpoint.payload(),
        &authority.program.content,
        &authority.program.prefabs,
        lobby_tick(tick, authority.program.rate()),
    )
}
