//! What a scene declares for its viewers, including the values their callbacks need.
use crate::input::bindings::InputContext;

#[doc(hidden)]
/// Something a frame function reads and its scene has to provide.
///
/// ```
/// let _needs: Vec<thrum::__derive::Need> = Vec::new();
/// ```
#[derive(Clone, Copy)]
pub struct Need {
    /// Whether a scene without it is refused.
    pub(crate) optional: bool,
    pub(crate) spatial: bool,
    pub(crate) kind: NeedKind,
    pub(crate) id: std::any::TypeId,
    pub(crate) name: &'static str,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum NeedKind {
    Phase,
    Resource,
    /// The records a frame function reads.
    Content,
    /// The action map a frame function reads, and the input context it works in.
    Actions(Option<InputContext>),
    /// The events a frame function reads, which some rule has to send.
    Event,
    /// The offers a frame function shows, which some rule has to open.
    Offer,
    /// A parameter that draws in a 2D game alone.
    Flat,
    /// A parameter that draws in a 3D game alone.
    Deep,
    /// Where the pointer is.
    Pointer,
}

impl Need {
    pub(crate) fn data<T: crate::Data>(kind: NeedKind) -> Self {
        Self {
            spatial: crate::data::needs_spatial_set::<T>(),
            ..Self::of::<T>(kind)
        }
    }

    pub(crate) fn optional<T: crate::Data>(kind: NeedKind) -> Self {
        Self {
            optional: true,
            ..Self::data::<T>(kind)
        }
    }

    pub(crate) fn of<T: ?Sized + 'static>(kind: NeedKind) -> Self {
        Self {
            kind,
            optional: false,
            spatial: false,
            id: std::any::TypeId::of::<T>(),
            name: crate::names::registered::<T>(),
        }
    }
}
/// How people at one machine share a scene's picture, for [`Scene::split`](crate::Scene::split).
///
/// ```
/// use thrum::prelude::*;
/// fn arena(scene: &mut Scene) { scene.split(Split::shared()); }
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[must_use]
pub struct Split {
    pub(crate) per_player: bool,
}

impl Split {
    /// One picture for everyone, from one camera. Frame functions run once, for the first player.
    /// Give the scene a camera that keeps everybody in view, or one that stands still.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// fn arena(scene: &mut Scene) {
    ///     scene.camera(Camera2d::fit(24.0, 14.0).keeping_us_in_view(40.0));
    ///     scene.split(Split::shared());
    /// }
    /// ```
    pub const fn shared() -> Self {
        Self { per_player: false }
    }

    /// Give each local player a camera, controls and screen values. Every
    /// picture runs the frame functions once for each player, in seat order.
    /// The first player handles match and save requests.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// fn race(scene: &mut Scene) {
    ///     scene.split(Split::per_player());
    /// }
    /// ```
    pub const fn per_player() -> Self {
        Self { per_player: true }
    }
}

/// A rectangle in drawable pixels, shared by camera, UI and compositor.
/// Split at whole pixels so adjoining views leave no gaps on odd sizes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ViewRect {
    pub(crate) origin: [u32; 2],
    pub(crate) extent: [u32; 2],
}
impl ViewRect {
    pub(crate) fn for_player(full: [u32; 2], count: usize, index: usize) -> Self {
        debug_assert!((1..=4).contains(&count) && index < count);
        let [w, h] = full;
        let [x, y] = [w / 2, h / 2];
        let (origin, extent) = match count {
            1 => ([0, 0], full),
            2 if w >= h => {
                if index == 0 {
                    ([0, 0], [x, h])
                } else {
                    ([x, 0], [w - x, h])
                }
            }
            2 => {
                if index == 0 {
                    ([0, 0], [w, y])
                } else {
                    ([0, y], [w, h - y])
                }
            }
            3 if index == 2 => ([0, y], [w, h - y]),
            _ => {
                let (left, width) = if index.is_multiple_of(2) {
                    (0, x)
                } else {
                    (x, w - x)
                };
                let (top, height) = if index < 2 { (0, y) } else { (y, h - y) };
                ([left, top], [width, height])
            }
        };
        Self { origin, extent }
    }

    #[expect(
        clippy::cast_precision_loss,
        reason = "drawable dimensions fit in 24 bits"
    )]
    pub(crate) fn size(self) -> [f32; 2] {
        self.extent.map(|n| n.max(1) as f32)
    }
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "only bounded positive pixel counts reach the cast"
    )]
    pub(crate) fn pixels(view: Option<[f32; 2]>) -> [u32; 2] {
        view.filter(|size| size.iter().all(|n| n.is_finite() && *n > 0.0))
            .map_or([1280, 720], |size| {
                size.map(|n| n.round().clamp(1.0, 16384.0) as u32)
            })
    }
}
