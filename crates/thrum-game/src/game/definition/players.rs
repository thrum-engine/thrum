/// How many people may play at one machine, for [`Game::local_players`](crate::Game::local_players).
///
/// ```
/// use thrum::prelude::*;
/// let _game = Game::new("Duel").local_players(LocalPlayers::up_to(4)).scene(|_: &mut Scene| {});
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[must_use]
pub struct LocalPlayers {
    pub(crate) most: usize,
    pub(crate) halves: bool,
}

impl LocalPlayers {
    /// One person plays at a machine, whatever devices it has. A game that says nothing, and has no
    /// matches, is for one.
    ///
    /// ```
    /// assert_eq!(thrum::LocalPlayers::one(), thrum::LocalPlayers::up_to(1));
    /// ```
    pub const fn one() -> Self {
        Self::up_to(1)
    }

    /// As many as this may play at one machine, from one to four. More than that are held to four,
    /// and `thrum check` says so.
    ///
    /// ```
    /// let _four = thrum::LocalPlayers::up_to(4);
    /// ```
    pub const fn up_to(most: usize) -> Self {
        Self {
            most,
            halves: false,
        }
    }

    /// Seat a second person on the right half of the keyboard. They join with Enter, and have the
    /// arrows, Enter and the letters right of T, G and B. Bind each action for both hands.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// #[derive(Actions)]
    /// struct Walk {
    ///     #[bind(Keys::WASD, Keys::ARROWS)] go: Stick,
    ///     #[bind(Key::Space, Key::Enter)] jump: Button,
    /// }
    /// let _two = LocalPlayers::up_to(2).halves_of_the_keyboard();
    /// ```
    pub const fn halves_of_the_keyboard(mut self) -> Self {
        self.halves = true;
        self
    }
}
