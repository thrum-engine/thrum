//! Device connections for the same display used by the local harness
//! and trace replay. The display has no dependency on a window or tools.
#[cfg(feature = "dev")]
pub(super) mod hands;
#[cfg(feature = "dev")]
mod marks;
pub(in crate::game::play) use crate::game::host::screen::interface::{
    Display, reader, route::forward_wheel,
};
#[cfg(feature = "dev")]
pub(super) use crate::game::host::screen::interface::{Painted, ink};

#[cfg(all(test, feature = "dev"))]
mod tests;
