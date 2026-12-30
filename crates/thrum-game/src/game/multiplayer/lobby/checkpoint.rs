use super::Continue;
use crate::{
    definition::lobby::{LobbyCheckpoint, lobby_tick},
    game::save::Storage,
    runtime::Authority,
};
impl Continue {
    pub(in crate::game) fn seed(
        &self,
        authority: &Authority,
        storage: &mut Storage,
        report: bool,
    ) -> Option<LobbyCheckpoint> {
        authority.state.resources.get::<LobbyCheckpoint>()?;
        let (slot, decoder) = self.source();
        let mut checkpoint = None;
        let message = match storage.slot_bytes(slot) {
            Ok(None) => format!("Lobby save {}: empty slot", slot.name()),
            Err(error) => format!("Lobby save {}: {error}", slot.name()),
            Ok(Some(bytes)) => {
                let tick = lobby_tick(1, authority.program.rate());
                match (decoder.read)(
                    &bytes,
                    &authority.program.content,
                    &authority.program.prefabs,
                    tick,
                ) {
                    Ok(_) => match LobbyCheckpoint::validated(bytes.clone(), decoder) {
                        Some(save) => {
                            storage.starting.insert(slot.name().into(), bytes);
                            checkpoint = Some(save);
                            format!("Lobby save {}: holding a valid checkpoint", slot.name())
                        }
                        None => format!(
                            "Lobby save {}: checkpoint exceeds the match limit",
                            slot.name()
                        ),
                    },
                    Err(error) => format!("Lobby save {}: {error}", slot.name()),
                }
            }
        };
        if report {
            use std::io::Write as _;
            let _reported = writeln!(std::io::stdout().lock(), "{message}");
        }
        checkpoint
    }
}
