//! Platform-independent core of the phone panel: connection manager, layout
//! engine, paging and widget view models. Nothing in here touches the UI toolkit,
//! so everything is unit-testable on any host.

pub mod backoff;
pub mod chime;
pub mod clock;
pub mod demo;
pub mod engine;
pub mod format;
pub mod history;
#[cfg(not(target_arch = "wasm32"))]
pub mod http;
pub mod i18n;
pub mod layout;
#[cfg(not(target_arch = "wasm32"))]
pub mod manager;
#[cfg(target_arch = "wasm32")]
#[path = "manager_web.rs"]
pub mod manager;
pub mod model;
pub mod outbox;
pub mod paging;
pub mod pairform;
pub mod pairlink;
pub mod phrases;
pub mod snapshot;
pub mod storage;
#[cfg(not(target_arch = "wasm32"))]
pub mod tls;
pub mod toast;
pub mod voice;
pub mod wake;
#[cfg(target_arch = "wasm32")]
pub mod web;
