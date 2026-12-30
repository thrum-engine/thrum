//! Publish a complete folder. The caller understands its receipt. Here we
//! own the temporary name, the commit point and recovery on either path.
use std::{
    io,
    path::{Path, PathBuf},
};

use crate::fs;

/// The bytes and identity of everything beside a release receipt.
/// Directory boundaries and lengths distinguish a renamed file, an empty
/// subfolder and two files with the same concatenated bytes.
#[derive(Debug, PartialEq, Eq)]
pub struct Products {
    bytes: u64,
    digest: blake3::Hash,
}

impl Products {
    /// Walk in name order. The caller verifies the root receipt itself.
    ///
    /// # Errors
    /// Names the unreadable file or a link or special file in the output.
    pub fn read(root: &Path, receipt: &str) -> io::Result<Self> {
        let mut hash = blake3::Hasher::new();
        let bytes = products(root, Some(receipt), &mut hash)?;
        Ok(Self {
            bytes,
            digest: hash.finalize(),
        })
    }

    /// The total size, excluding the receipt.
    pub fn bytes(&self) -> u64 {
        self.bytes
    }

    /// Bind the products to the release page or to a game and export target.
    pub fn seal(&self, owner: &[u8]) -> String {
        let mut hash = blake3::Hasher::new();
        hash.update(self.digest.as_bytes()).update(owner);
        hash.finalize().to_hex().to_string()
    }
}

fn products(root: &Path, receipt: Option<&str>, hash: &mut blake3::Hasher) -> io::Result<u64> {
    let mut entries = fs::read_dir(root)?.collect::<io::Result<Vec<_>>>()?;
    entries.sort_unstable_by_key(fs::DirEntry::file_name);
    let mut total = 0;
    for entry in entries {
        let name = entry.file_name();
        let kind = entry.file_type()?;
        if kind.is_file() && receipt.is_some_and(|ignore| name == ignore) {
            continue;
        }
        let bytes = name.as_encoded_bytes();
        hash.update(&(bytes.len() as u64).to_le_bytes())
            .update(bytes);
        let path = entry.path();
        if kind.is_file() {
            let size = entry.metadata()?.len();
            hash.update(b"f").update(&size.to_le_bytes());
            hash.update_reader(fs::open(&path)?)
                .map_err(|why| fs::named(&why, format_args!("read {}", path.display())))?;
            total += size;
        } else if kind.is_dir() {
            hash.update(b"d");
            total += products(&path, None, hash)?;
        } else {
            return Err(io::Error::other(format!(
                "{} is a link or special file",
                path.display()
            )));
        }
    }
    hash.update(&0_u64.to_le_bytes());
    Ok(total)
}

/// An unpublished sibling of the destination. Dropping it cleans up only a
/// directory this invocation made and still owns.
pub struct Staging<'a> {
    out: &'a Path,
    folder: PathBuf,
    owned: bool,
}

impl<'a> Staging<'a> {
    /// Create a new staging folder beside the destination.
    ///
    /// # Errors
    /// The parent must admit a new directory. No existing folder is reused.
    pub fn new(out: &'a Path) -> io::Result<Self> {
        let parent = out
            .parent()
            .ok_or_else(|| io::Error::other("no output parent"))?;
        fs::create_dir_all(parent)?;
        let pid = std::process::id();
        for serial in 0..1024 {
            let folder = parent.join(format!(".thrum-output-{pid}-{serial}"));
            if folder == out || folder.with_extension("backup").try_exists()? {
                continue;
            }
            match fs::create_dir(&folder) {
                Ok(()) => {
                    return Ok(Self {
                        out,
                        folder,
                        owned: true,
                    });
                }
                Err(why) if why.kind() == io::ErrorKind::AlreadyExists => {}
                Err(why) => return Err(why),
            }
        }
        Err(io::Error::other(format!(
            "no unused staging name beside {}",
            out.display()
        )))
    }

    /// Write products and the receipt here.
    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// Install a complete folder. Check the actual displaced directory so a
    /// late replacement or addition cannot be silently retired.
    ///
    /// # Errors
    /// Refuses a raced destination. A failed restoration reports where the
    /// previous release remains.
    pub fn install(
        mut self,
        replacing: bool,
        verify: impl FnOnce(&Path) -> io::Result<()>,
    ) -> io::Result<Installed> {
        #[cfg(target_os = "macos")]
        {
            use rustix::fs::{CWD, RenameFlags, renameat_with};
            // renameatx_np(AT_FDCWD, ..., AT_FDCWD, ..., RENAME_SWAP)
            let flags = if replacing {
                RenameFlags::EXCHANGE
            } else {
                RenameFlags::NOREPLACE
            };
            match renameat_with(CWD, &self.folder, CWD, self.out, flags) {
                Ok(()) => {
                    self.owned = false;
                    if replacing && let Err(why) = verify(&self.folder) {
                        renameat_with(CWD, &self.folder, CWD, self.out, flags)
                            .map_err(|restore| retained(&self.folder, &why, restore))?;
                        self.owned = true;
                        return Err(why);
                    }
                    return Ok(Installed {
                        previous: replacing.then(|| self.folder.clone()),
                    });
                }
                Err(
                    rustix::io::Errno::NOTSUP | rustix::io::Errno::NOSYS | rustix::io::Errno::INVAL,
                ) => {}
                Err(why) => {
                    return Err(io::Error::other(format!(
                        "cannot install {}: {why}",
                        self.out.display()
                    )));
                }
            }
        }
        let installed = if replacing {
            replace(&self.folder, self.out, verify, |from, to| {
                fs::rename(from, to)
            })?
        } else {
            if fs::symlink_metadata(self.out).is_ok() {
                return Err(io::Error::other(format!(
                    "{} appeared during the build",
                    self.out.display()
                )));
            }
            fs::rename(&self.folder, self.out)?;
            Installed { previous: None }
        };
        self.owned = false;
        Ok(installed)
    }
}

