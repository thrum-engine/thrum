//! One published picture, visited in local seat order. A screen follows its
//! player's full identity when somebody leaves and the remaining places shift.

#[cfg(feature = "dev")]
use crate::ids::tuning::Tuned;
#[cfg(feature = "multiplayer")]
use crate::transform::Places;
use crate::{
    Entity,
    frame::{ViewRect, ViewerScreen, events::EventRing, input::Friend},
    game::save::publication::SaveView,
};
use std::sync::Arc;
#[cfg(not(thrum_flat))]
mod cast;
#[cfg(not(thrum_flat))]
pub(crate) use cast::FigureInputs;
pub(crate) mod driver;
mod leaving;

/// Two live endpoints and one reverse identity index for every local viewer.
pub(crate) struct PublishedPair {
    current: crate::runtime::PublishedWorld,
    previous: Option<crate::runtime::PublishedWorld>,
    slots: thrum_core::sim::PublicationIndex,
    #[cfg(not(thrum_flat))]
    cast: cast::Cast,
}

impl Presentation {
    pub(crate) fn accept_publication(&mut self, world: crate::runtime::PublishedWorld) {
        for viewer in &mut self.viewers {
            viewer.new_endpoint();
        }
        self.published.accept(world);
    }
}

impl PublishedPair {
    pub(crate) fn new(world: crate::runtime::PublishedWorld) -> Self {
        Self {
            slots: thrum_core::sim::PublicationIndex::new(Arc::clone(&world.page)),
            #[cfg(not(thrum_flat))]
            cast: cast::Cast::default(),
            previous: None,
            current: world,
        }
    }
    fn accept(&mut self, world: crate::runtime::PublishedWorld) {
        self.slots.advance(Arc::clone(&world.page));
        if Arc::ptr_eq(&self.current.page, &world.page) {
            self.current = world;
        } else {
            self.previous = Some(std::mem::replace(&mut self.current, world));
        }
    }
}

/// The sights, sounds and feedback of one display. A redraw cannot advance the world.
pub(crate) struct Presentation {
    #[cfg(feature = "dev")]
    mark: Option<Box<crate::game::screen::mark::Mark>>,
    #[cfg(all(thrum_play, any(target_os = "macos", target_os = "ios")))]
    lent_picture: bool,
    /// Screen selected by the renderer while sampling one display.
    #[cfg(thrum_play)]
    eye_index: usize,
    published: PublishedPair,
    saves: SaveView,
    /// What a person or an agent set of the scenes' sky, camera and look.
    #[cfg(feature = "dev")]
    tuned: Tuned,
    /// A picture follows each tick, so that its sounds are heard.
    #[cfg(feature = "sound")]
    listening: bool,
    /// How a 3D game's pictures are drawn. A 2D game's are not.
    look: crate::Look,
    effects: Arc<std::collections::BTreeMap<u128, thrum_schema::effect::EffectSpec>>,
    /// While a tool holds the clock, every viewer sees the game's own pause switch.
    tool_hold: Option<bool>,
    test_picture_discarded: bool,
    frames_events: Option<EventRing>,
    viewers: Vec<ViewerScreen>,
    /// All viewers use the same CPU publication. A headless test with a
    /// screen owns it here until a platform host takes its own lease.
    #[cfg(not(thrum_flat))]
    products: Arc<thrum_animation::AssetCache>,
    local_settings: Vec<crate::settings::Local>,
    /// Where everything stood a tick before the one a world played ahead is on its way back to.
    #[cfg(feature = "multiplayer")]
    passed: Option<Places>,
}

impl Presentation {
    pub(crate) fn tool_hold(&self) -> Option<bool> {
        self.tool_hold
    }

    pub(crate) fn restore_tool_hold(&mut self, pause: Option<bool>) {
        self.tool_hold = pause;
    }

    #[cfg(feature = "dev")]
    pub(crate) fn release_tool_hold(&mut self) -> Option<bool> {
        self.tool_hold.take()
    }

    /// Return the previous setting when a tool owns the clock.
    pub(crate) fn pause_while_held(&mut self, pause: bool) -> Option<bool> {
        self.tool_hold
            .as_mut()
            .map(|own| std::mem::replace(own, pause))
    }

    /// Screen time advances once per picture, including pictures that reuse
    /// a publication while the rules own the world.
    pub(crate) fn advance_input(&mut self, dt: f32) {
        let window = &mut self.viewers[0];
        window.input.turn_sticks(dt);
        #[cfg(feature = "dev")]
        window.input.reads.clear();
        window.seats.seating.pass(dt);
    }

