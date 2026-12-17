//! The v2 widget platform on the agent side (`docs/PROTOCOL.md` sections 7-13): provider and
//! action registry, demand-driven feed hub, widget-data and secret stores.

mod feeds;
mod http;
mod ratelimit;
mod registry;
mod secrets;
mod widget_data;

pub use feeds::{EventSink, FeedHub, FeedHubOptions};
pub use http::HttpClient;
pub use ratelimit::RateLimiter;
pub use registry::{ActionHandler, Provider, ProviderCtx, Registry};
pub use secrets::{valid_secret_name, FileSecretStore, MemSecretStore, SecretStore};
pub use widget_data::{WidgetDataError, WidgetDataStore, MAX_WIDGET_DATA_BYTES};
