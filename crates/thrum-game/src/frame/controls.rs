//! Only the frame adapter needs the callback context. Each argument receives
//! its sample, remapping controls or the pad selected for this player.

use super::{
    EventCursor, FrameArgument, FrameContext,
    input::{CaptureBinding, MyInput, Pointer},
    pad::{Bindings, Rumble},
};
use crate::{
    Result,
    input::{
        bindings::{ActionMap, InputContext},
        device::{DeviceInput, ScreenActions},
    },
};

impl<A: ScreenActions> FrameArgument for MyInput<'_, A> {
    type Scratch = A;
    type Item<'a> = MyInput<'a, A>;

    const CAPTURE: CaptureBinding = (A::CONTEXT, A::MOUSE_LOOK);

    fn touch_bindings(
        bindings: &mut Vec<(Option<InputContext>, &'static [super::touch::TouchBinding])>,
    ) {
        if !A::TOUCH_CONTROLS.is_empty() {
            bindings.push((A::CONTEXT, A::TOUCH_CONTROLS));
        }
    }

    fn actions(maps: &mut Vec<ActionMap>) {
        maps.push(ActionMap::of::<A>());
    }

    fn needs(needs: &mut Vec<super::Need>) {
        needs.push(super::Need::of::<A>(super::NeedKind::Actions(A::CONTEXT)));
    }

    fn item<'a>(
        scratch: &'a mut Self::Scratch,
        context: &'a FrameContext<'_>,
        _: &EventCursor,
    ) -> Result<Self::Item<'a>> {
        scratch.sample(&DeviceInput::frame::<A>(context.input));
        Ok(MyInput::from_sample(
            scratch,
            context.input.device,
            #[cfg(feature = "dev")]
            context.trace,
        ))
    }
}

impl FrameArgument for Pointer {
    type Scratch = ();
    type Item<'a> = Self;

    fn needs(needs: &mut Vec<super::Need>) {
        needs.push(super::Need::of::<Self>(super::NeedKind::Pointer));
    }

    fn item<'a>((): &'a mut (), context: &'a FrameContext<'_>, _: &EventCursor) -> Result<Self> {
        Ok(Self::from_input(context.input))
    }
}

impl FrameArgument for Bindings<'_> {
    type Scratch = ();
    type Item<'a> = Bindings<'a>;

    fn item<'a>(
        (): &'a mut (),
        context: &'a FrameContext<'_>,
        _: &EventCursor,
    ) -> Result<Bindings<'a>> {
        Ok(Bindings::new(
            context.input,
            context.seats.seating.halves(),
            context.choices,
        ))
    }
}

impl FrameArgument for Rumble<'_> {
    type Scratch = ();
    type Item<'a> = Rumble<'a>;

    fn item<'a>(
        (): &'a mut (),
        context: &'a FrameContext<'_>,
        _: &EventCursor,
    ) -> Result<Rumble<'a>> {
        Ok(Rumble::new(context.input, context.player, context.choices))
    }
}
