//! Cooked pages use the same verified store. A release reads once. A development page polls
//! the server for newer publications, one request at a time.

use std::future::Future;

use thrum_asset::{
    AssetError, BrowserFetch, BrowserTransportError, DevClient, Fetch, FetchReply, Head,
    ProductBytes,
};
use thrum_render::products::RemoteFeed;
use wasm_bindgen::{JsCast, JsValue};

/// The origin the store client is given; each request it makes is moved beside the publication.
const ORIGIN: &str = "http://exported.store";

/// Read the cooked store of an exported page: its publication record at `publication`, a whole
/// address of any name and path, and its products at `cas/<hash>` beside that record. Everything
/// is read once and nothing is asked again, so any static host serves it.
///
/// A scene's own `create_game_scene` reads its store with this, as the kit's entry for a release
/// page does. A page that follows a cooker's watcher polls a [`DevClient`] instead.
/// # Errors
/// A file that does not arrive, or a record, manifest or product that fails its check.
pub async fn read_exported_store(publication: &str) -> Result<RemoteFeed, AssetError> {
    ExportedStore::Publication(publication.to_owned())
        .read()
        .await
}

/// Read a release page through its progress-reporting fetch callback.
/// # Errors
/// Returns the page's rejection or a verification error before the feed becomes visible.
pub async fn read_page_store(take: js_sys::Function) -> Result<RemoteFeed, JsValue> {
    ExportedStore::Page(take)
        .read()
        .await
        .map_err(|error| match error {
            AssetError::BrowserTransport(BrowserTransportError::Rejected(why)) => why,
            error => JsValue::from_str(&error.to_string()),
        })
}

enum ExportedStore {
    Publication(String),
    Page(js_sys::Function),
}

impl ExportedStore {
    async fn read(self) -> Result<RemoteFeed, AssetError> {
        DevClient::new(self, ORIGIN)?
            .poll()
            .await?
            .map(RemoteFeed::new)
            .ok_or(AssetError::Malformed("exported store has no publication"))
    }
}

enum File<F> {
    Browser(F),
    Page(Result<JsValue, JsValue>),
}

impl Fetch for ExportedStore {
    fn get(&self, url: &str) -> impl Future<Output = Result<FetchReply, AssetError>> + use<> {
        let path = url.strip_prefix(ORIGIN).unwrap_or(url);
        // Start every fetch now. The batch awaits its replies afterwards.
        let file = match self {
            Self::Page(take) => File::Page(take.call1(&JsValue::UNDEFINED, &path.into())),
            Self::Publication(publication) => {
                let folder = publication.rfind('/').map_or("", |end| &publication[..end]);
                let request = if path == "/head" {
                    BrowserFetch.get(publication)
                } else {
                    BrowserFetch.get(&format!("{folder}{path}"))
                };
                File::Browser(request)
            }
        };
        async move {
            let started = match file {
                File::Browser(reply) => return reply.await,
                File::Page(started) => started,
            };
            let refused = |why| AssetError::BrowserTransport(BrowserTransportError::Rejected(why));
            let started: js_sys::Promise = started.map_err(refused)?.dyn_into().map_err(refused)?;
            let buffer = wasm_bindgen_futures::JsFuture::from(started)
                .await
                .map_err(refused)?;
            let bytes = js_sys::Uint8Array::new(&buffer);
            let body = ProductBytes::fill(bytes.length() as usize, |body| bytes.copy_to(body));
            Ok(FetchReply { status: 200, body })
        }
    }
}

/// One live store per page. The mutable poll loan prevents overlapping generations.
pub struct LiveStore {
    client: DevClient<BrowserFetch>,
    feed: RemoteFeed,
}

impl LiveStore {
    /// Follow a checked origin and return the first complete publication.
    /// # Errors
    /// The origin, transport or publication failed verification.
    pub async fn open(origin: &str) -> Result<(Self, RemoteFeed, Head), AssetError> {
        let mut client = DevClient::new(BrowserFetch, origin)?;
        let first = client
            .poll()
            .await?
            .ok_or(AssetError::Malformed("no cooked store publication"))?;
        let head = first.head();
        let feed = RemoteFeed::new(first);
        Ok((
            Self {
                client,
                feed: feed.clone(),
            },
            feed,
            head,
        ))
    }

    /// Report a head only after this device accepted the complete publication.
    /// # Errors
    /// A failed fetch leaves the last verified feed intact.
    pub async fn poll(&mut self) -> Result<Option<Head>, AssetError> {
        let Some(next) = self.client.poll().await? else {
            return Ok(None);
        };
        let head = next.head();
        Ok(self.feed.try_publish(next).then_some(head))
    }
}
