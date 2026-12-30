pub(crate) mod kept;
pub use kept::{Keep, Kept};
#[cfg(all(thrum_play, target_arch = "wasm32"))]
pub(crate) mod browser;
#[cfg(any(
    all(test, not(target_arch = "wasm32")),
    all(thrum_play, target_arch = "wasm32")
))]
pub(crate) mod browser_keys;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) mod disk;
pub(crate) mod file;
pub(crate) mod params;
#[cfg(test)]
pub(crate) mod tests;
#[cfg(not(target_arch = "wasm32"))]
use crate::Error;
use crate::Result;
#[cfg(any(test, not(target_arch = "wasm32")))]
pub(crate) use crate::definition::save::HEADER_BYTES;
pub(crate) use crate::definition::save::SlotBytes;
pub use crate::definition::save::{
    Loaded, SaveCheck, SaveHeader, SaveStatus, SaveType, Slot, read_save_data, read_saved,
};
#[cfg(not(target_arch = "wasm32"))]
use crate::definition::save::{MAX_PAYLOAD, is_slot};
pub use params::{Restored, Saving};

mod destination;
pub(crate) use destination::{Destination, SlotFiles, slot_key};
mod receipt;
pub(crate) use receipt::Aside;
use receipt::WriteFailure;

#[derive(Clone, Default)]
pub(crate) enum Backend {
    #[default]
    Memory,
    Replay,
    #[cfg(not(target_arch = "wasm32"))]
    Native(std::path::PathBuf, disk::Disk),
    #[cfg(all(thrum_play, target_arch = "wasm32"))]
    Browser(browser::Browser),
}

impl Backend {
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn native(folder: std::path::PathBuf) -> Self {
        Self::Native(folder, disk::Disk::default())
    }

    /// Take one bounded snapshot when opening the session. A save folder may also
    /// contain backups, settings, and files belonging to another application.
    pub(crate) fn load(&self, mut add: impl FnMut(&str, &str, Result<SlotBytes>)) -> Result {
        match self {
            Self::Memory | Self::Replay => {
                let _ = &mut add;
            }
            #[cfg(all(thrum_play, target_arch = "wasm32"))]
            Self::Browser(browser) => browser.load(add)?,
            #[cfg(not(target_arch = "wasm32"))]
            Self::Native(folder, disk) => {
                let files = match std::fs::read_dir(folder) {
                    Ok(files) => files,
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
                    Err(error) => {
                        return Err(Error::invalid(
                            folder.display().to_string(),
                            error.to_string(),
                        ));
                    }
                };
                for entry in files {
                    let entry = entry.map_err(|why| {
                        Error::invalid(folder.display().to_string(), why.to_string())
                    })?;
                    let file = entry.file_name();
                    let Some(stored) = file.to_str() else {
                        continue;
                    };
                    let Some((name, extension)) = stored.rsplit_once('.') else {
                        continue;
                    };
                    if !extension.eq_ignore_ascii_case("save") || !is_slot(name) {
                        continue;
                    }
                    if !entry.file_type().is_ok_and(|kind| kind.is_file()) {
                        add(
                            name,
                            stored,
                            Err(Error::invalid(name, "the slot is not a regular file")),
                        );
                        continue;
                    }
                    match disk.read(&entry.path(), MAX_PAYLOAD + HEADER_BYTES) {
                        Ok(Some(bytes)) => add(name, stored, Ok(SlotBytes(bytes))),
                        Ok(None) => {}
                        Err(why) => add(name, stored, Err(Error::invalid(name, why.to_string()))),
                    }
                }
            }
        }
        Ok(())
    }

    /// Give a slot its next bytes. A native or browser write ends later, in `completed`.
    pub(crate) fn write(&self, slot: &Destination, bytes: &SlotBytes) {
        let _ = (&slot.stored, bytes);
        match self {
            Self::Memory | Self::Replay => {}
            #[cfg(all(thrum_play, target_arch = "wasm32"))]
            Self::Browser(browser) => browser.enqueue(&slot.stored, Some(bytes.clone())),
            #[cfg(not(target_arch = "wasm32"))]
            Self::Native(folder, disk) => {
                disk.write(folder.join(slot.stored.as_ref()), bytes.0.as_slice());
            }
        }
    }

    /// Keep what the slot holds now under another name when it is next written, and say which. A game with no
    /// storage of its own keeps nothing.
    pub(crate) fn keep_aside(&self, slot: &Destination, why: Aside) -> Option<String> {
        let _ = (slot, why);
        match self {
            Self::Memory | Self::Replay => None,
            #[cfg(all(thrum_play, target_arch = "wasm32"))]
            Self::Browser(browser) => Some(browser.keep_aside(&slot.stored, why)),
            #[cfg(not(target_arch = "wasm32"))]
            Self::Native(folder, disk) => Some(
                disk.keep_aside(&folder.join(slot.stored.as_ref()), why)
                    .display()
                    .to_string(),
            ),
        }
    }

    /// The writes that ended since this was last asked, by slot name.
    pub(crate) fn completed(&self) -> Vec<(String, std::result::Result<(), WriteFailure>)> {
        match self {
            Self::Memory | Self::Replay => Vec::new(),
            #[cfg(all(thrum_play, target_arch = "wasm32"))]
            Self::Browser(browser) => browser.completed(),
            #[cfg(not(target_arch = "wasm32"))]
            Self::Native(_, disk) => disk
                .completed()
                .into_iter()
                .map(|(path, result)| {
                    let slot = path.file_stem().unwrap_or_default().to_string_lossy();
                    let result = result.map_err(|failure| WriteFailure {
                        reason: format!("{}: {}", path.display(), failure.error),
                        published: failure.published.map(|bytes| SlotBytes(bytes.to_vec())),
                    });
                    (slot.into_owned(), result)
                })
                .collect(),
        }
    }

    /// Whether a write ends after the call that asks for it.
    pub(crate) const fn asynchronous(&self) -> bool {
        !matches!(self, Self::Memory | Self::Replay)
    }
}
