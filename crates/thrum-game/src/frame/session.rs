//! Only the primary viewer receives the match controls. The callback
//! can read its snapshot and stage requests for a successful submission.
use super::{EventCursor, FrameArgument, FrameContext};
use crate::game::multiplayer::screen::Session;

impl FrameArgument for Session<'_> {
    type Scratch = ();
    const PRIMARY_ONLY: bool = true;
    type Item<'a> = Session<'a>;

    fn item<'a>(
        (): &'a mut (),
        context: &'a FrameContext<'_>,
        _: &EventCursor,
    ) -> crate::Result<Session<'a>> {
        Ok(Session::frame(context.session, context.requests))
    }
}
