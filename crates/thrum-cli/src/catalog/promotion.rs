//! A save can precede its filesystem notice. Compare the cooker's own
//! persisted fingerprints under the same gate as publication. This check
//! asks only on explicit reload. Another command of this game may have cooked the save.
use super::{Assets, tell_notes};
use crate::metadata;
use std::{
    collections::BTreeMap,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{
        Arc, Condvar, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};
use thrum_asset::{AssetStore, ContentHash, Head};
use thrum_cook::{DevServer, Publications, StatCache, watch_when};

#[derive(Default)]
struct Progress {
    gate: Mutex<()>,
    next: Condvar,
}

impl Progress {
    fn completed(&self) {
        self.next.notify_all();
    }
}

impl Assets {
    pub(crate) fn watch(
        &self,
        directory: &Path,
        legacy: Option<&Path>,
        serve: bool,
    ) -> crate::Result<AssetWatch> {
        metadata::admit_cook(directory, legacy)?;
        let publications = Arc::new(Publications::default());
        let mut cooker = self.open_cooker()?;
        publications.announce(cooker.generation());
        let server = serve
            .then(|| {
                DevServer::start(
                    "127.0.0.1:0",
                    cooker.store().clone(),
                    Arc::clone(&publications),
                )
            })
            .transpose()?;
        let source = self.root.clone();
        let directory = directory.to_owned();
        let legacy = legacy.map(Path::to_owned);
        let stop = Arc::new(AtomicBool::new(false));
        let stopping = Arc::clone(&stop);
        let progress = Arc::new(Progress::default());
        let admission = Arc::clone(&progress);
        let thread = thread::Builder::new()
            .name("asset cook".into())
            .spawn(move || {
                let mut last_refusal = None;
                let admit = || {
                    let permit = admission.gate.lock();
                    let permit = permit.unwrap_or_else(PoisonError::into_inner);
                    if let Err(error) = metadata::admit_cook(&directory, legacy.as_deref()) {
                        let error = error.to_string();
                        if last_refusal.as_ref() != Some(&error) {
                            let _reported = writeln!(io::stderr().lock(), "{error}");
                            last_refusal = Some(error);
                        }
                        return None;
                    }
                    last_refusal = None;
                    Some(permit)
                };
                let result = watch_when(&mut cooker, &source, &stopping, admit, |event| {
                    admission.completed();
                    match &event.report {
                        Ok(report) => {
                            if let Some(head) = report.published.or(report.followed) {
                                publications.announce(head.generation);
                            }
                            let _reported = report.failed.iter().try_for_each(|(asset, error)| {
                                writeln!(io::stderr().lock(), "{asset}: {error}")
                            });
                            let _reported = tell_notes(report);
                        }
                        Err(error) => {
                            let _reported = writeln!(io::stderr().lock(), "{error}");
                        }
                    }
                });
                if let Err(error) = result {
                    let _reported = writeln!(io::stderr().lock(), "{error}");
                }
            })?;
        Ok(AssetWatch {
            store: AssetStore::new(self.output.join("store")),
            server,
            progress,
            stop,
            thread: Some(thread),
        })
    }
}

pub(crate) struct AssetWatch {
    store: AssetStore,
    server: Option<DevServer>,
    progress: Arc<Progress>,
    stop: Arc<AtomicBool>,
    thread: Option<thread::JoinHandle<()>>,
}

impl AssetWatch {
    /// A rebuild's SDK check cannot refuse a pin while a previously admitted
    /// cook is still writing or announcing its generation.
    pub(crate) fn admission(&self) -> MutexGuard<'_, ()> {
        // The gate holds nothing a panic could leave half done.
        let gate = self.progress.gate.lock();
        gate.unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn origin(&self) -> Option<String> {
        self.server
            .as_ref()
            .map(|server| format!("http://{}", server.address()))
    }
}

impl Drop for AssetWatch {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _joined = thread.join();
        }
    }
}

fn art(mut files: BTreeMap<PathBuf, ContentHash>) -> BTreeMap<PathBuf, ContentHash> {
    files.retain(|name, _| {
        !(super::is_shader(name)
            || super::is_effect(name)
            || name.starts_with("content") && name.extension().is_some_and(|ext| ext == "ron"))
    });
    files
}

