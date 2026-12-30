//! The files a game keeps for its player on a native machine: save slots, settings and bindings.
//!
//! A write never runs on the thread that asks for it, which is the thread that draws. The last bytes given for a
//! file win. They reach the disk in a file of their own before they take the kept file's name, so whatever stops
//! the game leaves the old file or the new one. Dropping the `Disk`, or ending the process, waits for them.
//!
//! A file the game could not read is never written over. The first write after `keep_aside` moves it to a name
//! beside the new one.

use std::{
    collections::BTreeMap,
    io::{Read as _, Write as _},
    path::{Path, PathBuf},
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
};

use in_flight::LONGEST;

/// A clone writes to the same files in the same order.
#[derive(Clone, Default)]
pub(crate) struct Disk(Arc<Shared>);

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    idle: Condvar,
}

/// One outcome per file. A newer request supersedes the notification, but
/// the last successful rename remains the fallback until its owner polls.
#[derive(Default)]
struct Receipt {
    published: Option<Arc<[u8]>>,
    outcome: Option<std::io::Result<()>>,
}

pub(super) struct Failure {
    pub(super) error: std::io::Error,
    pub(super) published: Option<Arc<[u8]>>,
}

#[derive(Default)]
struct State {
    waiting: BTreeMap<PathBuf, Arc<[u8]>>,
    writing: Option<(PathBuf, Arc<[u8]>)>,
    /// Files to move out of the way of their next write, and where to.
    aside: BTreeMap<PathBuf, PathBuf>,
    /// Reserved by the generation the writer took. The next request must get a new name.
    reserved: Option<PathBuf>,
    receipts: BTreeMap<PathBuf, Receipt>,
    running: Option<in_flight::Writer>,
}

impl Disk {
    fn state(&self) -> MutexGuard<'_, State> {
        self.0.state()
    }

    /// The bytes last given for this file, or the ones on the disk. `None` when there is no such file.
    ///
    /// # Errors
    /// The file cannot be read, or holds more than `limit` bytes.
    pub(crate) fn read(&self, path: &Path, limit: usize) -> std::io::Result<Option<Vec<u8>>> {
        let state = self.state();
        let given = state.waiting.get(path).or_else(|| {
            state
                .writing
                .as_ref()
                .filter(|(writing, _)| writing == path)
                .map(|(_, bytes)| bytes)
        });
        if let Some(bytes) = given {
            return Ok(Some(bytes.to_vec()));
        }
        drop(state);
        let file = match std::fs::File::open(path) {
            Ok(file) => file,
            Err(why) if why.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(why) => return Err(why),
        };
        let mut bytes = Vec::new();
        file.take(limit as u64 + 1).read_to_end(&mut bytes)?;
        if bytes.len() > limit {
            return Err(std::io::Error::other("the file is larger than its limit"));
        }
        Ok(Some(bytes))
    }

    /// Write these bytes in place of any still waiting for the same file.
    pub(crate) fn write(&self, path: PathBuf, bytes: impl Into<Arc<[u8]>>) {
        let mut state = self.state();
        if let Some(receipt) = state.receipts.get_mut(&path) {
            receipt.outcome = None;
        }
        state.waiting.insert(path, bytes.into());
        if state.running.is_some() {
            return;
        }
        state.running = Some(in_flight::begin());
        drop(state);
        let shared = Arc::clone(&self.0);
        let started = std::thread::Builder::new()
            .name("thrum saves".into())
            .spawn(move || shared.drain());
        if started.is_err() {
            // A machine with no thread to spare still keeps the player's progress.
            self.0.drain();
        }
    }

    /// Move the file at `path` out of the way of its next write, and say where it will be.
    pub(crate) fn keep_aside(&self, path: &Path, why: super::receipt::Aside) -> PathBuf {
        let mut state = self.state();
        if let Some(kept) = state.aside.get(path) {
            return kept.clone();
        }
        let kept = available(path, why.word(), state.reserved.as_deref());
        state.aside.insert(path.to_owned(), kept.clone());
        kept
    }

    /// The writes that ended since this was last asked. One replaced by later bytes is not among them.
    pub(super) fn completed(&self) -> Vec<(PathBuf, Result<(), Failure>)> {
        let mut completed = Vec::new();
        self.state().receipts.retain(|path, receipt| {
            let Some(result) = receipt.outcome.take() else {
                return true;
            };
            let result = result.map_err(|error| Failure {
                error,
                published: receipt.published.take(),
            });
            completed.push((path.clone(), result));
            false
        });
        completed
    }

    /// Wait until nothing is left to write.
    pub(crate) fn wait(&self) {
        let state = self.state();
        drop(
            self.0
                .idle
                .wait_timeout_while(state, LONGEST, |state| state.running.is_some()),
        );
    }
}

impl Drop for Disk {
    fn drop(&mut self) {
        self.wait();
    }
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn drain(&self) {
        self.drain_with(replace);
    }

    fn drain_with(
        &self,
        mut write: impl FnMut(&Path, &[u8], Option<&Path>) -> std::io::Result<()>,
    ) {
        let mut state = self.state();
        while let Some((path, bytes)) = state.waiting.pop_first() {
            state.writing = Some((path.clone(), Arc::clone(&bytes)));
            // Move the entire request out. An older completion never clears a newer generation.
            let aside = state.aside.remove(&path);
            state.reserved.clone_from(&aside);
            drop(state);
            let result = write(&path, &bytes, aside.as_deref());
            state = self.state();
            state.writing = None;
            state.reserved = None;
            if result.is_err()
                && let Some(request) = aside
            {
                state.aside.entry(path.clone()).or_insert(request);
            }
            let latest = !state.waiting.contains_key(&path);
            let receipt = state.receipts.entry(path).or_default();
            if result.is_ok() {
                receipt.published = Some(bytes);
            }
            receipt.outcome = latest.then_some(result);
        }
        let _finished = state.running.take();
        drop(state);
        self.idle.notify_all();
    }
}

