//! Test controls and sampled input, independent of how each seat reads its device.
use crate::{
    Action, Actions, Aim, Angle, Axis, Button, Heading, Num, Player, Pull, Stick, Vec2,
    input::device::DeviceSource,
    input::frame::{Maps, OfferedFrame},
    player::{Roster, SEAT_COUNT},
    vec2,
};

#[cfg(test)]
mod tests;

pub(super) struct Sampler {
    maps: Maps,
    /// The test's own controls (`hold`, `press`, `steer`), kept apart so a screen's devices add to
    /// them each tick rather than replace them.
    controls: Maps,
    losses: [Loss; SEAT_COUNT],
}

#[derive(Clone, Copy, Default)]
struct Loss {
    player: Option<Player>,
    remaining: u64,
    repeated: bool,
}

impl Sampler {
    pub(super) fn new(maps: Maps) -> Self {
        Self {
            controls: maps.clone(),
            maps,
            losses: [Loss {
                player: None,
                remaining: 0,
                repeated: false,
            }; SEAT_COUNT],
        }
    }

    pub(super) fn frames(&self, roster: &Roster) -> crate::Result<[OfferedFrame; SEAT_COUNT]> {
        let mut frames = [OfferedFrame::Neutral; SEAT_COUNT];
        for (seat, slot) in frames.iter_mut().enumerate() {
            *slot = self.frame(roster, seat)?;
        }
        Ok(frames)
    }

    /// A peer authors just its own seat. A replacement in the same seat
    /// starts with fresh input, even during a simulated loss.
    pub(super) fn frame(&self, roster: &Roster, seat: usize) -> crate::Result<OfferedFrame> {
        let Some(occupant) = roster.occupant(seat) else {
            return Ok(OfferedFrame::Neutral);
        };
        let player = occupant.player;
        let loss = self.losses[seat];
        Ok(if loss.player != Some(player) || loss.remaining == 0 {
            OfferedFrame::Sample(self.maps.capture(player)?)
        } else if loss.repeated {
            OfferedFrame::Neutral
        } else {
            OfferedFrame::Repeat
        })
    }

    /// Sample one player's devices.
    pub(super) fn poll_devices(&mut self, player: Player, input: &dyn DeviceSource) {
        self.maps.poll_devices(player, input, &self.controls);
    }

    /// Put a recorded frame in the place of one player's devices.
    #[cfg(feature = "dev")]
    pub(super) fn stand_in(&mut self, player: Player, frame: &OfferedFrame) {
        self.maps.stand_in(player, frame);
    }

    #[cfg(feature = "dev")]
    pub(super) fn dev_control(
        &mut self,
        player: Player,
        action: &crate::ids::action::SeatAction,
        sampled: Option<&dyn DeviceSource>,
    ) -> crate::Result {
        self.maps
            .dev_control(player, action, &action.edit, sampled)
            .map(drop)
    }

    /// Work a control as [`TestPlayer`] does, by its name: beside the screen's devices, which add
    /// to it when they are sampled.
    #[cfg(all(feature = "dev", not(target_arch = "wasm32")))]
    pub(super) fn work_control(
        &mut self,
        player: Player,
        action: &crate::ids::action::SeatAction,
    ) -> crate::Result {
        for maps in [&mut self.maps, &mut self.controls] {
            maps.dev_control(player, action, &action.edit, None)?;
        }
        Ok(())
    }

    #[cfg(feature = "dev")]
    pub(super) fn neutralize_dev_control(
        &mut self,
        hold: &crate::input::linked::LinkedAction,
        sampled: Option<&dyn DeviceSource>,
    ) -> crate::Result {
        self.maps
            .dev_control(
                hold.player,
                &hold.action,
                &crate::ids::action::ActionEdit::Release,
                sampled,
            )
            .map(drop)
    }

    #[cfg(feature = "dev")]
    pub(super) fn validate_dev_control(
        &self,
        player: Player,
        action: &crate::ids::action::SeatAction,
    ) -> crate::Result<(
        &'static str,
        Option<crate::InputContext>,
        crate::ids::action::ActionEdit,
    )> {
        self.maps
            .clone()
            .dev_control(player, action, &action.edit, None)
    }

