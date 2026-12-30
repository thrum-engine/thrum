use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};

use js_sys::{Array, Promise, Uint8Array};
use wasm_bindgen::{JsCast as _, JsValue, prelude::wasm_bindgen};
use wasm_bindgen_futures::{JsFuture, spawn_local};

use super::browser_keys::{self, Preference};
use crate::Error;
use crate::definition::save::{HEADER_BYTES, MAX_PAYLOAD, SlotBytes};

// The database is scoped to the page's origin and the game's package name.
// A write completes only when its transaction commits, not when put succeeds.
#[wasm_bindgen(inline_js = "
function open(name) {
    return new Promise((ok, fail) => {
        const request = indexedDB.open('thrum-saves:' + name, 1);
        request.onupgradeneeded = () => request.result.createObjectStore('slots');
        request.onsuccess = () => ok(request.result);
        request.onerror = () => fail(request.error);
        request.onblocked = () => fail(new Error('save database upgrade is blocked'));
    });
}
export async function readSlots(name) {
    const db = await open(name);
    try {
        return await new Promise((ok, fail) => {
            const tx = db.transaction('slots', 'readonly');
            const cursor = tx.objectStore('slots').openCursor();
            const rows = [];
            cursor.onsuccess = () => {
                const row = cursor.result;
                if (row) {
                    // A value that holds no bytes is a slot the game cannot read, like any other.
                    if (typeof row.key === 'string')
                        rows.push([row.key, row.value instanceof Uint8Array ? row.value : null]);
                    row.continue();
                }
            };
            tx.oncomplete = () => ok(rows);
            tx.onabort = tx.onerror = () => fail(tx.error || new Error('invalid saved slot'));
        });
    } finally { db.close(); }
}
export async function writeSlot(name, slot, bytes, aside) {
    const db = await open(name);
    try {
        return await new Promise((ok, fail) => {
            const tx = db.transaction('slots', 'readwrite');
            let saved;
            const slots = tx.objectStore('slots');
            const write = () => bytes === null ? slots.delete(slot) : slots.put(bytes, slot);
            if (aside === undefined) write();
            else {
                // The old value takes its other name in the transaction that replaces it.
                const old = slots.get(slot);
                old.onsuccess = () => {
                    if (old.result === undefined) { write(); return; }
                    // Each tab has a different cache. Reserve the actual name in this transaction.
                    const base = aside.replace(/-[0-9]+$/, '');
                    let suffix = 1;
                    function reserve(name) {
                        const taken = slots.getKey(name);
                        taken.onsuccess = () => {
                            if (taken.result !== undefined) {
                                reserve(base + '-' + (++suffix));
                                return;
                            }
                            slots.add(old.result, name);
                            saved = [name, old.result];
                            write();
                        };
                    }
                    reserve(aside);
                };
            }
            tx.oncomplete = () => ok(saved);
            tx.onabort = tx.onerror = () => fail(tx.error || new Error('slot write aborted'));
        });
    } finally { db.close(); }
}
")]
extern "C" {
    #[wasm_bindgen(js_name = readSlots)]
    fn read_slots(game: &str) -> Promise;
    #[wasm_bindgen(js_name = writeSlot)]
    fn write_slot(game: &str, slot: &str, bytes: JsValue, aside: Option<String>) -> Promise;
}

#[derive(Clone)]
pub(crate) struct Browser {
    game: String,
    state: Arc<Mutex<State>>,
}

/// Preferences have a reader even in games that never declare a save.
#[derive(Clone, Copy)]
enum Writer {
    Save,
    Preference,
}

#[derive(Default)]
struct State {
    /// Every value of the store, `None` for one that no game could have written.
    slots: BTreeMap<String, Option<SlotBytes>>,
    /// Slots whose value takes another name when they are next written, and which.
    aside: BTreeMap<String, String>,
    waiting: BTreeMap<String, (Writer, Option<SlotBytes>)>,
    completed: Vec<(String, Result<(), String>)>,
    failed_preferences: BTreeMap<String, String>,
    writing: bool,
}

fn stored(pair: &Array) -> Option<SlotBytes> {
    pair.get(1)
        .dyn_into::<Uint8Array>()
        .ok()
        .filter(|bytes| bytes.length() as usize <= MAX_PAYLOAD + HEADER_BYTES)
        .map(|bytes| SlotBytes(bytes.to_vec()))
}

impl Browser {
    pub(crate) async fn open(game: String) -> crate::Result<Self> {
        let values = JsFuture::from(read_slots(&game))
            .await
            .map_err(|value| error(&value))?;
        let mut state = State::default();
        for row in Array::from(&values).iter() {
            let pair = Array::from(&row);
            let name = pair
                .get(0)
                .as_string()
                .ok_or_else(|| Error::invalid("save storage", "invalid slot name"))?;
            let bytes = stored(&pair);
            state.slots.insert(name, bytes);
        }
        Ok(Self {
            game,
            state: Arc::new(Mutex::new(state)),
        })
    }

