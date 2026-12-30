//! The surfaces classified by the level and heard by the listener.

/// What rain falls on, for its sound: [`Acoustics::rain_on`](crate::Acoustics::rain_on) gives each a
/// recording of the game's own.
///
/// ```
/// use thrum::{RainOn, SoundAsset, prelude::*};
/// const TIN: SoundAsset = SoundAsset::new("sounds/rain_on_tin");
/// fn barn(scene: &mut Scene) { scene.acoustics(Acoustics::room().rain_on(RainOn::Roof, TIN)); }
/// ```
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub enum RainOn {
    /// Earth, grass and stone, and whatever else lies lower than the listener's head.
    ///
    /// ```
    /// use thrum::{Acoustics, RainOn, SoundAsset};
    /// let _ = Acoustics::open().rain_on(RainOn::Ground, SoundAsset::new("sounds/rain_earth"));
    /// ```
    Ground,
    /// A solid piece of the level over the listener or as high: a roof, an awning, a wall's top.
    ///
    /// ```
    /// use thrum::{Acoustics, RainOn, SoundAsset};
    /// let _ = Acoustics::room().rain_on(RainOn::Roof, SoundAsset::new("sounds/rain_tin"));
    /// ```
    Roof,
    /// The crowns of planted trees.
    ///
    /// ```
    /// use thrum::{Acoustics, RainOn, SoundAsset};
    /// let _ = Acoustics::open().rain_on(RainOn::Leaves, SoundAsset::new("sounds/rain_leaves"));
    /// ```
    Leaves,
    /// A lake or a river.
    ///
    /// ```
    /// use thrum::{Acoustics, RainOn, SoundAsset};
    /// let _ = Acoustics::open().rain_on(RainOn::Water, SoundAsset::new("sounds/rain_lake"));
    /// ```
    Water,
}

#[cfg(test)]
mod tests {
    use super::RainOn;

    #[test]
    fn surfaces_keep_their_order_and_recorded_names() {
        let surfaces = [RainOn::Ground, RainOn::Roof, RainOn::Leaves, RainOn::Water];
        assert_eq!(surfaces.map(|surface| surface as usize), [0, 1, 2, 3]);
        assert_eq!(
            crate::names::type_name::<[RainOn; 4]>(),
            "[thrum::sound::rain::RainOn; 4]"
        );
    }
}
