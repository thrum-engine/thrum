//! Serialize cooperating writers across replacement of the target inode. Other editors
//! take no such lock, so compare the open file and the path again immediately before rename.

use super::{Sources, Spot, marked};
use crate::{Result, fs};
use std::{
    io::{self, Read as _, Write as _},
    path::{Path, PathBuf},
    time::SystemTime,
};

#[derive(PartialEq, Eq)]
pub(super) struct Version {
    #[cfg(unix)]
    inode: (u64, u64),
    modified: SystemTime,
    hash: blake3::Hash,
}

pub(super) fn read(path: &Path) -> Result<(String, Version)> {
    #[cfg(unix)]
    use std::os::unix::fs::MetadataExt as _;
    let mut file = fs::open(path)?;
    let mut all = String::new();
    file.read_to_string(&mut all)?;
    let info = file.metadata()?;
    let version = Version {
        #[cfg(unix)]
        inode: (info.dev(), info.ino()),
        modified: info.modified()?,
        hash: blake3::hash(all.as_bytes()),
    };
    Ok((all, version))
}

pub(crate) struct Replacement {
    requested: PathBuf,
    path: PathBuf,
    before: Version,
    staged: Option<PathBuf>,
    _lock: fs::File,
}

impl Drop for Replacement {
    fn drop(&mut self) {
        if let Some(path) = &self.staged {
            drop(fs::remove_file(path));
        }
    }
}

fn saved(path: &Path) -> String {
    format!(
        "{} was saved while this was written. Keep it once more",
        path.display()
    )
}

impl Replacement {
    pub(crate) fn publish(mut self) -> Result<()> {
        let staged = self.staged.as_ref().expect("unpublished file");
        if fs::canonicalize(&self.requested)? != self.path || read(&self.path)?.1 != self.before {
            return Err(saved(&self.requested).into());
        }
        fs::rename(staged, &self.path)?;
        self.staged = None;
        Ok(())
    }
}

impl Sources {
    pub(crate) fn stage(&self, spot: &Spot, new: &str) -> Result<Replacement> {
        let requested = self.root.join(&spot.file);
        let path = fs::canonicalize(&requested)?;
        let key = blake3::hash(path.as_os_str().as_encoded_bytes());
        let locks = self.root.join("target/thrum-keep");
        fs::create_dir_all(&locks)?;
        let lock = fs::open_as(
            locks.join(format!("{key}.lock")),
            fs::OpenOptions::new()
                .create(true)
                .truncate(false)
                .read(true)
                .write(true),
        )?;
        thrum_cook::wait_for(
            &lock,
            "thrum: waiting for another Keep on this file",
            &mut io::stderr(),
        )?;
        let (all, before) = read(&path)?;
        let (mark, text) = marked(&all);
        let known = self.files.iter().find(|file| file.path == spot.file);
        if known.is_none_or(|known| known.version != before || known.text != text) {
            return Err(saved(&spot.file).into());
        }
        let after = [
            mark,
            &text[..spot.range.start],
            new,
            &text[spot.range.end..],
        ]
        .concat();
        syn::parse_file(&after)
            .map_err(|why| format!("{} would not be Rust with {new}: {why}", spot.at()))?;
        let mut sequence = [0; 8];
        getrandom::fill(&mut sequence)
            .map_err(|why| format!("could not name the replacement: {why}"))?;
        let mut name = path.as_os_str().to_owned();
        name.push(format!(
            ".tmp.{}.{}",
            std::process::id(),
            u64::from_ne_bytes(sequence)
        ));
        let staged = PathBuf::from(name);
        let mut file = fs::open_as(&staged, fs::OpenOptions::new().write(true).create_new(true))?;
        let replacement = Replacement {
            requested,
            path,
            before,
            staged: Some(staged),
            _lock: lock,
        };
        file.set_permissions(fs::metadata(&replacement.path)?.permissions())?;
        file.write_all(after.as_bytes())?;
        file.sync_all()?;
        Ok(replacement)
    }
}