    /// Transfer the window devices and pending queues to the next active
    /// player. Keep that player's camera, event cursors, focus and `Screen<T>`.
    pub(crate) fn pass_window(&mut self, next: crate::Player) {
        let Some(at) = self.viewers.iter().position(|v| v.player == Some(next)) else {
            return;
        };
        if at == 0 {
            return;
        }
        let mut arriving = self.viewers.remove(at);
        let departing = &mut self.viewers[0];
        std::mem::swap(&mut arriving.input, &mut departing.input);
        std::mem::swap(&mut arriving.seats, &mut departing.seats);
        std::mem::swap(&mut arriving.submission, &mut departing.submission);
        std::mem::swap(&mut arriving.speaker, &mut departing.speaker);
        arriving.test_window = departing.test_window;
        arriving.viewer = 0;
        *departing = arriving;
    }

    pub(crate) fn screen_count(&self, per_player: bool) -> usize {
        if per_player {
            1 + self.viewers[0].input.friends.len()
        } else {
            1
        }
    }

    pub(crate) fn eye(&self) -> &ViewerScreen {
        // At the first sample, extraction can precede seating the new players.
        #[cfg(thrum_play)]
        if let Some(eye) = self.viewers.get(self.eye_index()) {
            return eye;
        }
        &self.viewers[0]
    }

    pub(crate) fn seat_viewers(
        &mut self,
        per_player: bool,
        context: crate::InputContext,
        mut prepare: impl FnMut(&mut ViewerScreen, Option<&EventRing>, u64),
    ) {
        let count = self.screen_count(per_player);
        let world = &self.published.current;
        debug_assert!(count <= 4);
        for at in 1..count {
            let player = self.viewers[0].input.friends[at - 1].player;
            let previous = self.viewers[at..]
                .iter()
                .position(|v| v.player == Some(player));
            if let Some(offset) = previous {
                self.viewers.swap(at, at + offset);
            } else {
                let mut screen = ViewerScreen::default();
                screen.player = Some(player);
                for setting in &self.local_settings {
                    screen.install_option(*setting);
                }
                prepare(
                    &mut screen,
                    self.frames_events.as_ref(),
                    world.page.id().tick,
                );
                self.viewers.insert(at, screen);
            }
            let (primary, others) = self.viewers.split_first_mut().expect("primary screen");
            let screen = &mut others[at - 1];
            screen.viewer = at;
            screen.seats.seating.clone_from(&primary.seats.seating);
            screen.submission.outbox_closed = primary.submission.outbox_closed;
            if screen.shown_scene != Some(world.context.stage.scene_entry) {
                screen.set_value(context);
                *screen.interface.get_mut() = crate::frame::ui::Interface::default();
            }
        }
        self.viewers.truncate(count);
    }

    fn lend_hands(&mut self, friends: &mut [Friend]) {
        for (screen, friend) in self.viewers[1..].iter_mut().zip(friends) {
            debug_assert_eq!(screen.player, Some(friend.player));
            std::mem::swap(&mut screen.input, &mut friend.input);
        }
    }

    /// The window owns connected devices between pictures. During the
    /// callbacks only the corresponding viewer can advance each device.
    fn release_hands(&mut self) -> Vec<Friend> {
        if self.viewers.len() == 1 {
            return Vec::new();
        }
        let mut friends = std::mem::take(&mut self.viewers[0].input.friends);
        self.lend_hands(&mut friends);
        friends
    }
    fn return_hands(&mut self, mut friends: Vec<Friend>) {
        if friends.is_empty() {
            return;
        }
        self.lend_hands(&mut friends);
        self.viewers[0].input.friends = friends;
    }

