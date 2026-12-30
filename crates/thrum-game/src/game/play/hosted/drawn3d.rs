//! Open the drawing pair declared by a frame. There is no frame scan on
//! the picture path and no reference to a concrete device implementation.
use crate::{
    frame::{ViewerScreen, draw3d::writer::UsesDraw3d},
    game::adapters::{Initializer, Made, Write},
};
use thrum_asset_gpu::CookedAssets;

pub(super) type Writer = Box<dyn Write<ViewerScreen>>;

pub(super) fn prepare(
    initialize: Initializer,
    cooked: Option<&CookedAssets>,
    particles: u32,
) -> Option<Made<ViewerScreen>> {
    let declared = initialize().into_inner().downcast::<UsesDraw3d>().ok()?;
    Some((declared.host.make)(
        cooked.map(CookedAssets::lease),
        particles,
    ))
}

#[cfg(test)]
mod tests;
