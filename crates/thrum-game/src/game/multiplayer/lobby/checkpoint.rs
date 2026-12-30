use crate::{
    Result, SaveType, Slot,
    definition::{
        lobby::{LobbyCheckpoint, Selector, lobby_tick},
        restore::Decoder,
    },
    game::save::Storage,
    rule::access::Column,
    runtime::Authority,
};
pub(in crate::game) struct Continue {
    slot: Slot,
    decoder: Decoder,
    columns: Vec<Column>,
    pub(super) selector: Option<Selector>,
}

impl Continue {
    pub(super) fn of<T: SaveType>(slot: Slot) -> Self {
        let mut columns = Vec::new();
        T::__kept_columns(&mut columns);
        Self {
            slot,
            decoder: Decoder::of::<T>(),
            columns,
            selector: None,
        }
    }

    pub(super) fn select<T, S, F>(slot: Slot, function: F) -> Self
    where
        T: SaveType,
        S: crate::SceneType,
        F: Fn(&T) -> S + Send + Sync + 'static,
    {
        let mut result = Self::of::<T>(slot);
        result.selector = Some(Selector::new::<T, S, F>(function));
        result
    }

    pub(in crate::game) fn check(&self, module: Option<crate::RulesModule>) -> Result {
        self.slot.check()?;
        if let Some(selector) = &self.selector {
            let module = module.ok_or_else(|| {
                crate::Error::invalid(selector.name, "continues_with needs a checked rules module")
            })?;
            module.check(selector.name, selector.named(), "continues_with")?;
        }
        Ok(())
    }

    pub(in crate::game) fn take_selector(&mut self) -> Option<Selector> {
        self.selector.take()
    }

    pub(in crate::game) fn manifest(&self) -> (&str, &str, u128, usize, Option<&str>) {
        (
            self.slot.name(),
            self.decoder.name,
            self.decoder.layout,
            self.decoder.max,
            self.selector.as_ref().map(|selector| selector.name),
        )
    }

    pub(in crate::game) fn register(&self, decoders: &mut Vec<Decoder>, columns: &mut Vec<Column>) {
        if !decoders.iter().any(|known| known.name == self.decoder.name) {
            decoders.push(self.decoder);
        }
        for &column in &self.columns {
            if !columns.iter().any(|known| known.key == column.key) {
                columns.push(column);
            }
        }
    }

    pub(in crate::game) fn seed(
        &self,
        authority: &Authority,
        storage: &mut Storage,
        report: bool,
    ) -> Option<LobbyCheckpoint> {
        authority.state.resources.get::<LobbyCheckpoint>()?;
        let mut checkpoint = None;
        let message = match storage.slot_bytes(self.slot) {
            Ok(None) => format!("Lobby save {}: empty slot", self.slot.name()),
            Err(error) => format!("Lobby save {}: {error}", self.slot.name()),
            Ok(Some(bytes)) => {
                let tick = lobby_tick(1, authority.program.rate());
                match (self.decoder.read)(
                    &bytes,
                    &authority.program.content,
                    &authority.program.prefabs,
                    tick,
                ) {
                    Ok(_) => match LobbyCheckpoint::validated(bytes.clone(), self.decoder) {
                        Some(save) => {
                            storage.starting.insert(self.slot.name().into(), bytes);
                            checkpoint = Some(save);
                            format!(
                                "Lobby save {}: holding a valid checkpoint",
                                self.slot.name()
                            )
                        }
                        None => format!(
                            "Lobby save {}: checkpoint exceeds the match limit",
                            self.slot.name()
                        ),
                    },
                    Err(error) => format!("Lobby save {}: {error}", self.slot.name()),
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
