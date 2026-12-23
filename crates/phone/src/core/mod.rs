//! Platform-independent core of the phone panel: connection manager, layout
//! engine, paging and widget view models. Nothing in here touches the UI toolkit,
//! so everything is unit-testable on any host.

pub mod backoff;
pub mod demo;
pub mod engine;
pub mod format;
pub mod history;
pub mod http;
pub mod i18n;
pub mod layout;
pub mod manager;
pub mod model;
pub mod outbox;
pub mod paging;
pub mod pairform;
pub mod pairlink;
pub mod storage;
pub mod tls;
pub mod toast;
pub mod voice;
pub mod wake;
