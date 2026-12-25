//! Everything the panel shows, copied out of the connection manager under one lock. Nothing here
//! needs a network: in the browser the page around the panel fills it.

use std::collections::HashMap;
use std::sync::Arc;

use rustbox_protocol::{served_feed_ids, Config, FeedEvent, Info, State};
use serde_json::Value;

use crate::core::engine::Ready;
use crate::core::pairlink::PairLink;

/// What the UI shows as the link status.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnState {
    Connecting,
    Usb,
    Wifi,
    Offline,
}

/// Arguments of a pairing-by-code attempt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClaimRequest {
    pub hosts: Vec<String>,
    pub port: u16,
    pub code: String,
    /// Pin to this fingerprint; `None` = trust on first use (the UI then shows
    /// the `check` string so the user can compare it with the PC).
    pub fingerprint: Option<String>,
}

impl From<&PairLink> for ClaimRequest {
    fn from(l: &PairLink) -> Self {
        ClaimRequest {
            hosts: l.hosts.clone(),
            port: l.port,
            code: l.code.clone(),
            fingerprint: (!l.fingerprint.is_empty()).then(|| l.fingerprint.clone()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PairProgress {
    Idle,
    Working,
    /// `check` is `AB-12-CD`, to compare with the PC.
    Done {
        pc: String,
        check: String,
    },
    Failed(String),
}

/// The agent asked the phone to switch page (`seq` grows with every request).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageRequest {
    pub seq: u64,
    pub page: String,
}

/// Everything the UI needs, copied out under one lock.
#[derive(Debug, Clone)]
pub struct Snapshot {
    /// Bumped on every change.
    pub rev: u64,
    pub conn: ConnState,
    /// True while SSE is flowing (false = polling fallback or offline).
    pub streaming: bool,
    /// Pairing data is stored.
    pub paired: bool,
    pub pc: String,
    pub info: Option<Info>,
    pub state: Option<State>,
    pub config: Option<Config>,
    pub page_request: Option<PageRequest>,
    pub pair: PairProgress,
    pub last_error: String,
    /// Latest event of every feed seen (`feed` events + `GET /api/feed/<id>`).
    pub feeds: HashMap<String, FeedEvent>,
    /// User data of widgets, keyed by `(page id, widget id)`.
    pub widget_data: HashMap<(String, String), WidgetData>,
    /// The wallpaper image the theme asks for (JPEG bytes), once downloaded.
    pub wallpaper: Option<Wallpaper>,
    /// A new version of the app is here: the UI picks the moment to switch.
    pub update: Option<Ready>,
}

/// A downloaded wallpaper and the revision it was fetched for (`theme.wallpaper`).
#[derive(Debug, Clone)]
pub struct Wallpaper {
    pub rev: String,
    pub bytes: Arc<Vec<u8>>,
}

/// Content of one widget's user-data document (`docs/PROTOCOL.md` section 10).
#[derive(Debug, Clone, PartialEq)]
pub struct WidgetData {
    pub rev: u64,
    pub data: Value,
}

/// Merge a feed event into the cache. Duplicates and clearly older samples
/// (lower `rev` AND not newer in time) are ignored; a lower `rev` with a newer
/// timestamp is an agent restart and is accepted.
pub fn merge_feed(feeds: &mut HashMap<String, FeedEvent>, ev: FeedEvent) -> bool {
    if let Some(old) = feeds.get(&ev.id) {
        if old.rev == ev.rev && old.t == ev.t {
            return false;
        }
        if ev.rev < old.rev && ev.t <= old.t {
            return false;
        }
    }
    feeds.insert(ev.id.clone(), ev);
    true
}

/// Active feed ids of the current config that are not cached yet.
pub fn missing_feeds(s: &Snapshot) -> Vec<String> {
    s.config.as_ref().map_or_else(Vec::new, |c| {
        served_feed_ids(c)
            .into_iter()
            .filter(|id| !s.feeds.contains_key(id))
            .collect()
    })
}

impl Snapshot {
    pub(crate) fn new() -> Self {
        Snapshot {
            rev: 0,
            conn: ConnState::Connecting,
            streaming: false,
            paired: false,
            pc: String::new(),
            info: None,
            state: None,
            config: None,
            page_request: None,
            pair: PairProgress::Idle,
            last_error: String::new(),
            feeds: HashMap::new(),
            widget_data: HashMap::new(),
            wallpaper: None,
            update: None,
        }
    }
}
