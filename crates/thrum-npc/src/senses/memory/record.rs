//! Admit a sensed or reported percept and tell the current choice about the same observation.

use thrum_core::profile::Number;

use super::{Memory, MemoryConfig, Percept, PerceptId, PerceptNote};
use crate::{About, Choice};

fn renew_choice(choice: &mut Choice, known: PerceptId, note: PerceptNote) {
    if let About::Percept { id, place } = &mut choice.about
        && *id == known
    {
        *place = note.place;
    }
    if let Some(event) = note.think_now {
        choice.think_now(event);
    }
}

impl Memory {
    /// Record a percept in memory, returning its [`PerceptId`] and whether it renewed an existing
    /// percept.
    ///
    /// If `note.subject` is `Some(entity)` and memory already holds a percept of `entity`:
    /// - if `note.tick < existing.tick`, nothing changes and `(Some(existing.id), false)` is
    ///   returned;
    /// - otherwise the existing percept is renewed in place, keeping its `id` and keeping
    ///   `unbroken_since` when `sensed` was already `true` (or resetting `unbroken_since` to
    ///   `note.tick` when `sensed` was `false`).
    ///
    /// A place-only percept (`subject == None`) is never merged with an existing percept and
    /// always enters as a new percept of its own.
    pub(crate) fn note_inner(
        &mut self,
        note: PerceptNote,
        config: &MemoryConfig,
        choice: Option<&mut Choice>,
    ) -> (Option<PerceptId>, bool) {
        let strength = note.strength.clamp(Number::ZERO, Number::ONE);
        if let Some(subject) = note.subject
            && let Some(existing) = self
                .percepts
                .iter_mut()
                .find(|p| p.subject == Some(subject))
        {
            if note.tick < existing.tick {
                return (Some(existing.id), false);
            }
            existing.place = note.place;
            existing.tick = note.tick;
            existing.sense = note.sense;
            existing.strength = strength;
            if !existing.sensed {
                existing.unbroken_since = note.tick;
            }
            existing.sensed = true;
            if let Some(choice) = choice {
                renew_choice(choice, existing.id, note);
            }
            return (Some(existing.id), true);
        }

        if config.capacity == 0 {
            return (None, false);
        }

        if self.percepts.len() >= config.capacity {
            // Evict the percept sensed longest ago; break ties by earliest identity.
            if let Some((oldest_idx, _)) = self
                .percepts
                .iter()
                .enumerate()
                .min_by_key(|(_, p)| (p.tick, p.id))
            {
                self.percepts.remove(oldest_idx);
            }
        }

        let id = PerceptId(self.next_id);
        self.next_id = self.next_id.wrapping_add(1);
        self.percepts.push(Percept {
            id,
            subject: note.subject,
            place: note.place,
            tick: note.tick,
            sense: note.sense,
            strength,
            sensed: true,
            unbroken_since: note.tick,
        });
        if let (Some(event), Some(choice)) = (note.think_now, choice) {
            choice.think_now(event);
        }
        (Some(id), false)
    }

    /// Record a told (hearsay) percept in memory.
    ///
    /// Returns `(id, renewed, refused)`. If memory already holds a percept of `note.subject`
    /// whose tick is newer than or equal to `note.tick`, keeps the existing percept untouched and
    /// returns `(Some(existing.id), false, true)`. Otherwise replaces it in place (keeping its
    /// [`PerceptId`]) or inserts a new percept with `sensed = false`.
    pub(crate) fn note_told(
        &mut self,
        note: PerceptNote,
        config: &MemoryConfig,
        choice: Option<&mut Choice>,
    ) -> (Option<PerceptId>, bool, bool) {
        let strength = note.strength.clamp(Number::ZERO, Number::ONE);
        if let Some(subject) = note.subject
            && let Some(existing) = self
                .percepts
                .iter_mut()
                .find(|p| p.subject == Some(subject))
        {
            if note.tick <= existing.tick {
                return (Some(existing.id), false, true);
            }
            existing.place = note.place;
            existing.tick = note.tick;
            existing.sense = note.sense;
            existing.strength = strength;
            existing.sensed = false;
            existing.unbroken_since = note.tick;
            if let Some(choice) = choice {
                renew_choice(choice, existing.id, note);
            }
            return (Some(existing.id), true, false);
        }

        if config.capacity == 0 {
            return (None, false, false);
        }

        if self.percepts.len() >= config.capacity
            && let Some((oldest_idx, _)) = self
                .percepts
                .iter()
                .enumerate()
                .min_by_key(|(_, p)| (p.tick, p.id))
        {
            self.percepts.remove(oldest_idx);
        }

        let id = PerceptId(self.next_id);
        self.next_id = self.next_id.wrapping_add(1);
        self.percepts.push(Percept {
            id,
            subject: note.subject,
            place: note.place,
            tick: note.tick,
            sense: note.sense,
            strength,
            sensed: false,
            unbroken_since: note.tick,
        });
        if let (Some(event), Some(choice)) = (note.think_now, choice) {
            choice.think_now(event);
        }
        (Some(id), false, false)
    }

    /// Write a percept from a game rule into memory, returning its [`PerceptId`].
    ///
    /// If memory already holds a percept of the same subject with a newer tick, nothing changes
    /// and the existing percept's id is returned. Returns `None` only when `config.capacity` is
    /// zero and no matching percept is held.
    pub fn note(
        &mut self,
        note: PerceptNote,
        config: &MemoryConfig,
        choice: Option<&mut Choice>,
    ) -> Option<PerceptId> {
        self.note_inner(note, config, choice).0
    }
}
