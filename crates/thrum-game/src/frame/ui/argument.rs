//! Bind the drawing cursor to one interface and input snapshot.
use super::Ui;
use crate::{
    Result,
    frame::{EventCursor, FrameArgument, FrameContext},
};

impl<'a> Ui<'a> {
    pub(in crate::frame) fn of(context: &'a FrameContext<'_>) -> Self {
        let within = context.interface.borrow().within;
        Self {
            state: context.interface,
            input: context.input,
            place: within.map(|(group, _)| group),
            ordinal: within.map_or(0, |(_, part)| part),
            style: None,
        }
    }
}

impl FrameArgument for Ui<'_> {
    type Scratch = ();
    type Item<'a> = Ui<'a>;
    const USES_UI: bool = true;

    fn item<'a>((): &'a mut (), context: &'a FrameContext<'_>, _: &EventCursor) -> Result<Ui<'a>> {
        Ok(Ui::of(context))
    }
}
