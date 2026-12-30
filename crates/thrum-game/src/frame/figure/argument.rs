//! Bind the published feet for one callback, without changing their source.
use super::steps::Footsteps;
use crate::frame::{EventCursor, FrameArgument, FrameContext, Need, NeedKind};
use std::sync::Arc;
impl FrameArgument for Footsteps {
    type Scratch = ();
    type Item<'a> = Self;

    fn needs(needs: &mut Vec<Need>) {
        needs.push(Need::of::<Self>(NeedKind::Deep));
    }

    fn item<'a>(
        (): &'a mut (),
        context: &'a FrameContext<'_>,
        _: &EventCursor,
    ) -> crate::Result<Self::Item<'a>> {
        Ok(Self(Arc::clone(&context.looks.borrow().steps)))
    }
}
