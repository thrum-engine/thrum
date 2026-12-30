//! Player preferences the frame applies on every picture.
pub use super::player::{Accessibility, Holding, TextSize};

impl TextSize {
    #[cfg_attr(
        not(thrum_ui),
        expect(dead_code, reason = "only a laid-out interface has a size")
    )]
    pub(crate) const fn times(self) -> f32 {
        match self {
            Self::Standard => 1.0,
            Self::Large => 1.25,
            Self::Largest => 1.5,
        }
    }
}