    pub(crate) fn load(
        &self,
        mut add: impl FnMut(&str, &str, crate::Result<SlotBytes>),
    ) -> crate::Result {
        let state = self
            .state
            .lock()
            .map_err(|_| Error::invalid("browser slots", "could not take a consistent snapshot"))?;
        for (name, bytes) in &state.slots {
            if let Some(logical) = browser_keys::game_slot(name, bytes.as_ref()) {
                add(
                    logical,
                    name,
                    bytes.clone().ok_or_else(|| {
                        Error::invalid(
                            name,
                            "the stored value is no save, or is larger than the save limit",
                        )
                    }),
                );
            }
        }
        Ok(())
    }

    pub(super) fn preference(&self, preference: Preference) -> &'static str {
        preference.key(&self.state.lock().expect("browser slots").slots)
    }

    pub(crate) fn read(&self, slot: &str) -> crate::Result<Option<SlotBytes>> {
        match self.state.lock().expect("browser slots").slots.get(slot) {
            None => Ok(None),
            Some(Some(bytes)) => Ok(Some(bytes.clone())),
            Some(None) => Err(Error::invalid(
                slot,
                "the stored value is no save, or is larger than the save limit",
            )),
        }
    }

    /// Keep the slot's value under another name when it is next written, and say which.
    pub(crate) fn keep_aside(&self, slot: &str, why: super::receipt::Aside) -> String {
        let mut state = self.state.lock().expect("browser slots");
        if let Some(kept) = state.aside.get(slot) {
            return kept.clone();
        }
        let base = format!("{}.{}", slot, why.word());
        let kept = std::iter::once(base.clone())
            .chain((2..=u32::MAX).map(|count| format!("{base}-{count}")))
            .find(|name| !state.slots.contains_key(name))
            .expect("an unused slot name");
        state.aside.insert(slot.to_owned(), kept.clone());
        kept
    }

    pub(super) fn write_preference(&self, slot: &str, bytes: SlotBytes) {
        self.submit(slot, Writer::Preference, Some(bytes));
    }

    pub(super) fn preference_failure(&self, slot: &str) -> Option<String> {
        self.state
            .lock()
            .expect("browser slots")
            .failed_preferences
            .remove(slot)
    }

    pub(crate) fn enqueue(&self, slot: &str, bytes: Option<SlotBytes>) {
        self.submit(slot, Writer::Save, bytes);
    }

    fn submit(&self, slot: &str, writer: Writer, bytes: Option<SlotBytes>) {
        let mut state = self.state.lock().expect("browser slots");
        if matches!(writer, Writer::Save) {
            state.completed.retain(|(written, _)| written != slot);
        }
        state.waiting.insert(slot.into(), (writer, bytes));
        if state.writing {
            return;
        }
        state.writing = true;
        drop(state);
        let browser = self.clone();
        spawn_local(async move { browser.drain().await });
    }

    pub(super) fn completed(&self) -> Vec<(String, Result<(), super::receipt::WriteFailure>)> {
        let mut state = self.state.lock().expect("browser slots");
        std::mem::take(&mut state.completed)
            .into_iter()
            .map(|(slot, result)| {
                // The browser cache changes only after the transaction commits.
                let result = result.map_err(|reason| super::receipt::WriteFailure {
                    reason,
                    published: state.slots.get(&slot).cloned().flatten(),
                });
                (browser_keys::logical(&slot).to_owned(), result)
            })
            .collect()
    }

    async fn drain(self) {
        loop {
            let next = {
                let mut state = self.state.lock().expect("browser slots");
                let Some(next) = state.waiting.pop_first() else {
                    state.writing = false;
                    return;
                };
                // The in-flight write owns this generation. Later requests stay pending.
                let aside = state.aside.remove(&next.0);
                (next, aside)
            };
            let ((slot, (writer, bytes)), aside) = next;
            let data = bytes.as_ref().map_or(JsValue::NULL, |bytes| {
                Uint8Array::from(bytes.0.as_slice()).into()
            });
            let result = JsFuture::from(write_slot(&self.game, &slot, data, aside.clone()))
                .await
                .map_err(|value| error(&value));
            let mut state = self.state.lock().expect("browser slots");
            let later = state.waiting.contains_key(&slot);
            if let Ok(kept) = &result {
                if Array::is_array(kept) {
                    let pair = Array::from(kept);
                    if let Some(name) = pair.get(0).as_string() {
                        state.slots.insert(name, stored(&pair));
                    }
                }
                if let Some(bytes) = bytes {
                    state.slots.insert(slot.clone(), Some(bytes));
                } else {
                    state.slots.remove(&slot);
                }
            } else if let Some(request) = aside {
                state.aside.entry(slot.clone()).or_insert(request);
            }
            if !later {
                let result = result.map(drop).map_err(|error| error.to_string());
                match writer {
                    Writer::Save => state.completed.push((slot, result)),
                    Writer::Preference => {
                        if let Err(why) = result {
                            state.failed_preferences.insert(slot, why);
                        }
                    }
                }
            }
        }
    }
}

fn error(value: &JsValue) -> Error {
    Error::invalid(
        "Chrome save storage",
        js_sys::Reflect::get(value, &"message".into())
            .ok()
            .and_then(|value| value.as_string())
            .unwrap_or_else(|| format!("{value:?}")),
    )
}
