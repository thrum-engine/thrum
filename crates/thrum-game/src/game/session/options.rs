//! One run's retained settings file and the last values actually written.
//! Only the selected values cross into this code. A viewer keeps its other state.
use crate::{
    Error, Result,
    save::file::KeptFile,
    settings::{Chosen, Owner, Panel, values},
};
use serde_json::{Map, Value as Json};
use std::any::Any;
#[derive(Default)]
pub(in crate::game) struct Storage {
    file: KeptFile,
    /// Stored values of options this build does not declare, written back as they were.
    carried: Map<String, Json>,
    /// What this player chose for the whole game, while they play in somebody else's.
    own: Map<String, Json>,
    written: Map<String, Json>,
    snapshots: Vec<Box<dyn Any + Send>>,
}

/// The options a file holds, by their keys.
pub(in crate::game) fn kept_in(file: &KeptFile) -> Result<Map<String, Json>> {
    file.read()?.map_or_else(
        || Ok(Map::new()),
        |bytes| {
            serde_json::from_slice(&bytes)
                .map_err(|error| Error::invalid("settings", error.to_string()))
        },
    )
}

impl Storage {
    pub(in crate::game) fn attach(&mut self, file: KeptFile) {
        self.file = file;
    }

    pub(in crate::game) fn is_kept(&self) -> bool {
        self.file.is_kept()
    }
    pub(in crate::game) fn failure(&self) -> Option<String> {
        self.file.failure()
    }
    pub(in crate::game) fn keep_aside(&self) -> String {
        self.file.keep_aside()
    }

    pub(in crate::game) fn undeclared(&mut self, key: String, value: Json) {
        self.carried.insert(key, value);
    }

    pub(in crate::game) fn read(&self) -> Result<Map<String, Json>> {
        kept_in(&self.file)
    }

    /// A failed description is retryable. Only mark a selection as seen
    /// after every requested value was described and serialized.
    pub(in crate::game) fn persist(&mut self, options: &Chosen<'_>) -> Result {
        if self.file.is_kept() && options.differs(&self.snapshots) {
            let panel = options.panel()?;
            let values = self.options(&panel);
            if self.written != values {
                let bytes = serde_json::to_vec_pretty(&values)
                    .map_err(|error| Error::invalid("settings", error.to_string()))?;
                self.file.write(bytes);
                self.written = values;
            }
            self.snapshots = options.snapshot();
        }
        Ok(())
    }

    /// Every option's value now, as the file holds them.
    fn options(&mut self, panel: &Panel) -> Map<String, Json> {
        for (key, value) in values(panel, Owner::is_option) {
            if matches!(panel.owner(&key), Some(Owner::Shared(_))) {
                self.own.insert(key, value);
            }
        }
        let mut options = self.carried.clone();
        options.extend(self.own.clone());
        options.extend(values(panel, Owner::is_option));
        options
    }

    /// Take over the file and what it was last given, and return every value of this screen's.
    #[cfg(all(
        feature = "dev",
        thrum_play,
        any(target_os = "macos", target_arch = "wasm32")
    ))]
    pub(in crate::game) fn carry_on(
        &mut self,
        from: &mut Self,
        panel: &Panel,
    ) -> Map<String, Json> {
        self.file = std::mem::take(&mut from.file);
        self.written = std::mem::take(&mut from.written);
        self.own = std::mem::take(&mut from.own);
        let mut all = std::mem::take(&mut from.carried);
        all.extend(values(panel, |_| true));
        all
    }
}

/// A binding change is one user's file operation. The host can hand
/// an accepted layout to each local pad without giving a pad the file.
#[derive(Default)]
pub(in crate::game) struct Bindings(KeptFile);

impl Bindings {
    pub(in crate::game) fn load(
        &mut self,
        file: KeptFile,
    ) -> std::result::Result<Option<crate::input::remap::Remap>, String> {
        self.0 = file;
        self.0.read().and_then(|bytes| bytes.as_deref().map(crate::input::remap::Remap::decode).transpose()).map_err(|error| {
            let kept=self.0.keep_aside();
            format!("T0315: controls: this game cannot read what is kept, so it uses its own: {}. It is kept as {kept} when a control is next changed.",error.why())
        })
    }

    pub(in crate::game) fn write(&self, remap: &crate::input::remap::Remap) {
        self.0.write(remap.encode());
    }
    pub(in crate::game) fn failure(&self) -> Option<String> {
        self.0.failure()
    }
}
