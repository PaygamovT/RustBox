//! Group "web-accounts" (Web & data category): accounts and services reached over the network.
//!
//! Every credential is a *secret name* in the widget options (`docs/PROTOCOL.md` section 11); the
//! value is read from the `SecretStore` when sampling and never put into a feed, error or log.
//! URLs typed by the user pass the guard in `net.rs`: link-local / cloud-metadata addresses are
//! refused, LAN and loopback hosts are fine; redirects are not followed; bodies are size limited.
//!
//! | feed | interval | data |
//! |---|---|---|
//! | `mail:<accounts>` | 60 s | `{accounts: [{name, unseen, folders: [{name, unseen, total, error?}], error?}]}` (IMAP STATUS only) |
//! | `inbox` | 2 s | `{count, items: [{title, text, level, t}]}` (`POST /api/notify`) |
//! | `slack:<token secret>` | 60 s | `{team, mentions, dms, items: [{kind, who, where, text, ts, count?}]}` |
//! | `trello:<key secret>\|<token secret>` | 120 s | `{cards: [{id, name, due, done, board, list, labels, url}]}` |
//! | `ha:<url>\|<token secret>\|<entities>` | 5 s | `{entities: [{id, label, name, domain, state, unit?, device_class?, brightness?}]}` |
//! | `ha-voice:<url>` | 10 s | `{reachable, last: {text, reply, t}\|null}` |
//! | `hadash:<url>` | 20 s | `{host, reachable, status}` |
//! | `mqtt:<broker>\|<password secret>\|<topics>` | 1 s | `{connected, error, last_msg, values: {key: {topic, value, t}}}` |
//! | `jellyfin:<url>\|<key secret>\|<limit>` | 15 s | `{playing, resume, latest: [item], posters: {id: base64 jpeg}}` |
//! | `camera:<secs>\|<url or secret:name>` | `secs` (1..60) | `{jpeg (base64), w, h, t}` |
//! | `klipper:<url>\|<key secret>`, `octoprint:<url>\|<key secret>`, `bambu:<host>\|<serial>\|<code secret>` | 5 / 5 / 10 s | `{state, progress, file, remaining_s, eta, layer, total_layers, temps: [{label, cur, target}]}` |
//!
//! Actions (declared by the widgets; every handler re-reads the widget's options from the current
//! config): `ha.call {entity_id, op?}` and `ha.voice {text}` (both need `control`), `mqtt.publish
//! {id}` (needs `control`; the id must be one of the widget's `actions` lines), `trello.open {id}`
//! (needs `open`; only addresses of the last card list), `inbox.clear`.

use rustbox_protocol::Widget;

#[path = "web_accounts/ha.rs"]
mod ha;
#[path = "web_accounts/imap.rs"]
mod imap;
#[path = "web_accounts/inbox.rs"]
pub mod inbox;
#[path = "web_accounts/mail.rs"]
mod mail;
#[path = "web_accounts/media.rs"]
mod media;
#[path = "web_accounts/mqtt.rs"]
mod mqtt;
#[path = "web_accounts/mqtt_feed.rs"]
mod mqtt_feed;
#[path = "web_accounts/net.rs"]
pub(crate) mod net;
#[path = "web_accounts/printers.rs"]
mod printers;
#[path = "web_accounts/slack.rs"]
mod slack;
#[cfg(test)]
#[path = "web_accounts/testutil.rs"]
pub(crate) mod testutil;
#[path = "web_accounts/tls.rs"]
pub(crate) mod tls;
#[path = "web_accounts/nas.rs"]
mod nas;
#[path = "web_accounts/trello.rs"]
mod trello;

/// Non-empty trimmed lines of a text option.
pub(crate) fn text_lines(text: &str) -> Vec<&str> {
    text.lines().map(str::trim).filter(|l| !l.is_empty()).collect()
}

pub(crate) fn opt_str<'a>(w: &'a Widget, key: &str) -> &'a str {
    w.options.get(key).and_then(|v| v.as_str()).unwrap_or("")
}

pub(crate) fn opt_bool(w: &Widget, key: &str, default: bool) -> bool {
    w.options.get(key).and_then(|v| v.as_bool()).unwrap_or(default)
}

pub fn register(reg: &mut crate::platform::Registry) {
    mail::register(reg);
    inbox::register(reg);
    slack::register(reg);
    trello::register(reg);
    ha::register(reg);
    mqtt_feed::register(reg);
    media::register(reg);
    printers::register(reg);
    nas::register(reg);
}
