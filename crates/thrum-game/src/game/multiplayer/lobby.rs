//! The standard lobby's declared scene and staged screen choices.
mod checkpoint;
mod setup;

pub(in crate::game) use crate::definition::lobby::{LobbyCheckpoint, SetupWire};
pub(in crate::game) use crate::game::definition::lobby::{Continue, SetupSelector};
use crate::{data::value::ValueRef, input::frame::session::Sample};
use thrum_network::session::Refusal;

/// The ordinary scene used by the SDK's standard lobby.
///
/// ```
/// use thrum::prelude::*;
/// let _lobby = Lobby::standard();
/// ```
#[derive(crate::Scene, Default)]
#[thrum_schema("thrum::Lobby", "game::multiplayer::lobby")]
pub struct Lobby;

#[derive(Clone, Default)]
pub(in crate::game) struct Panel {
    pub(in crate::game) solo_start: Option<ValueRef>,
    pub(in crate::game) entry: Entry,
    refused: Option<Refusal>,
    pub(in crate::game) enter: Option<Entry>,
    pub(in crate::game) seats: Option<usize>,
    pub(in crate::game) ready: Option<ReadyMarks>,
    pub(in crate::game) local: Option<crate::Player>,
    pub(in crate::game) ready_requested: Option<bool>,
    can_configure: bool,
    setup: setup::Draft,
    pub(in crate::game) paste_prompt: bool,
}

impl Panel {
    pub(in crate::game) fn refused(reason: Refusal) -> Self {
        Self {
            refused: Some(reason),
            ..Self::default()
        }
    }

    pub(in crate::game) fn ask_again(&mut self) {
        self.refused = None;
        self.setup = setup::Draft::default();
        self.enter = None;
        self.ready_requested = None;
    }

    pub(in crate::game) fn allow_edits(&mut self, allowed: bool) {
        self.can_configure = allowed;
    }
    pub(in crate::game) fn proposed(&self) -> Option<&ValueRef> {
        self.setup.value()
    }
    pub(in crate::game) fn offer(&mut self, setting: impl crate::Resource) -> bool {
        self.setup.offer(setting)
    }
    pub(in crate::game) fn confirm(&mut self, count: usize) {
        self.setup.confirm(count);
    }
    pub(in crate::game) fn take_solo(&mut self) -> Option<ValueRef> {
        self.setup.take_solo()
    }

