//! Snapshot the native fixture's inputs when its builder is created. Reload and
//! capture must agree on the files even if they run on different host threads.
use std::{ffi::OsString, path::PathBuf};

#[derive(Default)]
pub(super) struct Inputs {
    pub(super) store: Option<OsString>,
    pub(super) material: Option<PathBuf>,
    #[cfg(target_os = "macos")]
    pub(super) params: Option<PathBuf>,
    #[cfg(target_os = "macos")]
    pub(super) settle: Option<String>,
}

impl Inputs {
    pub(super) fn from_vars(vars: impl Iterator<Item = (OsString, OsString)>) -> Self {
        let mut files = Self::default();
        for (key, value) in vars {
            match key.to_str() {
                Some(super::STORE_VARIABLE) => files.store = Some(value),
                Some(super::MATERIAL_VARIABLE) => files.material = Some(value.into()),
                #[cfg(target_os = "macos")]
                Some("THRUM_PARAMS") => files.params = Some(value.into()),
                #[cfg(target_os = "macos")]
                Some(super::capture::SETTLE_VARIABLE) => files.settle = value.into_string().ok(),
                _ => {}
            }
        }
        files
    }
}
