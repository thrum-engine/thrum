//! Transport contract for all clients of an authoring server.

use crate::{AssetError, ProductBytes};
use std::future::Future;

/// One HTTP reply as the client needs it: the status and the whole body.
#[derive(Debug)]
pub struct FetchReply {
    /// HTTP status code.
    pub status: u16,
    /// Response body in aligned storage, so a verified product is used without another copy.
    pub body: ProductBytes,
}

/// A GET transport for [`super::DevClient`].
pub trait Fetch {
    /// Request `url`. Implementations should start the request when this is called rather than
    /// when the future is first polled, so the client can issue every missing product at once.
    /// The future borrows neither the transport nor `url`.
    ///
    /// # Errors
    /// [`AssetError::Transport`] when no reply arrives. Any status is a reply, not an error.
    fn get(&self, url: &str) -> impl Future<Output = Result<FetchReply, AssetError>> + use<Self>;
}
