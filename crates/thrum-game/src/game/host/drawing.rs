//! Only a frame function declaring Draw3d brings the device writer and
//! its shaders into a playable game.
use crate::frame::draw3d::{argument::Draw3d, writer::UsesDraw3d};
use crate::frame::{EventCursor, FrameArgument, FrameContext, MakeValue, Need, NeedKind};
use std::cell::RefCell;

fn uses_draw3d() -> MakeValue {
    fn make() -> RefCell<Box<dyn std::any::Any + Send>> {
        RefCell::new(Box::new(UsesDraw3d::new(
            #[cfg(all(
                thrum_play,
                any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
            ))]
            #[cfg(not(thrum_flat))]
            crate::game::play::hosted::presenter::DRAWN,
        )))
    }
    (std::any::TypeId::of::<UsesDraw3d>(), make)
}

impl FrameArgument for Draw3d<'_> {
    type Scratch = ();
    type Item<'a> = Draw3d<'a>;

    fn screen() -> Option<MakeValue> {
        Some(uses_draw3d())
    }

    fn needs(needs: &mut Vec<Need>) {
        needs.push(Need::of::<Draw3d<'static>>(NeedKind::Deep));
    }

    fn item<'a>(
        (): &'a mut (),
        context: &'a FrameContext<'_>,
        _: &EventCursor,
    ) -> crate::Result<Self::Item<'a>> {
        Ok(Draw3d::within(context.looks))
    }
}
