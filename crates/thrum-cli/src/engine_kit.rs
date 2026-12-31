//! Compiled-engine files shared with `crates/thrum-engine` (built with `std` only).

#[expect(clippy::disallowed_methods, reason = "it has no `crate::fs`")]
pub(crate) mod fetch;
#[expect(clippy::disallowed_methods, reason = "it has no `crate::fs`")]
pub(crate) mod licences;
#[expect(clippy::disallowed_methods, reason = "it has no `crate::fs`")]
pub(crate) mod objects;
#[expect(clippy::disallowed_methods, reason = "it has no `crate::fs`")]
pub(crate) mod release;
#[expect(clippy::disallowed_methods, reason = "it has no `crate::fs`")]
pub(crate) mod set;
