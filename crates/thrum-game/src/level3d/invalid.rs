//! Refusals shared by level assembly and terrain validation.
use crate::Error;

pub(super) fn refused(object: &str, reason: String) -> Error {
    refused_with(
        object,
        reason,
        "Use finite shapes with a size, within 32,768 m of the origin on each axis.",
    )
}

pub(super) fn refused_with(object: &str, reason: String, fix: &'static str) -> Error {
    Error::refused("T0609", format!("level collision, {object}"), reason, fix)
}