    /// Where the test's own controls steered a player's look, if they did.
    pub(super) fn steered(&self, player: Player, map: &str, field: &str) -> Option<Aim> {
        self.controls
            .look(player, map, field)
            .filter(|aim| *aim != Aim::default())
    }

    pub(super) fn finish(&mut self) {
        for loss in &mut self.losses {
            if loss.remaining > 0 {
                loss.remaining -= 1;
                loss.repeated = true;
            }
        }
        self.maps.finish_sample();
        self.controls.finish_sample();
    }

    pub(super) fn resume(&mut self, input: &Maps) {
        self.losses.fill(Loss::default());
        self.maps.resume_samples(input);
        self.controls.resume_samples(input);
    }
}

/// Input controls for one player in the headless harness.
///
/// ```
/// # use thrum::prelude::*;
/// # #[derive(Actions)] struct Controls {
/// #     #[bind(Key::Space)] jump: Button,
/// #     #[bind(Keys::A_D)] move_x: Axis,
/// # }
/// # fn read(_: Inputs<'_, Controls>) {}
/// # let mut game = Game::new("Arena").scene(|scene: &mut Scene| scene.rules(read)).test().unwrap();
/// let mut peer = game.player(Player::FIRST);
/// peer.hold(Controls::JUMP);
/// ```
pub struct TestPlayer<'a> {
    sampler: Option<&'a mut Sampler>,
    player: Player,
}

impl<'a> TestPlayer<'a> {
    pub(super) fn new(sampler: Option<&'a mut Sampler>, player: Player) -> Self {
        Self { sampler, player }
    }
}
impl TestPlayer<'_> {
    #[cfg(all(feature = "dev", not(target_arch = "wasm32")))]
    pub(super) fn for_bot(sampler: &mut Sampler, player: Player) -> TestPlayer<'_> {
        TestPlayer::new(Some(sampler), player)
    }
    /// Edit one field of this player's sample, and the same field of the test's own controls,
    /// which a screen's devices are added to when the screen is sampled.
    fn edit<A: Actions, T>(&mut self, action: Action<A, T>, edit: impl Fn(&mut T)) {
        if let Some(sampler) = self.sampler.as_mut() {
            let Sampler { maps, controls, .. } = &mut **sampler;
            for maps in [maps, controls] {
                if let Some(field) = maps.sample::<A>(self.player).map(action.get_mut) {
                    edit(field);
                }
            }
        }
    }

    /// Hold this button until released.
    ///
    /// ```
    /// # use thrum::prelude::*;
    /// # #[derive(Actions)] struct Controls {
    /// #     #[bind(Key::Space)] jump: Button,
    /// #     #[bind(Keys::A_D)] move_x: Axis,
    /// # }
    /// # fn read(_: Inputs<'_, Controls>) {}
    /// # let mut game = Game::new("Arena").scene(|scene: &mut Scene| scene.rules(read)).test().unwrap();
    /// let mut peer = game.player(Player::FIRST);
    /// peer.hold(Controls::JUMP);
    /// ```
    pub fn hold<A: Actions>(&mut self, action: Action<A, Button>) {
        self.edit(action, |button| {
            if !button.held {
                button.presses = button.presses.wrapping_add(1) & 3;
            }
            button.held = true;
            button.released = false;
        });
    }

    /// Release this button.
    ///
    /// ```
    /// # use thrum::prelude::*;
    /// # #[derive(Actions)] struct Controls {
    /// #     #[bind(Key::Space)] jump: Button,
    /// #     #[bind(Keys::A_D)] move_x: Axis,
    /// # }
    /// # fn read(_: Inputs<'_, Controls>) {}
    /// # let mut game = Game::new("Arena").scene(|scene: &mut Scene| scene.rules(read)).test().unwrap();
    /// let mut peer = game.player(Player::FIRST);
    /// peer.release(Controls::JUMP);
    /// ```
    pub fn release<A: Actions>(&mut self, action: Action<A, Button>) {
        self.edit(action, |button| {
            button.held = false;
            button.released = false;
        });
    }

    /// Press this button until the next sample, retaining the edge through lost frames.
    ///
    /// ```
    /// # use thrum::prelude::*;
    /// # #[derive(Actions)] struct Controls {
    /// #     #[bind(Key::Space)] jump: Button,
    /// #     #[bind(Keys::A_D)] move_x: Axis,
    /// # }
    /// # fn read(_: Inputs<'_, Controls>) {}
    /// # let mut game = Game::new("Arena").scene(|scene: &mut Scene| scene.rules(read)).test().unwrap();
    /// let mut peer = game.player(Player::FIRST);
    /// peer.press(Controls::JUMP);
    /// ```
    pub fn press<A: Actions>(&mut self, action: Action<A, Button>) {
        self.edit(action, |button| {
            button.presses = button.presses.wrapping_add(1) & 3;
            button.held = true;
            button.released = true;
        });
    }

    /// Supply a direction, axis, heading or aim.
    ///
    /// ```
    /// # use thrum::prelude::*;
    /// # #[derive(Actions)] struct Controls {
    /// #     #[bind(Key::Space)] jump: Button,
    /// #     #[bind(Keys::A_D)] move_x: Axis,
    /// # }
    /// # fn read(_: Inputs<'_, Controls>) {}
    /// # let mut game = Game::new("Arena").scene(|scene: &mut Scene| scene.rules(read)).test().unwrap();
    /// let mut peer = game.player(Player::FIRST);
    /// peer.steer(Controls::MOVE_X, 1);
    /// ```
    pub fn steer<A: Actions, T: Steering<V>, V>(&mut self, action: Action<A, T>, value: V) {
        let value = T::steering(value);
        self.edit(action, |field| *field = value);
    }

    /// Lose consecutive frames. The first repeats and later missing frames go idle.
    ///
    /// ```
    /// # use thrum::prelude::*;
    /// # #[derive(Actions)] struct Controls {
    /// #     #[bind(Key::Space)] jump: Button,
    /// #     #[bind(Keys::A_D)] move_x: Axis,
    /// # }
    /// # fn read(_: Inputs<'_, Controls>) {}
    /// # let mut game = Game::new("Arena").scene(|scene: &mut Scene| scene.rules(read)).test().unwrap();
    /// let mut peer = game.player(Player::FIRST);
    /// peer.stall_input(2);
    /// ```
    pub fn stall_input(&mut self, ticks: u64) {
        if let Some(sampler) = &mut self.sampler {
            sampler.losses[self.player.seat()] = Loss {
                player: Some(self.player),
                remaining: ticks,
                repeated: false,
            };
        }
    }
}

