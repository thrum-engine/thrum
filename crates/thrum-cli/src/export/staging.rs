//! Prepare a complete sibling. A destination can change over a long build,
//! so verify its marker again at publication, and never follow a symlink.
use super::RECORD;
use crate::{Result, fs};
use std::path::{Path, PathBuf};

pub(super) struct Staging<'a> {
    out: &'a Path,
    folder: PathBuf,
    game: &'a str,
    target: &'a str,
    owns_folder: bool,
}

impl<'a> Staging<'a> {
    pub(super) fn new(out: &'a Path, game: &'a str, target: &'a str) -> Result<Self> {
        owned(out, game, target)?;
        let parent = out.parent().ok_or("the export folder has no parent")?;
        fs::create_dir_all(parent)?;
        let mut random = [0; 8];
        getrandom::fill(&mut random)?;
        let folder = parent.join(format!(
            ".thrum-export-{}-{:016x}",
            std::process::id(),
            u64::from_le_bytes(random)
        ));
        fs::create_dir(&folder)?;
        Ok(Self {
            out,
            folder,
            game,
            target,
            owns_folder: true,
        })
    }

    pub(super) fn folder(&self) -> &Path {
        &self.folder
    }

    pub(super) fn publish(mut self) -> Result<()> {
        if !marked(&self.folder, self.game, self.target) {
            return Err("the staged export is missing its record".into());
        }
        let exists = owned(self.out, self.game, self.target)?;
        #[cfg(target_os = "macos")]
        {
            use rustix::fs::{CWD, RenameFlags, renameat_with};
            // renameatx_np(AT_FDCWD, ..., AT_FDCWD, ..., RENAME_SWAP)
            // is the safe rustix spelling of the APFS renamex_np swap.
            let flags = if exists {
                RenameFlags::EXCHANGE
            } else {
                RenameFlags::NOREPLACE
            };
            match renameat_with(CWD, &self.folder, CWD, self.out, flags) {
                Ok(()) => {
                    self.owns_folder = false;
                    if exists {
                        // A different folder could have won the race to the rename.
                        // Leave it intact even if the restoration itself is refused.
                        if let Err(why) = owned(&self.folder, self.game, self.target) {
                            renameat_with(CWD, &self.folder, CWD, self.out, flags)?;
                            self.owns_folder = true;
                            return Err(why);
                        }
                        fs::remove_dir_all(&self.folder)?;
                    }
                    return Ok(());
                }
                Err(
                    rustix::io::Errno::NOTSUP | rustix::io::Errno::NOSYS | rustix::io::Errno::INVAL,
                ) => {}
                Err(why) => {
                    return Err(format!(
                        "cannot install the export at {}: {why}",
                        self.out.display()
                    )
                    .into());
                }
            }
        }
        if exists {
            replace(&self.folder, self.out, |from, to| fs::rename(from, to))?;
        } else {
            fs::rename(&self.folder, self.out)?;
        }
        self.owns_folder = false;
        Ok(())
    }
}

fn marked(out: &Path, game: &str, target: &str) -> bool {
    let path = out.join(RECORD);
    if !fs::symlink_metadata(&path).is_ok_and(|entry| entry.is_file()) {
        return false;
    }
    let Ok(bytes) = fs::read(&path) else {
        return false;
    };
    let Ok(record) = serde_json::from_slice::<serde_json::Value>(&bytes) else {
        return false;
    };
    record["game"] == game
        && record["target"] == target
        && record["tool"]["version"].is_string()
        && record["release"] == true
}

/// Return whether the verified destination exists. An empty directory is available.
fn owned(out: &Path, game: &str, target: &str) -> Result<bool> {
    let metadata = match fs::symlink_metadata(out) {
        Ok(meta) => meta,
        Err(why) if why.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(why) => return Err(why.into()),
    };
    if metadata.is_dir() && (fs::read_dir(out)?.next().is_none() || marked(out, game, target)) {
        return Ok(true);
    }
    Err(format!(
        "thrum export refused: {} already holds something that is not an export of {game} for {target}. Choose another folder with --out, or empty it.",
        out.display()
    ).into())
}