/// Put `bytes` at `path` whole, keeping the file there now under `aside` when one is named.
fn replace(path: &Path, bytes: &[u8], aside: Option<&Path>) -> std::io::Result<()> {
    let folder = path
        .parent()
        .filter(|folder| !folder.as_os_str().is_empty());
    if let Some(folder) = folder {
        std::fs::create_dir_all(folder)?;
    }
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let next = path.with_file_name(format!(".{name}-{}.tmp", std::process::id()));
    let write = || {
        let mut file = std::fs::File::create(&next)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        let kept = aside.map(|aside| keep(path, aside)).transpose()?.flatten();
        std::fs::rename(&next, path).inspect_err(|_| {
            if let Some(kept) = kept {
                put_back(&kept, path);
            }
        })
    };
    write().inspect_err(|_| drop(std::fs::remove_file(&next)))
}

/// Give the file at `path` its second name, and say which it got. A link leaves the file in place until the new
/// one takes its first name.
fn keep(path: &Path, aside: &Path) -> std::io::Result<Option<PathBuf>> {
    let aside = if aside.symlink_metadata().is_ok() {
        let word = aside.file_stem().and_then(|stem| stem.to_str());
        let word = word.and_then(|stem| stem.rsplit_once('.'));
        let word = word.map_or("kept", |(_, word)| {
            word.trim_end_matches(|at: char| at.is_ascii_digit() || at == '-')
        });
        free_name(path, word)
    } else {
        aside.to_owned()
    };
    match std::fs::hard_link(path, &aside) {
        Ok(()) => Ok(Some(aside)),
        // Nothing to keep: the file went away after it was read.
        Err(why) if why.kind() == std::io::ErrorKind::NotFound => Ok(None),
        // Never rename over a backup another writer just committed.
        Err(why) if why.kind() == std::io::ErrorKind::AlreadyExists => Err(why),
        // A folder, or a volume without links.
        Err(_) => std::fs::rename(path, &aside).map(|()| Some(aside)),
    }
}

/// Undo `keep`. The second name is dropped only once the file has its first again, so the player's one copy
/// never goes.
fn put_back(kept: &Path, path: &Path) {
    // When both names are the same file already, this does nothing.
    drop(std::fs::rename(kept, path));
    if path.symlink_metadata().is_ok() {
        drop(std::fs::remove_file(kept));
    }
}

/// `best.save` is kept as `best.unreadable.save`, or `best.unreadable-2.save` when that name is taken.
fn free_name(path: &Path, word: &str) -> PathBuf {
    available(path, word, None)
}

fn available(path: &Path, word: &str, reserved: Option<&Path>) -> PathBuf {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let kind = path.extension().unwrap_or_default().to_string_lossy();
    (1..=u32::MAX)
        .map(|count| {
            let count = if count == 1 {
                String::new()
            } else {
                format!("-{count}")
            };
            path.with_file_name(format!("{stem}.{word}{count}.{kind}"))
        })
        .find(|name| Some(name.as_path()) != reserved && name.symlink_metadata().is_err())
        .expect("an unused file name")
}

/// Ending the process waits for the writes under way, however it ends: the Mac's Quit command and
/// `std::process::exit` run no destructor.
mod in_flight {
    /// A stuck disk cannot keep a closed game alive.
    pub(super) const LONGEST: std::time::Duration = std::time::Duration::from_secs(10);
    use std::sync::{
        Condvar, Mutex, Once, PoisonError,
        atomic::{AtomicUsize, Ordering},
    };

    // Writers and their files belong to each Disk. The process only needs to know
    // when the last writer has left, even if it exits without dropping its Disks.
    static WRITERS: AtomicUsize = AtomicUsize::new(0);
    static GATE: Mutex<()> = Mutex::new(());
    static NONE: Condvar = Condvar::new();

    pub(super) struct Writer(());

    pub(super) fn begin() -> Writer {
        static WAIT: Once = Once::new();
        WAIT.call_once(wait_at_exit);
        let _gate = GATE.lock().unwrap_or_else(PoisonError::into_inner);
        WRITERS.fetch_add(1, Ordering::Relaxed);
        Writer(())
    }

    impl Drop for Writer {
        fn drop(&mut self) {
            let _gate = GATE.lock().unwrap_or_else(PoisonError::into_inner);
            if WRITERS.fetch_sub(1, Ordering::Relaxed) == 1 {
                NONE.notify_all();
            }
        }
    }

    #[expect(
        unsafe_code,
        reason = "C's exit is the one hook every way of quitting runs"
    )]
    fn wait_at_exit() {
        unsafe extern "C" {
            fn atexit(callback: extern "C" fn()) -> i32;
        }
        // SAFETY: `wait` is a plain function with C's calling convention that unwinds nowhere: a poisoned
        // lock is taken as it is. If C has no room for it, `Drop` still waits on the ordinary way out.
        let _refused = unsafe { atexit(wait) };
    }

    extern "C" fn wait() {
        let gate = GATE.lock().unwrap_or_else(PoisonError::into_inner);
        drop(NONE.wait_timeout_while(gate, LONGEST, |()| WRITERS.load(Ordering::Relaxed) != 0));
    }
}

#[cfg(test)]
mod tests;