fn retained(previous: &Path, failure: &io::Error, restore: impl std::fmt::Display) -> io::Error {
    io::Error::other(format!(
        "cannot install output: {failure}. Previous output retained at {}: {restore}",
        previous.display()
    ))
}

fn replace(
    folder: &Path,
    out: &Path,
    verify: impl FnOnce(&Path) -> io::Result<()>,
    install: impl FnOnce(&Path, &Path) -> io::Result<()>,
) -> io::Result<Installed> {
    let backup = folder.with_extension("backup");
    if fs::symlink_metadata(&backup).is_ok() {
        return Err(io::Error::other(format!(
            "backup {} already exists",
            backup.display()
        )));
    }
    fs::rename(out, &backup)?;
    if let Err(why) = verify(&backup).and_then(|()| install(folder, out)) {
        fs::rename(&backup, out).map_err(|restore| retained(&backup, &why, restore))?;
        return Err(why);
    }
    Ok(Installed {
        previous: Some(backup),
    })
}

impl Drop for Staging<'_> {
    fn drop(&mut self) {
        if self.owned {
            drop(fs::remove_dir_all(&self.folder));
        }
    }
}

/// The new release is visible. Removal of an old one is advisory.
#[must_use = "retire the previous output or retain it for the maker"]
#[derive(Debug)]
pub struct Installed {
    previous: Option<PathBuf>,
}

impl Installed {
    /// The previous output, if the installation displaced one.
    pub fn previous(&self) -> Option<&Path> {
        self.previous.as_deref()
    }

    /// Retire the previous output, returning any cleanup warning.
    pub fn remove_previous(self) -> Option<io::Error> {
        self.previous.and_then(|old| fs::remove_dir_all(old).err())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use thrum_test_support::Scratch;

    fn marked(path: &Path, text: &str) -> io::Result<()> {
        fs::create_dir(path)?;
        fs::write(path.join("index.html"), text)
    }

    #[test]
    fn portable_install_commits_before_cleanup() -> io::Result<()> {
        let scratch = Scratch::new("publish-portable");
        let out = scratch.join("out");
        marked(&out, "old")?;
        let stage = scratch.join("stage");
        marked(&stage, "new")?;
        let installed = replace(&stage, &out, |_| Ok(()), |from, to| fs::rename(from, to))?;
        let backup = stage.with_extension("backup");
        assert_eq!(fs::read_to_string(backup.join("index.html"))?, "old");
        assert_eq!(fs::read_to_string(out.join("index.html"))?, "new");
        assert!(installed.remove_previous().is_none());
        assert!(!backup.exists());
        Ok(())
    }

    #[test]
    fn portable_rename_failure_restores_the_original() -> io::Result<()> {
        let scratch = Scratch::new("restore");
        let out = scratch.join("out");
        marked(&out, "before")?;
        let next = Staging::new(&out)?;
        fs::write(next.folder().join("index.html"), "after")?;
        let backup = next.folder().with_extension("backup");
        assert!(
            replace(
                next.folder(),
                &out,
                |_| Ok(()),
                |_, _| {
                    assert!(backup.join("index.html").is_file());
                    Err(io::Error::other("refused rename"))
                }
            )
            .is_err()
        );
        assert_eq!(fs::read_to_string(out.join("index.html"))?, "before");
        assert!(!backup.exists());
        Ok(())
    }

    #[test]
    fn a_late_change_to_the_actual_displaced_directory_survives() -> io::Result<()> {
        let scratch = Scratch::new("change-after-check");
        let out = scratch.join("out");
        marked(&out, "before")?;
        let next = Staging::new(&out)?;
        fs::write(next.folder().join("index.html"), "after")?;
        let staged = next.folder().to_owned();
        assert!(
            next.install(true, |old| {
                fs::write(old.join("note"), "keep")?;
                Err(io::Error::other("file arrived"))
            })
            .is_err()
        );
        assert_eq!(fs::read_to_string(out.join("index.html"))?, "before");
        assert_eq!(fs::read_to_string(out.join("note"))?, "keep");
        assert!(!staged.exists());
        Ok(())
    }

    #[test]
    fn concurrent_preparations_have_private_folders() -> io::Result<()> {
        let scratch = Scratch::new("publication-order");
        let out = scratch.join("out");
        let a = Staging::new(&out)?;
        let b = Staging::new(&out)?;
        let reserved = a.folder().to_path_buf();
        assert_ne!(a.folder(), b.folder());
        fs::write(reserved.join("a"), "kept")?;
        fs::write(b.folder().join("b"), "other")?;
        assert!(
            b.install(false, |_| unreachable!())?
                .remove_previous()
                .is_none()
        );
        assert!(a.install(false, |_| unreachable!()).is_err());
        assert_eq!(fs::read_to_string(out.join("b"))?, "other");
        assert!(!reserved.exists());
        Ok(())
    }
}