    /// Temporarily lend each player their own controls. Restore all hands
    /// before returning a failed callback to the host.
    pub(crate) fn draw(
        &mut self,
        viewport: Option<[f32; 2]>,
        mut render: impl FnMut(&mut Self, usize, Option<[f32; 2]>) -> crate::Result<f32>,
    ) -> crate::Result<f32> {
        let count = self.viewers.len();
        let full = ViewRect::pixels(viewport.or(self.viewers[0].test_window));
        let friends = self.release_hands();
        let drawn = (|| {
            let mut alpha = None;
            for viewer in 0..count {
                let screen = &mut self.viewers[viewer];
                screen.rectangle = ViewRect::for_player(full, count, viewer);
                let area = if count == 1 {
                    viewport
                } else {
                    Some(screen.rectangle.size())
                };
                alpha.get_or_insert(render(self, viewer, area)?);
            }
            Ok(alpha.expect("primary screen"))
        })();
        self.return_hands(friends);
        drawn
    }
    /// Requests are admitted in seat order, preserving the player that
    /// produced each message. Only the primary owns files and world settings.
    pub(crate) fn gather_submissions(&mut self) -> smallvec::SmallVec<[(crate::Player, bool); 3]> {
        let (primary, others) = self.viewers.split_first_mut().expect("primary screen");
        let destination = &mut primary.submission;
        let mut switches = smallvec::SmallVec::<[_; 3]>::new();
        for other in others {
            let requests = &mut other.submission;
            destination
                .replies
                .get_mut()
                .append(requests.replies.get_mut());
            destination
                .outbox
                .get_mut()
                .append(requests.outbox.get_mut());
            if let Some(intent) = requests.requested_scene.get_mut().take() {
                destination.requested_scene.get_mut().get_or_insert(intent);
            }
            primary
                .seats
                .wishes
                .get_mut()
                .append(other.seats.wishes.get_mut());
            if let Some(pause) = requests.requested_pause.take() {
                let player = other.player.expect("local seat");
                // The window owns the devices again. During a trip the seat
                // could have changed hands, so reconcile by full player ID.
                if let Some(friend) = primary
                    .input
                    .friends
                    .iter_mut()
                    .find(|f| f.player == player)
                {
                    if self.tool_hold.is_none() {
                        friend.input.paused(pause);
                    }
                    switches.push((player, pause));
                }
            }
        }
        switches
    }
}
impl Presentation {
    pub(crate) fn accept_pose_cuts(&mut self, cuts: &[Entity]) {
        if cuts.is_empty() {
            return;
        }
        for screen in &mut self.viewers {
            let pending = &mut screen.pending_pose_cuts;
            // If no picture runs for a long time, retired entities must not
            // accumulate in the screen's pending set.
            pending.retain(|entity| self.published.slots.handle(entity.stable()).is_some());
            // Some commits deliberately carry no page. Cuts from them must still reach a later picture.
            pending.extend(cuts.iter().copied());
        }
    }
}

impl PublishedPair {
    #[cfg(all(test, not(thrum_flat)))]
    pub(crate) fn figure_visits(&self) -> [usize; 3] {
        self.cast.visits()
    }

    pub(crate) fn current(&self) -> &crate::runtime::PublishedWorld {
        &self.current
    }
    pub(crate) fn slots(&self) -> &thrum_core::sim::PublicationIndex {
        &self.slots
    }
}

impl Presentation {
    pub(crate) fn new(
        published: PublishedPair,
        events: Option<EventRing>,
        look: crate::Look,
        effects: Arc<std::collections::BTreeMap<u128, thrum_schema::effect::EffectSpec>>,
        local_settings: Vec<crate::settings::Local>,
    ) -> Self {
        Self {
            #[cfg(all(thrum_play, any(target_os = "macos", target_os = "ios")))]
            lent_picture: false,
            #[cfg(thrum_play)]
            eye_index: 0,
            published,
            #[cfg(feature = "dev")]
            mark: None,
            saves: SaveView::default(),
            #[cfg(feature = "dev")]
            tuned: Tuned::default(),
            #[cfg(feature = "sound")]
            listening: false,
            look,
            effects,
            tool_hold: None,
            test_picture_discarded: false,
            frames_events: events,
            viewers: vec![ViewerScreen::default()],
            #[cfg(not(thrum_flat))]
            products: Arc::default(),
            local_settings,
            #[cfg(feature = "multiplayer")]
            passed: None,
        }
    }

