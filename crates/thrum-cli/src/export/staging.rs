//! Use the same sibling installation as a scene release. An export also
//! names a game and target. Remember the products the maker started with.
use crate::{Result, fs};
use fs::output::{self, Products};
use serde_json::{Value, json};
use std::path::Path;

/// The record each export leaves beside what it made, which also marks the folder as one that a
/// later export of the same game may replace.
const RECORD: &str = ".thrum-export.json";

/// Only the local command result can mention the previous export path.
/// The portable record was written before publication.
pub(super) fn note_cleanup(record: &mut Value, why: &std::io::Error) {
    advise(
        record,
        &format!("The new export is installed. Cleanup of the previous export failed. {why}"),
    );
}

fn advise(record: &mut Value, message: &str) {
    let advice = record["advice"].as_str().unwrap_or_default();
    let separator = if advice.is_empty() { "" } else { "\n" };
    record["advice"] = Value::String(format!("{advice}{separator}{message}"));
}

pub(super) struct Staging<'a> {
    stage: output::Staging<'a>,
    out: &'a Path,
    game: &'a str,
    target: &'a str,
    prior: Option<Previous>,
}

#[derive(PartialEq, Eq)]
enum Previous {
    Empty,
    Release(String),
    Unverified(String),
}

impl<'a> Staging<'a> {
    pub(super) fn new(out: &'a Path, game: &'a str, target: &'a str) -> Result<Self> {
        let prior = owned(out, game, target)?;
        Ok(Self {
            out,
            game,
            target,
            prior,
            stage: output::Staging::new(out)?,
        })
    }

    pub(super) fn folder(&self) -> &Path {
        self.stage.folder()
    }

    pub(super) fn publish(self) -> Result<Installed> {
        let Self {
            stage,
            out,
            game,
            target,
            prior,
        } = self;
        if !matches!(
            owned(stage.folder(), game, target)?,
            Some(Previous::Release(_))
        ) {
            return Err("the staged export is missing its record or its products changed".into());
        }
        let verify = |path: &Path| -> Result<()> {
            if owned(path, game, target)? != prior {
                return Err(format!(
                    "{} changed during the export. The previous files have been kept.",
                    out.display()
                )
                .into());
            }
            Ok(())
        };
        verify(out)?;
        let displaced = stage.install(prior.is_some(), |old| {
            verify(old).map_err(|why| std::io::Error::other(why.to_string()))
        })?;
        Ok(Installed {
            displaced,
            retain: matches!(prior, Some(Previous::Unverified(_))),
        })
    }
}

/// A previous version with a compatible label but no matching content
/// receipt stays beside its successor. Never delete unaccounted files.
#[must_use = "report any previous export retained beside the new one"]
pub(super) struct Installed {
    displaced: output::Installed,
    retain: bool,
}

impl Installed {
    pub(super) fn retire(self, record: &mut Value) {
        if self.retain
            && let Some(path) = self.displaced.previous()
        {
            advise(
                record,
                &format!(
                    "The previous export includes unverified files. It is intact at {}.",
                    path.display()
                ),
            );
        } else if let Some(why) = self.displaced.remove_previous() {
            note_cleanup(record, &why);
        }
    }
}

pub(super) fn seal(out: &Path, record: &mut Value) -> Result<()> {
    let products = Products::read(out, RECORD)?;
    record["bytes"] = json!(products.bytes());
    let owner = serde_json::to_vec(&(&record["game"], &record["target"]))?;
    record["products"] = json!(products.seal(&owner));
    fs::write(
        out.join(RECORD),
        serde_json::to_string_pretty(record)? + "\n",
    )?;
    Ok(())
}