impl AssetWatch {
    pub(crate) fn published(&self) -> u64 {
        self.store
            .read_head()
            .ok()
            .flatten()
            .map_or(0, |head| head.generation)
    }
}

impl Assets {
    pub(crate) fn head(&self) -> crate::Result<Option<Head>> {
        Ok(AssetStore::new(self.output.join("store")).read_head()?)
    }

    /// Require a completed, successful cycle including these source bytes.
    /// The cooker's hashes also cover reused products and same-generation
    /// saves. A failure keeps its prior HEAD and must never look successful.
    pub(crate) fn synchronized(&self, watch: &AssetWatch) -> crate::Result<Option<Head>> {
        if !self.has_sheets() {
            return self.head();
        }
        let cache = self.output.join("store/stat-cache.bin");
        let deadline = Instant::now() + Duration::from_secs(10);
        let progress = &watch.progress;
        loop {
            let gate = watch.admission();
            let mut scanned = StatCache::load(&cache);
            let head = self.head()?;
            let result = scanned
                .outcome(head)
                .map(|result| result.map_err(str::to_owned));
            let cooked = art(scanned.files());
            let counts = scanned.scan_all(&self.root)?;
            if counts.unstable == 0
                && cooked == art(scanned.files())
                && let Some(result) = result
                && self.head()? == head
            {
                result.map_err(|why| format!("asset cook refused: {why}"))?;
                return Ok(head);
            }
            if Instant::now() >= deadline {
                return Err("the asset cooker has not yet published this save; retry after the source files settle".into());
            }
            // Yield the gate to the watcher, including its admission check.
            // Re-read after the next cycle, in case another save overtook us.
            let _progress = progress
                .next
                .wait_timeout(gate, Duration::from_millis(250))
                .expect("asset cook progress");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fs;
    use std::sync::Arc;
    use thrum_test_support::Scratch;

    #[test]
    fn only_a_matching_head_can_certify_another_cookers_sources() -> crate::Result<()> {
        let root = Scratch::new("other-cooker");
        let mut assets = Assets::empty(root.path());
        assets.sheets.push("hero".to_owned());
        let mut other = assets.open_cooker()?;
        let source = assets.root.join("hero.png");
        let watch = AssetWatch {
            store: other.store().clone(),
            server: None,
            progress: Arc::default(),
            stop: Arc::default(),
            thread: None,
        };
        fs::write(&source, "bad png")?;
        assert!(
            other
                .cook_all()?
                .failed
                .iter()
                .any(|(name, _)| name.contains("hero"))
        );
        assert!(assets.synchronized(&watch).is_err());
        let fixed = image::RgbaImage::from_pixel(8, 8, image::Rgba([1, 2, 3, 255]));
        fixed.save(&source)?;
        let first = other.cook_all()?.published.expect("first publication");
        assert_eq!(assets.synchronized(&watch)?, Some(first));
        assert_eq!(watch.published(), first.generation);
        fs::write(&source, "refused again")?;
        assert!(
            other
                .cook_all()?
                .failed
                .iter()
                .any(|(name, _)| name.contains("hero"))
        );
        assert_eq!(assets.head()?, Some(first));
        assert!(
            assets
                .synchronized(&watch)
                .unwrap_err()
                .to_string()
                .contains("hero")
        );
        fixed.save(&source)?;
        assert_eq!(other.cook_all()?.failed, Vec::new());
        assert_eq!(assets.synchronized(&watch)?, Some(first));
        let cache = assets.output.join("store/stat-cache.bin");
        let mut different = first;
        different.epoch = different.epoch.wrapping_add(1);
        assert!(StatCache::load(&cache).outcome(Some(different)).is_none());
        let mut bytes = fs::read(&cache)?;
        *bytes.last_mut().expect("check") ^= 1;
        fs::write(&cache, bytes)?;
        assert!(StatCache::load(&cache).outcome(Some(first)).is_none());
        Ok(())
    }
}