    #[cfg(not(thrum_flat))]
    pub(crate) fn asset_cache(&self) -> &Arc<thrum_animation::AssetCache> {
        &self.products
    }
    #[cfg(all(
        feature = "dev",
        thrum_play,
        not(thrum_flat),
        any(target_os = "macos", target_arch = "wasm32")
    ))]
    pub(crate) fn use_products(&mut self, current: &Self) {
        self.products.clone_from(&current.products);
    }
    /// Each viewer keeps its modal. Its last request belonged to the old clock.
    /// The next submitted picture must be able to request the hold immediately.
    pub(crate) fn discard_branch_requests(&mut self) {
        for screen in &mut self.viewers {
            screen.discard_branch_requests();
        }
    }

    /// The selected past has no trace of the pictures that followed it.
    /// Keep each viewer's settings and modal. A match correction keeps playing its effects.
    pub(crate) fn rewind_viewers(&mut self) {
        self.discard_branch_requests();
        for screen in &mut self.viewers {
            screen.rewind_effects();
        }
    }

    pub(crate) fn viewers(&self) -> &[ViewerScreen] {
        &self.viewers
    }
    pub(crate) fn viewers_mut(&mut self) -> &mut [ViewerScreen] {
        &mut self.viewers
    }
    pub(crate) fn primary(&self) -> &ViewerScreen {
        &self.viewers[0]
    }
    pub(crate) fn primary_mut(&mut self) -> &mut ViewerScreen {
        &mut self.viewers[0]
    }

    #[cfg(feature = "dev")]
    pub(crate) fn mark(&self) -> Option<&crate::game::screen::mark::Mark> {
        self.mark.as_deref()
    }
    #[cfg(feature = "dev")]
    pub(crate) fn replace_mark(
        &mut self,
        mark: Option<Box<crate::game::screen::mark::Mark>>,
    ) -> Option<Box<crate::game::screen::mark::Mark>> {
        std::mem::replace(&mut self.mark, mark)
    }

    pub(crate) fn published(&self) -> &PublishedPair {
        &self.published
    }
    pub(crate) fn look(&self) -> crate::Look {
        self.look
    }

    pub(crate) fn saves_mut(&mut self) -> &mut SaveView {
        &mut self.saves
    }
    pub(crate) fn events(&self) -> Option<&EventRing> {
        self.frames_events.as_ref()
    }
    pub(crate) fn events_mut(&mut self) -> Option<&mut EventRing> {
        self.frames_events.as_mut()
    }

    /// Restore the retained prefix. A prediction correction keeps the effects already playing.
    pub(crate) fn rewind_events(&mut self, tick: u64, frames: &crate::frame::FrameTable) {
        let Some(events) = self.events_mut() else {
            return;
        };
        let lost = events.truncate(tick);
        let counts = events.counts_through(Some(tick));
        for callback in frames.iter().flatten() {
            callback.rewind(&mut self.viewers, tick, &counts, lost);
        }
    }

    /// Replacing the branch discards the old event counts. Each reader
    /// starts after the replacement tick, including readers in other scenes.
    #[cfg(any(
        feature = "multiplayer",
        all(feature = "dev", not(target_arch = "wasm32"))
    ))]
    pub(crate) fn reset_events(&mut self, tick: u64, frames: &crate::frame::FrameTable) {
        let Some(events) = self.events_mut() else {
            return;
        };
        *events = EventRing::default();
        let baseline = events.counts_through(None);
        for callback in frames.iter().flatten() {
            callback.rewind(&mut self.viewers, tick, &baseline, true);
        }
    }

    pub(crate) fn effects(
        &self,
    ) -> &std::collections::BTreeMap<u128, thrum_schema::effect::EffectSpec> {
        &self.effects
    }
    pub(crate) fn local_settings(&self) -> &[crate::settings::Local] {
        &self.local_settings
    }
    pub(crate) fn test_picture_discarded(&self) -> bool {
        self.test_picture_discarded
    }
    pub(crate) fn discard_test_picture(&mut self, discarded: bool) {
        self.test_picture_discarded = discarded;
    }

    #[cfg(feature = "sound")]
    pub(crate) fn listening(&self) -> bool {
        self.listening
    }
    #[cfg(feature = "sound")]
    pub(crate) fn listen(&mut self, value: bool) {
        self.listening = value;
    }
    #[cfg(feature = "dev")]
    pub(crate) fn tuned(&self) -> &Tuned {
        &self.tuned
    }
    #[cfg(feature = "dev")]
    pub(crate) fn tuned_mut(&mut self) -> &mut Tuned {
        &mut self.tuned
    }
    #[cfg(thrum_play)]
    pub(crate) fn eye_index(&self) -> usize {
        self.eye_index
    }
    #[cfg(thrum_play)]
    pub(crate) fn select_eye(&mut self, index: usize) {
        self.eye_index = index;
    }
    #[cfg(all(thrum_play, any(target_os = "macos", target_os = "ios")))]
    pub(crate) fn note_lent_picture(&mut self) {
        self.lent_picture = true;
    }
    #[cfg(all(thrum_play, any(target_os = "macos", target_os = "ios")))]
    pub(crate) fn take_lent_picture(&mut self) -> bool {
        std::mem::take(&mut self.lent_picture)
    }
    #[cfg(feature = "multiplayer")]
    pub(crate) fn remember_places(&mut self, positions: Option<Places>) {
        self.passed = positions;
    }
    #[cfg(feature = "multiplayer")]
    pub(crate) fn take_places(&mut self) -> Option<Places> {
        self.passed.take()
    }
}