fn owned(out: &Path, game: &str, target: &str) -> Result<Option<Previous>> {
    let metadata = match fs::symlink_metadata(out) {
        Ok(meta) => meta,
        Err(why) if why.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(why) => return Err(why.into()),
    };
    let path = out.join(RECORD);
    if metadata.is_dir() {
        if fs::read_dir(out)?.next().is_none() {
            return Ok(Some(Previous::Empty));
        }
        if fs::symlink_metadata(&path).is_ok_and(|entry| entry.is_file())
            && let Ok(record) = serde_json::from_slice::<Value>(&fs::read(path)?)
            && record["game"] == game
            && record["target"] == target
            && record["tool"]["version"].is_string()
            && record["release"] == true
        {
            let products = Products::read(out, RECORD)?;
            let seal = products.seal(&serde_json::to_vec(&(game, target))?);
            return Ok(Some(if record["products"] == seal {
                Previous::Release(seal)
            } else {
                Previous::Unverified(seal)
            }));
        }
    }
    Err(format!(
        "thrum export refused: {} already holds something that is not an export of {game} for {target}. Choose another folder with --out, or empty it.",
        out.display()
    ).into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use thrum_test_support::Scratch;

    fn mark(path: &Path, payload: &str) -> Result<()> {
        fs::write(path.join("index.html"), payload)?;
        seal(
            path,
            &mut json!({"game":"one","target":"web","release":true,"tool":{"version":"1"}}),
        )
    }

    #[test]
    fn a_cleanup_error_leaves_the_new_export_visible() -> Result<()> {
        let scratch = Scratch::new("retire-previous-export");
        let out = scratch.join("out");
        fs::create_dir(&out)?;
        mark(&out, "first")?;
        let next = Staging::new(&out, "one", "web")?;
        mark(next.folder(), "second")?;
        let installed = next.publish()?;
        // Simulate a cleanup refusal without relying on process permissions.
        let previous = installed.displaced.previous().expect("replaced folder");
        fs::rename(previous, scratch.join("held"))?;
        fs::write(previous, "busy")?;
        assert!(installed.displaced.remove_previous().is_some());
        assert_eq!(fs::read_to_string(out.join("index.html"))?, "second");
        Ok(())
    }

    #[test]
    fn only_a_complete_export_replaces_the_last_complete_folder() -> Result<()> {
        let scratch = Scratch::new("publish-web");
        let out = scratch.join("out");
        let prepare = || Staging::new(&out, "one", "web");
        let first = prepare()?;
        mark(first.folder(), "before")?;
        assert!(first.publish()?.displaced.remove_previous().is_none());
        let absent = prepare()?;
        fs::remove_dir(absent.folder())?;
        assert!(absent.publish().is_err());
        assert_eq!(fs::read_to_string(out.join("index.html"))?, "before");
        let next = prepare()?;
        let candidate = next.folder().to_owned();
        mark(next.folder(), "after")?;
        let installed = next.publish()?;
        let previous = installed.displaced.previous().expect("replaced a folder");
        assert_eq!(fs::read_to_string(previous.join("index.html"))?, "before");
        assert_eq!(fs::read_to_string(out.join("index.html"))?, "after");
        assert!(installed.displaced.remove_previous().is_none());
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
    fn a_late_author_file_refuses_replacement_even_with_an_intact_marker() -> Result<()> {
        let scratch = Scratch::new("export-concurrent-addition");
        let out = scratch.join("out");
        fs::create_dir(&out)?;
        mark(&out, "first")?;
        let stage = Staging::new(&out, "one", "web")?;
        mark(stage.folder(), "next")?;
        fs::create_dir(out.join("notes"))?;
        fs::write(out.join("notes/todo"), "keep")?;
        assert!(stage.publish().is_err());
        assert_eq!(fs::read_to_string(out.join("index.html"))?, "first");
        assert_eq!(fs::read_to_string(out.join("notes/todo"))?, "keep");
        Ok(())
    }

    #[test]
    fn modified_products_are_retained_even_when_their_size_is_unchanged() -> Result<()> {
        let scratch = Scratch::new("export-local-edit");
        let out = scratch.join("out");
        fs::create_dir(&out)?;
        mark(&out, "first")?;
        fs::write(out.join("index.html"), "local")?;
        let stage = Staging::new(&out, "one", "web")?;
        mark(stage.folder(), "next")?;
        let installed = stage.publish()?;
        let prior = installed.displaced.previous().unwrap().to_path_buf();
        let mut reply = json!({"advice":"original"});
        installed.retire(&mut reply);
        assert!(
            reply["advice"]
                .as_str()
                .unwrap()
                .contains(&prior.display().to_string())
        );
        assert!(reply["advice"].as_str().unwrap().starts_with("original"));
        assert_eq!(fs::read_to_string(prior.join("index.html"))?, "local");
        assert_eq!(fs::read_to_string(out.join("index.html"))?, "next");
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
