//! Loan only the local delivery queues and published values to screen arguments.

use super::{EventCursor, FrameArgument, FrameContext};
use crate::{Data, MyOffer, Outbox, Result};

impl FrameArgument for Outbox<'_> {
    type Scratch = ();
    type Item<'a> = Outbox<'a>;

    fn item<'a>(
        (): &'a mut (),
        context: &'a FrameContext<'_>,
        _: &EventCursor,
    ) -> Result<Outbox<'a>> {
        Ok(Outbox::new(
            context.player,
            context.command_readers,
            context.outbox_closed,
            context.outbox,
        ))
    }
}

impl<T: Data> FrameArgument for MyOffer<'_, T> {
    type Scratch = ();
    type Item<'a> = MyOffer<'a, T>;
    fn needs(needs: &mut Vec<crate::frame::Need>) {
        needs.push(crate::frame::Need::data::<T>(crate::frame::NeedKind::Offer));
    }

    fn item<'a>(
        (): &'a mut (),
        context: &'a FrameContext<'_>,
        _: &EventCursor,
    ) -> Result<Self::Item<'a>> {
        Ok(MyOffer::for_viewers(
            &context.world.offers,
            context.player,
            context.replies,
            context.input.friends.iter().map(|friend| friend.player),
        ))
    }
}
