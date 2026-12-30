//! Validate picture and sound declarations against the prepared rule plan.
pub(crate) mod kind;
pub(crate) mod together;
pub(crate) mod unread;

use super::definition::Definition;
use crate::{
    Error, Result,
    definition::scene::{named, no_phase, short},
    execution::scene::check::signatures,
};
use std::any::TypeId;

/// Refuse a frame function that reads what its scene never provides.
///
/// Its first picture would say so, and `thrum check` draws none.
pub(crate) fn frames(
    program: &crate::execution::program::Program,
    scene: usize,
    frames: &[crate::frame::FrameCallback],
    global: &[TypeId],
) -> Result {
    use crate::frame::NeedKind;
    let running = &program.names().ordered()[scene];
    for frame in frames {
        for need in frame.needs.iter().filter(|need| !need.optional) {
            match need.kind {
                NeedKind::Event
                | NeedKind::Offer
                | NeedKind::Flat
                | NeedKind::Deep
                | NeedKind::Pointer
                | NeedKind::Content
                | NeedKind::Actions(_) => {}
                NeedKind::Phase => {
                    let first = running.phase_values.first();
                    if first.is_none_or(|first| first.id() != need.id) {
                        return Err(no_phase(frame.name, "Phase", need.name));
                    }
                }
                NeedKind::Resource => {
                    let provided = need.id == running.id
                        || global.contains(&need.id)
                        || program
                            .scene_resources(scene)
                            .iter()
                            .any(|value| value.id() == need.id);
                    if !provided {
                        return Err(Error::refused(
                            "T0201",
                            format!("{}, Res", frame.name),
                            format!("resource {} has no provider", need.name),
                            "Register it with scene.resource(..) or Game::resource(..).",
                        ));
                    }
                }
            }
        }
    }
    Ok(())
}
