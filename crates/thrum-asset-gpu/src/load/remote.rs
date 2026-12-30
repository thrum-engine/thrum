//! Choose the remote products to draw. Sleeping and uploading must agree about
//! a retained publication, the device that fetched it and the scene's demand.
use super::{Confirmed, Demand, Loader, Mailbox, ResidentSet, RestoreAttempt};
use crate::staging;
use std::sync::{Arc, atomic::AtomicBool};
use thrum_asset::{Head, ProfileChoice, RemoteGeneration};
use thrum_render::products::RemoteFeed;

/// Serial zero is a real feed entry. A retained publication has no feed serial.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Arrival {
    Retained,
    Feed(u64),
}

/// A change to the products already drawn or to the current request requires
/// another preparation, even when the publication itself has not changed.
struct Considered {
    arrival: Arrival,
    drawn: Option<Head>,
    resident: Demand,
    requested: Demand,
}

impl Considered {
    fn new(arrival: Arrival, confirmed: &Confirmed, requested: Demand) -> Self {
        Self {
            arrival,
            drawn: confirmed.head,
            resident: confirmed.demand.clone(),
            requested,
        }
    }

    fn covers(&self, arrival: Arrival, confirmed: &Confirmed, requested: &Demand) -> bool {
        self.arrival == arrival
            && self.drawn == confirmed.head
            && self.resident == confirmed.demand
            && self.requested == *requested
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Restore {
    Retain,
    Refetch,
    Wait,
    Release,
    Refused,
}

/// A replacement device can retain a previous fetch only for the same choice.
/// A different publication for this device means the client has moved on.
fn priority(
    attempt: &RestoreAttempt,
    drawn: Option<Head>,
    retained_here: bool,
    fetched_here: Option<Head>,
) -> Restore {
    if attempt.refused() {
        Restore::Refused
    } else if drawn == Some(attempt.head) {
        Restore::Release
    } else if retained_here {
        Restore::Retain
    } else {
        match fetched_here {
            None => Restore::Wait,
            Some(head) if head == attempt.head => Restore::Refetch,
            Some(_) => Restore::Release,
        }
    }
}

fn compatible(generation: &RemoteGeneration, choice: &ProfileChoice) -> bool {
    generation.choice().is_none_or(|stamp| stamp == choice)
}

struct Retained {
    saved: Arc<RemoteGeneration>,
    attempt: RestoreAttempt,
}

impl Retained {
    fn step(
        &self,
        confirmed: Option<Head>,
        choice: &ProfileChoice,
        latest: Option<&RemoteGeneration>,
    ) -> Restore {
        let fetched = latest
            .filter(|g| compatible(g, choice))
            .map(RemoteGeneration::head);
        priority(
            &self.attempt,
            confirmed,
            compatible(&self.saved, choice),
            fetched,
        )
    }
}

enum Work {
    ReportWrongChoice,
    Consider(Demand),
}

pub(crate) struct Remote {
    loader: Loader,
    feed: RemoteFeed,
    seen: Option<Considered>,
    confirmed: Confirmed,
    filler: Option<staging::Filler>,
    restore: Option<Retained>,
    refused_restore: Option<Head>,
    reported: Option<Arrival>,
}

impl Remote {
    pub(crate) fn new(
        loader: Loader,
        feed: RemoteFeed,
        confirmed: Confirmed,
        retained: Option<Arc<RemoteGeneration>>,
    ) -> Self {
        let restore = retained.map(|saved| {
            let attempt = RestoreAttempt::new(saved.head());
            Retained { saved, attempt }
        });
        Self {
            loader,
            feed,
            confirmed,
            restore,
            seen: None,
            filler: None,
            refused_restore: None,
            reported: None,
        }
    }

    pub(crate) fn confirm(&mut self, set: &ResidentSet) {
        self.confirmed = Loader::confirm(set);
    }

    // Never let an earlier choice diagnostic suppress compatible bytes. After
    // a device change the same retained publication can be fetched again.
    fn work(&self, arrival: Arrival, generation: &RemoteGeneration) -> Option<Work> {
        if !compatible(generation, &self.loader.choice) {
            return (self.reported != Some(arrival)).then_some(Work::ReportWrongChoice);
        }
        if self.refused_restore == Some(generation.head()) {
            return None;
        }
        let demand = self.loader.config.demand();
        if self
            .seen
            .as_ref()
            .is_some_and(|seen| seen.covers(arrival, &self.confirmed, &demand))
        {
            return None;
        }
        Some(Work::Consider(demand))
    }

    pub(crate) fn settled(&self) -> bool {
        if self.filler.is_some() {
            return false;
        }
        let latest = self.feed.latest();
        if let Some(retained) = &self.restore {
            let next = latest.as_ref().map(|(_, g)| g.as_ref());
            return retained.step(self.confirmed.head, &self.loader.choice, next) == Restore::Wait;
        }
        latest.is_none_or(|(serial, generation)| {
            self.work(Arrival::Feed(serial), &generation).is_none()
        })
    }

    fn select(&mut self) -> Option<(Arrival, Arc<RemoteGeneration>)> {
        let latest = self.feed.latest();
        if let Some(retained) = &mut self.restore {
            let next = latest.as_ref().map(|(_, g)| g.as_ref());
            let step = retained.step(self.confirmed.head, &self.loader.choice, next);
            match step {
                Restore::Release | Restore::Refused => {
                    if step == Restore::Refused {
                        self.refused_restore = Some(retained.attempt.head);
                    }
                    self.restore = None;
                }
                Restore::Refetch => {
                    retained.saved = latest?.1;
                    return Some((Arrival::Retained, Arc::clone(&retained.saved)));
                }
                Restore::Retain | Restore::Wait => {
                    return Some((Arrival::Retained, Arc::clone(&retained.saved)));
                }
            }
        }
        latest.map(|(serial, generation)| (Arrival::Feed(serial), generation))
    }

    pub(crate) fn prepare_newest(&mut self, mailbox: &Mailbox, stop: &AtomicBool) {
        if let Some((arrival, generation)) = self.select()
            && let Some(work) = self.work(arrival, &generation)
        {
            match work {
                Work::ReportWrongChoice => {
                    self.reported = Some(arrival);
                    self.loader.refuse_choice(generation.choice());
                }
                Work::Consider(demand) => {
                    if Some(generation.head()) != self.confirmed.head
                        || self.confirmed.demand != demand
                    {
                        self.filler = self.loader.prepare_remote(
                            &generation,
                            &demand,
                            &self.confirmed,
                            mailbox,
                            stop,
                            self.restore.as_ref().map(|current| current.attempt.clone()),
                        );
                    }
                    self.seen = Some(Considered::new(arrival, &self.confirmed, demand));
                }
            }
        }
        // Keep the browser's sprite loop moving while a large sheet is staged.
        // The legacy 3D path still fills every free chunk in one call.
        let limit = if self.loader.config.sheet_leases.is_empty()
            && self.loader.config.font_leases.is_empty()
        {
            usize::MAX
        } else {
            1
        };
        let progress = self
            .filler
            .as_mut()
            .map(|filler| filler.fill_available(limit));
        match progress {
            None | Some(staging::Progress::Waiting) => {}
            Some(staging::Progress::Failed(reason)) => {
                self.loader.fail(stop, &reason);
                self.filler = None;
                if let Some(current) = &self.restore {
                    current.attempt.refuse();
                }
            }
            Some(staging::Progress::Done | staging::Progress::Stopped) => self.filler = None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use thrum_asset::ContentHash;

    fn publication(epoch: u32) -> Head {
        Head {
            epoch,
            generation: 1,
            manifest: ContentHash::from_bytes([7; 32]),
        }
    }

    #[test]
    fn the_first_feed_item_is_not_the_retained_publication() {
        let start = Confirmed::default();
        let wanted = Demand::default();
        let seen = Considered::new(Arrival::Retained, &start, wanted.clone());
        assert!(seen.covers(Arrival::Retained, &start, &wanted));
        assert!(!seen.covers(Arrival::Feed(0), &start, &wanted));
    }

    #[test]
    fn recheck_the_publication_when_either_demand_changes() {
        let source = Arrival::Feed(0);
        let mut drawn = Confirmed::default();
        let mut wanted = Demand::default();
        let seen = Considered::new(source, &drawn, wanted.clone());
        assert!(seen.covers(source, &drawn, &wanted));
        assert!(!seen.covers(Arrival::Feed(1), &drawn, &wanted));
        drawn.head = Some(publication(1));
        assert!(!seen.covers(source, &drawn, &wanted));
        drawn.head = None;
        drawn.demand.font_scale = 2;
        assert!(!seen.covers(source, &drawn, &wanted));
        drawn.demand.font_scale = 0;
        wanted.models = Arc::from([0, 2]);
        assert!(!seen.covers(source, &drawn, &wanted));
    }

    #[test]
    fn only_a_restore_waiting_for_this_device_can_sleep() {
        let saved = publication(1);
        let replacement = publication(2);
        let attempt = RestoreAttempt::new(saved);
        assert_eq!(
            priority(&attempt, None, true, Some(replacement)),
            Restore::Retain
        );
        assert_eq!(priority(&attempt, None, false, None), Restore::Wait);
        assert_eq!(
            priority(&attempt, None, false, Some(saved)),
            Restore::Refetch
        );
        assert_eq!(
            priority(&attempt, None, false, Some(replacement)),
            Restore::Release
        );
        assert_eq!(
            priority(&attempt, Some(saved), true, None),
            Restore::Release
        );
        attempt.refuse();
        assert_eq!(
            priority(&attempt, Some(saved), true, Some(saved)),
            Restore::Refused
        );
    }
}