/// Converts a plain harness value to a steerable action.
#[doc(hidden)]
///
/// ```
/// use thrum::{Axis, Num, __derive::Steering};
/// assert_eq!(Axis::steering(-2), -Num::ONE);
/// ```
pub trait Steering<V>: Copy {
    /// Interpret a fixture value in the action's range.
    ///
    /// ```
    /// use thrum::{Axis, Num, __derive::Steering};
    /// assert_eq!(Axis::steering(2), Num::ONE);
    /// ```
    fn steering(value: V) -> Self;
}

impl<V: Into<Num>> Steering<V> for Axis {
    fn steering(value: V) -> Self {
        Self::of(value)
    }
}

impl<V: Into<Num>> Steering<V> for Pull {
    fn steering(value: V) -> Self {
        Self::of(value)
    }
}

impl Steering<Vec2> for Stick {
    fn steering(value: Vec2) -> Self {
        Self::toward(value)
    }
}

impl Steering<Self> for Stick {
    fn steering(value: Self) -> Self {
        value
    }
}

impl<X: Into<Num>, Y: Into<Num>> Steering<(X, Y)> for Stick {
    fn steering((x, y): (X, Y)) -> Self {
        Self::toward(vec2(x, y))
    }
}

impl Steering<Angle> for Heading {
    fn steering(value: Angle) -> Self {
        Self::of(value)
    }
}

impl Steering<Self> for Heading {
    fn steering(value: Self) -> Self {
        value
    }
}

impl Steering<(Angle, Angle)> for Aim {
    fn steering((yaw, pitch): (Angle, Angle)) -> Self {
        Self::of(yaw, pitch)
    }
}

impl<V: Into<Num>> Steering<V> for crate::Zoom {
    fn steering(value: V) -> Self {
        Self::of(value)
    }
}

impl Steering<Self> for Aim {
    fn steering(value: Self) -> Self {
        value
    }
}