    pub(in crate::game) fn refusal(&self) -> Option<&'static str> {
        self.refused.map(super::closing::refused)
    }

    pub(in crate::game) fn setup_blocked(&self) -> bool {
        self.setup.blocked()
    }

    pub(in crate::game) fn edit<T: crate::Resource>(
        &mut self,
        value: &T,
        edit: impl FnOnce(&mut T),
    ) {
        if !self.can_configure {
            return;
        }
        let shown = self
            .setup
            .value()
            .and_then(|held| held.any().downcast_ref::<T>())
            .unwrap_or(value);
        let mut draft = shown.clone();
        edit(&mut draft);
        if !shown.same_encoding(&draft) && !self.setup.offer(draft) {
            // The standard panel runs before the author's panel. A Start pressed
            // in this picture must not outlive a choice we cannot send.
            self.enter = None;
        }
    }

    /// Consume only the orders that fit. Entry follows setup because the
    /// selected scene can depend on the most recent setup value.
    pub(in crate::game) fn stage(&mut self, orders: &mut Vec<Sample>, limit: usize) -> bool {
        let start = orders.len();
        while orders.len() < limit
            && let Some(order) = self.next_order()
        {
            orders.push(order);
        }
        orders.len() != start
    }

    fn next_order(&mut self) -> Option<Sample> {
        if let Some(ready) = self.ready_requested.take() {
            return Some(Sample::lobby_ready(ready));
        }
        if let Some(order) = self.setup.send() {
            return Some(order);
        }
        if self.setup.blocked() {
            return None;
        }
        match self.enter.take() {
            Some(Entry::Checkpoint) => Some(Sample::lobby_continue()),
            Some(Entry::Fresh) => Some(Sample::lobby_start()),
            Some(Entry::Unavailable) | None => None,
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(in crate::game) enum Entry {
    #[default]
    Unavailable,
    Fresh,
    Checkpoint,
}

#[derive(crate::Resource, Default)]
#[thrum_schema("thrum::__internal::lobby::ReadyMarks", "game::multiplayer::lobby")]
pub(in crate::game) struct ReadyMarks(crate::player::Seated<crate::Player>);

pub(in crate::game) fn decode_ready(
    name: &str,
    bytes: &[u8],
    content: &crate::content::Catalog,
) -> Option<Result<ValueRef, String>> {
    (name == crate::names::type_name::<ReadyMarks>())
        .then(|| crate::data::value::decode::<ReadyMarks>(bytes, content))
}

impl ReadyMarks {
    pub(in crate::game) fn mark(&mut self, player: crate::Player, ready: bool) {
        self.0.0[player.seat()] = ready.then_some(player);
    }

    pub(in crate::game) fn ready(&self, player: crate::Player) -> bool {
        self.0.0[player.seat()] == Some(player)
    }
}

#[derive(crate::LocalActions)]
pub(in crate::game) struct LobbyKeys {
    #[bind(crate::Key::F)]
    pub(in crate::game) start: crate::Button,
    #[bind(crate::Key::C)]
    pub(in crate::game) resume: crate::Button,
    #[bind(crate::Key::H)]
    pub(in crate::game) host: crate::Button,
    #[bind(crate::Key::J)]
    pub(in crate::game) join: crate::Button,
    #[bind(crate::Key::B)]
    pub(in crate::game) back: crate::Button,
    #[bind(crate::Key::Y)]
    pub(in crate::game) copy_ticket: crate::Button,
}

#[cfg(test)]
mod tests {
    use super::{Entry, Panel, Sample};

    #[test]
    fn only_confirmation_of_the_newest_order_releases_the_local_draft() {
        #[derive(crate::Resource)]
        struct Setup(u16);
        let mut panel = Panel::default();
        for n in [1, 2, 1] {
            assert!(panel.setup.offer(Setup(n)));
            assert!(panel.setup.send().is_some());
        }
        panel.setup.confirm(1);
        assert!(panel.setup.value().is_some());
        assert!(panel.setup.offer(Setup(3)));
        panel.setup.confirm(2);
        assert!(
            panel.setup.value().is_some(),
            "still editing the next choice"
        );
        assert!(panel.setup.send().is_some());
        panel.setup.confirm(1);
        assert!(panel.setup.value().is_none());
    }

    #[test]
    fn each_batch_consumes_only_its_share_of_the_lobby_requests() {
        #[derive(crate::Resource)]
        struct Setup(u16);
        for entry in [Entry::Checkpoint, Entry::Fresh] {
            for remaining in 0..=3 {
                let mut panel = Panel {
                    ready_requested: Some(true),
                    enter: Some(entry),
                    ..Panel::default()
                };
                assert!(panel.setup.offer(Setup(8)));
                let mut first = vec![Sample::lobby_ready(false)];
                assert_eq!(panel.stage(&mut first, 1 + remaining), remaining > 0);
                assert_eq!(first.len(), 1 + remaining);
                let mut next = Vec::new();
                panel.stage(&mut next, 3);
                first.extend(next);
                assert_eq!(first.len(), 4);
                assert_eq!(first[0].admits_ready(), Some(false));
                assert_eq!(first[1].admits_ready(), Some(true));
                assert_eq!(
                    first[2]
                        .admitted_setup()
                        .unwrap()
                        .any()
                        .downcast_ref::<Setup>()
                        .unwrap()
                        .0,
                    8
                );
                assert_eq!(first[3].lobby_entry(), Some(entry == Entry::Checkpoint));
                assert!(!panel.stage(&mut Vec::new(), 3));
            }
        }
    }
}