impl Presentation {
    pub(crate) fn install_effects(
        &mut self,
        effects: std::collections::BTreeMap<u128, thrum_schema::effect::EffectSpec>,
    ) {
        // A reload replaces the complete set, including removal of its last file.
        self.effects = Arc::new(effects);
        if self.effects.is_empty() {
            return;
        }
        let particles_setting = crate::settings::Local::of::<crate::frame::particle::Particles>(
            crate::settings::For::Player,
        );
        if !self
            .local_settings
            .iter()
            .any(|local| local.kind == particles_setting.kind)
        {
            self.local_settings.push(particles_setting);
            for viewer in &mut self.viewers {
                viewer.install_option(particles_setting);
            }
        }
    }
}

/// Shared frame inputs. Apply scene-entry tuning before exposing these
/// references to a frame, including when another viewer enters later.
/// Copy also makes a new exclusive reference in this projection a compile error.
#[derive(Clone, Copy)]
pub(crate) struct FrameInputs<'a> {
    tool_hold: Option<bool>,
    endpoints: &'a PublishedPair,
    events: Option<&'a EventRing>,
    saves: &'a SaveView,
    settings: &'a [crate::settings::Local],
    effects: &'a std::collections::BTreeMap<u128, thrum_schema::effect::EffectSpec>,
    look: &'a crate::Look,
}

impl<'a> FrameInputs<'a> {
    pub(crate) fn published(&self) -> &'a PublishedPair {
        self.endpoints
    }
    pub(crate) fn events(&self) -> Option<&'a EventRing> {
        self.events
    }
    pub(crate) fn saves(&self) -> &'a SaveView {
        self.saves
    }
    pub(crate) fn local_settings(&self) -> &'a [crate::settings::Local] {
        self.settings
    }
    pub(crate) fn effects(
        &self,
    ) -> &'a std::collections::BTreeMap<u128, thrum_schema::effect::EffectSpec> {
        self.effects
    }
    pub(crate) fn look(&self) -> crate::Look {
        *self.look
    }
}

impl Presentation {
    #[cfg(feature = "dev")]
    pub(crate) fn retune_scene(
        &mut self,
        viewer: usize,
        apply: impl FnOnce(&mut Tuned, &mut ViewerScreen, &mut crate::Look),
    ) {
        apply(&mut self.tuned, &mut self.viewers[viewer], &mut self.look);
    }

    pub(crate) fn frame_inputs(&mut self) -> (FrameInputs<'_>, &mut [ViewerScreen]) {
        (
            FrameInputs {
                tool_hold: self.tool_hold,
                endpoints: &self.published,
                events: self.frames_events.as_ref(),
                saves: &self.saves,
                settings: &self.local_settings,
                effects: &self.effects,
                look: &self.look,
            },
            &mut self.viewers,
        )
    }
    pub(crate) fn describe_settings(&self, panel: &mut crate::settings::Panel) -> crate::Result {
        for setting in self.local_settings() {
            panel.register(crate::settings::Owner::Local(*setting), |panel| {
                setting.declare(self.primary().setting(setting.kind).as_ref(), panel)
            })?;
        }
        Ok(())
    }

    pub(crate) fn install_local_settings(&mut self) {
        for setting in &self.local_settings {
            self.viewers[0].install_option(*setting);
        }
    }
    pub(crate) fn record_events(&mut self) -> Option<(&mut EventRing, &mut [ViewerScreen])> {
        Some((self.frames_events.as_mut()?, &mut self.viewers))
    }
    #[cfg(feature = "dev")]
    pub(crate) fn tune_primary(
        &mut self,
        adjust: impl FnOnce(&mut ViewerScreen, &mut crate::Look),
    ) {
        adjust(&mut self.viewers[0], &mut self.look);
    }
    #[cfg(feature = "multiplayer")]
    pub(crate) fn confirm(&mut self, state: Option<Arc<crate::runtime::PublishedContext>>) {
        self.published.current.confirmed_context = state;
    }
}

#[cfg(test)]
mod tests {
    use super::{Presentation, ViewerScreen};

    impl Presentation {
        pub(crate) fn add_viewer(&mut self, screen: ViewerScreen) {
            self.viewers.push(screen);
        }
    }
}
