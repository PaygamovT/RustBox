//! `manager` in a browser: there is no connection. The page around the panel (the editor, or the
//! demo) hands over the configuration and the data, and gets back what the panel would send.

use std::sync::{Arc, Mutex, MutexGuard};

use rustbox_protocol::{ActionRequest, Config, FeedEvent, State};
use serde::Deserialize;
use serde_json::{json, Value};

pub use crate::core::snapshot::*;
use crate::core::{wake, web};

/// How the page wants the panel to look.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default)]
pub struct Look {
    /// Width of the phone's screen in its own units; the canvas is scaled to it.
    pub width: f32,
    /// The phone's language, for a panel set to follow it.
    pub lang: String,
    /// The page draws handles over the widgets: nothing hides, rings or moves by itself.
    pub edit: bool,
}

impl Default for Look {
    fn default() -> Self {
        Look {
            width: 873.0,
            lang: "en".into(),
            edit: false,
        }
    }
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
enum Message {
    Look(Look),
    Config {
        config: Box<Config>,
    },
    State {
        state: Box<State>,
    },
    Feed {
        feed: FeedEvent,
    },
    /// A widget's stored document (tasks, timers, notes).
    Data {
        page: String,
        widget: String,
        #[serde(default)]
        rev: u64,
        data: Value,
    },
    /// Show this page.
    Page {
        page: String,
    },
    /// Name of the PC in the status line.
    Link {
        pc: String,
        #[serde(default)]
        wifi: bool,
    },
    Wallpaper {
        rev: String,
        /// The JPEG as a list of bytes would be slow: base64.
        jpeg: String,
    },
}

struct Shared {
    snap: Snapshot,
    look: Look,
}

static SHARED: Mutex<Option<Shared>> = Mutex::new(None);

struct Guard(MutexGuard<'static, Option<Shared>>);

fn shared() -> Guard {
    let mut g = SHARED.lock().unwrap_or_else(|p| p.into_inner());
    g.get_or_insert_with(|| {
        let mut snap = Snapshot::new();
        (snap.conn, snap.streaming, snap.paired) = (ConnState::Wifi, true, true);
        Shared {
            snap,
            look: Look::default(),
        }
    });
    Guard(g)
}

impl std::ops::Deref for Guard {
    type Target = Shared;
    fn deref(&self) -> &Shared {
        self.0.as_ref().expect("set by shared()")
    }
}

impl std::ops::DerefMut for Guard {
    fn deref_mut(&mut self) -> &mut Shared {
        self.0.as_mut().expect("set by shared()")
    }
}

pub fn look() -> Look {
    shared().look.clone()
}

/// A message of the page.
pub fn receive(text: &[u8]) -> Result<(), String> {
    let message: Message = serde_json::from_slice(text).map_err(|e| e.to_string())?;
    let mut s = shared();
    let config = matches!(message, Message::Config { .. });
    match message {
        Message::Look(l) => s.look = l,
        Message::Config { config } => s.snap.config = Some(*config),
        Message::State { state } => s.snap.state = Some(*state),
        Message::Feed { feed } => {
            // the page decides what is newer: it may play the same sample again
            s.snap.feeds.insert(feed.id.clone(), feed);
        }
        Message::Data {
            page,
            widget,
            rev,
            data,
        } => {
            s.snap
                .widget_data
                .insert((page, widget), WidgetData { rev, data });
        }
        Message::Page { page } => {
            let seq = s.snap.page_request.as_ref().map_or(0, |r| r.seq) + 1;
            s.snap.page_request = Some(PageRequest { seq, page });
        }
        Message::Link { pc, wifi } => {
            s.snap.pc = pc;
            s.snap.conn = if wifi {
                ConnState::Wifi
            } else {
                ConnState::Usb
            };
        }
        Message::Wallpaper { rev, jpeg } => {
            s.snap.wallpaper = crate::core::format::base64_decode(&jpeg).map(|b| Wallpaper {
                rev,
                bytes: Arc::new(b),
            });
        }
    }
    s.snap.rev += 1;
    let missing = if config {
        missing_feeds(&s.snap)
    } else {
        Vec::new()
    };
    drop(s);
    if !missing.is_empty() {
        web::send(&json!({ "type": "missing", "feeds": missing }));
    }
    wake::changed();
    Ok(())
}

/// The UI's way to send something; here it goes to the page.
pub struct Handle;

impl Handle {
    pub fn snapshot(&self) -> Snapshot {
        shared().snap.clone()
    }

    pub fn rev(&self) -> u64 {
        shared().snap.rev
    }

    pub fn claim(&self, _: ClaimRequest) {}

    pub fn forget(&self) {}

    pub fn post(&self, path: &str, body: Value, _label: &str) {
        web::send(&json!({ "type": "post", "path": path, "body": body }));
    }

    pub fn action(&self, req: ActionRequest) {
        web::send(&json!({ "type": "action", "action": req }));
    }

    /// Kept here and told to the page, which may store it.
    pub fn put_widget_data(&self, page: &str, widget: &str, data: Value) {
        let mut s = shared();
        let key = (page.to_string(), widget.to_string());
        let rev = s.snap.widget_data.get(&key).map_or(0, |d| d.rev) + 1;
        let message = json!({ "type": "data", "page": page, "widget": widget, "data": &data });
        s.snap.widget_data.insert(key, WidgetData { rev, data });
        s.snap.rev += 1;
        drop(s);
        web::send(&message);
        wake::changed();
    }

    /// The page has the documents, or gets them from the agent.
    pub fn fetch_widget_data(&self, page: &str, widget: &str) {
        web::send(&json!({ "type": "want", "page": page, "widget": widget }));
    }

    /// The page has the feed, or gets it from the agent.
    pub fn ask_feed(&self, id: &str) {
        web::send(&json!({ "type": "ask", "feed": id }));
    }

    pub fn report_page(&self, page: &str) {
        web::send(&json!({ "type": "page", "page": page }));
    }

    pub fn report_look(&self, _screen: (f32, f32), _lang: &str) {}

    pub fn fetch_package(&self) {}

    pub fn take_toasts(&self) -> Vec<String> {
        Vec::new()
    }
}
