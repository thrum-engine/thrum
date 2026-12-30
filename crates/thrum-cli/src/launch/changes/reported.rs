//! Change the watched compiler inputs only with the build that found them.
//! A save during a build stays visible to the next poll.

use super::{Changes, Check, Edition, Files, Result, Stamp, fs};
use crate::direct::Reported;
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, path::PathBuf, time::SystemTime};

// The bytes admitted with each generated path. Compare only after a save
// changed its stamp, never in the idle loop.
pub(super) type Expanded = BTreeMap<PathBuf, (Stamp, [u8; 32])>;

struct Watch {
    expanded: Expanded,
    tried: Files,
}

pub(in crate::launch) struct Discovery {
    watch: Watch,
    revised: Edition,
}

impl Changes {
    fn raced<T>(&self) -> Result<T> {
        self.retry.set(true);
        Err("the game files changed while the compiler was discovering its inputs. Wait for the save to finish and retry".into())
    }

    fn discover(&self, report: &Reported) -> Result<Option<Watch>> {
        let mut expanded = Expanded::new();
        for file in report.paths(&self.workspace) {
            let previous = self.expanded.get(&file);
            let current = self.tried.get(&file).and_then(|entry| entry.compiler);
            if self.external.contains(&file) || (previous.is_none() && current.is_some()) {
                continue;
            }
            if let Some(&prior) = previous
                && current == Some(prior.0)
            {
                expanded.insert(file, prior);
                continue;
            }
            let stamp = Stamp::file(&fs::metadata(&file)?);
            if stamp.after(report.began()) {
                return self.raced();
            }
            let digest: [u8; 32] = Sha256::digest(fs::read(&file)?).into();
            // The dependency may already have compiled on a refused host
            // attempt. A newer save can legitimately be fresh on retry.
            if previous
                .is_some_and(|(then, before)| stamp.modified <= then.modified && digest != *before)
                && report.reused(&self.workspace, &file)
            {
                return Err(format!("Cargo reused a dependency after {} changed. Save that file with a new modification time and reload", file.display()).into());
            }
            expanded.insert(file, (stamp, digest));
        }
        // A missing report is no evidence that a former input was retired.
        if !report.complete() {
            for (file, observation) in &self.expanded {
                expanded.entry(file.clone()).or_insert(*observation);
            }
        }
        if expanded == self.expanded {
            return Ok(None);
        }
        let mut tried = self.tried.clone();
        for file in self
            .expanded
            .keys()
            .filter(|file| !expanded.contains_key(*file))
        {
            if !self.external.contains(file)
                && let Some(readers) = tried.get_mut(file)
            {
                readers.compiler = None;
                if readers.asset.is_none() {
                    tried.remove(file);
                }
            }
        }
        for (file, &(stamp, _)) in &expanded {
            tried.entry(file.clone()).or_default().compiler = Some(stamp);
        }
        Ok(Some(Watch { expanded, tried }))
    }

    pub(in crate::launch) fn restarted(&mut self, report: &Reported) -> Result<()> {
        if let Some(next) = self.discover(report)? {
            self.tried = next.tried;
            self.expanded = next.expanded;
        }
        Ok(())
    }

    /// Check the edition that was compiled before adjusting its file set.
    /// A newly reported input needs a first observation. Refuse to attribute
    /// a save made during the build to bytes the compiler may not have read.
    pub(in crate::launch) fn built(
        &self,
        edition: &Edition,
        check: Check,
        report: &Reported,
    ) -> Result<Option<Discovery>> {
        let next = if let Some(watch) = self.discover(report)? {
            let revised = self.edition(&watch.tried, false)?;
            for file in watch
                .expanded
                .keys()
                .filter(|file| !self.expanded.contains_key(*file))
            {
                let stamp = Stamp::file(&fs::metadata(file)?);
                if Some(stamp) != watch.tried[file].compiler {
                    return self.raced();
                }
            }
            Some(Discovery { watch, revised })
        } else {
            None
        };
        self.verify(edition, check)?;
        Ok(next)
    }

    pub(in crate::launch) fn installed(&mut self, edition: &mut Edition, next: Option<Discovery>) {
        if let Some(Discovery {
            watch: next,
            revised,
        }) = next
        {
            // Content, assets and the accepted replay records keep their own receipts.
            edition.code = revised.code;
            edition.fixed = revised.fixed;
            edition.inputs = revised.inputs;
            self.tried = next.tried;
            self.expanded = next.expanded;
        }
    }
}

impl Stamp {
    fn after(self, before: SystemTime) -> bool {
        #[cfg(unix)]
        if let Ok(time) = before.duration_since(SystemTime::UNIX_EPOCH)
            && let Ok(seconds) = i64::try_from(time.as_secs())
        {
            return (self.changed.1, self.changed.2) >= (seconds, i64::from(time.subsec_nanos()));
        }
        self.modified.is_some_and(|modified| modified >= before)
    }
}