fn replace(
    folder: &Path,
    out: &Path,
    install: impl FnOnce(&Path, &Path) -> std::io::Result<()>,
) -> Result<()> {
    let backup = folder.with_extension("backup");
    if backup.try_exists()? {
        return Err(format!("export backup {} already exists", backup.display()).into());
    }
    fs::rename(out, &backup)?;
    if let Err(why) = install(folder, out) {
        fs::rename(&backup, out).map_err(|restore| {
            format!(
                "cannot install the export: {why}. Previous export retained at {}: {restore}",
                backup.display()
            )
        })?;
        return Err(why.into());
    }
    fs::remove_dir_all(backup)?;
    Ok(())
}

impl Drop for Staging<'_> {
    fn drop(&mut self) {
        if self.owns_folder {
            drop(fs::remove_dir_all(&self.folder));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use thrum_test_support::Scratch;

    fn mark(path: &Path, payload: &str) -> Result<()> {
        fs::write(
            path.join(RECORD),
            r#"{"game":"one","target":"web","release":true,"tool":{"version":"1"}}"#,
        )?;
        fs::write(path.join("index.html"), payload)?;
        Ok(())
    }

    #[test]
    fn only_a_complete_export_replaces_the_last_complete_folder() -> Result<()> {
        let scratch = Scratch::new("publish-web");
        let out = scratch.join("out");
        let prepare = || Staging::new(&out, "one", "web");
        let first = prepare()?;
        mark(first.folder(), "before")?;
        first.publish()?;
        let absent = prepare()?;
        fs::remove_dir(absent.folder())?;
        assert!(absent.publish().is_err());
        assert_eq!(fs::read_to_string(out.join("index.html"))?, "before");
        let next = prepare()?;
        let candidate = next.folder().to_owned();
        mark(next.folder(), "after")?;
        next.publish()?;
        assert!(!candidate.exists());
        assert_eq!(fs::read_to_string(out.join("index.html"))?, "after");
        assert!(Staging::new(&out, "two", "web").is_err());
        assert!(Staging::new(&out, "one", "ios").is_err());
        let lost = prepare()?;
        mark(lost.folder(), "late")?;
        fs::write(out.join(RECORD), "{}")?;
        assert!(lost.publish().is_err());
        assert_eq!(fs::read_to_string(out.join("index.html"))?, "after");
        Ok(())
    }

    #[test]
    fn portable_rename_failure_restores_the_original() -> Result<()> {
        let scratch = Scratch::new("restore");
        let out = scratch.join("out");
        fs::create_dir(&out)?;
        mark(&out, "before")?;
        let next = Staging::new(&out, "one", "web")?;
        mark(next.folder(), "after")?;
        let backup = next.folder().with_extension("backup");
        assert!(
            replace(next.folder(), &out, |_, _| {
                assert!(backup.join(RECORD).is_file());
                Err(std::io::Error::other("refused rename"))
            })
            .is_err()
        );
        assert_eq!(fs::read_to_string(out.join("index.html"))?, "before");
        assert!(!backup.exists());
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn neither_a_link_to_an_export_nor_a_borrowed_record_gives_ownership() -> Result<()> {
        let scratch = Scratch::new("linked");
        let out = scratch.join("out");
        let own = scratch.join("other");
        fs::create_dir(&own)?;
        mark(&own, "precious")?;
        std::os::unix::fs::symlink(&own, &out)?;
        assert!(Staging::new(&out, "one", "web").is_err());
        fs::remove_file(&out)?;
        fs::create_dir(&out)?;
        std::os::unix::fs::symlink(own.join(RECORD), out.join(RECORD))?;
        assert!(Staging::new(&out, "one", "web").is_err());
        Ok(())
    }
}
