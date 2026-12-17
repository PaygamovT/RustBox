//! Group "web-public" (Web & data category): widgets fed by public, key-less web sources or by
//! addresses the user typed. Catalogue: `crates/protocol/catalogue/web-public.json`.
//!
//! | feed | interval | source | `data` |
//! |---|---|---|---|
//! | `stocks:<symbols>` | 30 s | Yahoo chart API (`AAPL`), Tencent for `sh/sz/bj/hk` codes | `{quotes: [{symbol, name, price, prev, change, pct, currency, state, series}]}` (a failed symbol carries `error`) |
//! | `crypto:<cur>\|<coins>` | 5 min | CoinGecko markets | `{currency, coins: [{id, symbol, name, price, change_24h, spark}], missing}` |
//! | `exchange:<base>\|<symbols>\|<cbr>` | 1 h | Frankfurter (ECB), optional cbr-xml-daily for RUB | `{base, date, rates: [{code, rate, prev, change_pct, trend, source}], unsupported}` |
//! | `feeds:<urls>` | 10 min | RSS / Atom | `{items: [{title, link, source, t}], feeds: [{name, ok, error}]}` |
//! | `hackernews` | 15 min | HN Algolia front page | `{stories: [{id, title, url, domain, score, by, comments, t}]}` |
//! | `guba:<code>\|<count>` | 2 min | East Money forum | `{code, posts: [{id, title, author, time, reads, comments}]}` |
//! | `websites:<sites>` | 60 s | plain HTTP GET | `{sites: [{name, url, up, status, ms, error}]}` |
//! | `html:<url>` | 10 min | the page | `{url, title, html}` (at most 64 KiB) |
//! | `image:<url>\|<minutes>` | `minutes` (24 h when 0) | the image, shrunk to a JPEG | `{url, w, h, key, jpeg}` |
//! | `push:<key>` | 1 s (10 s for ntfy) | in-memory push store / ntfy topic | `{source, data, at}` |
//!
//! Actions: `web.refresh` (no-op, the hub resamples right after it), `feeds.open {link}` (opens a link
//! of the last feed snapshot in the PC's browser, only when the widget has `open: true`).
//!
//! Safety: addresses the user typed go through [`safe::SafeHttp`] (link-local/metadata ranges blocked
//! in the resolver, size and time limits, no credentials in URLs). Public APIs use the platform
//! client. `POST /api/push/<key>` is served by `server/routes.rs` and ends in [`push::set`].
//! No secret is ever put into a feed or an error (the optional ntfy token is read from the secret
//! `ntfy_token`).

use std::collections::HashSet;

use rustbox_protocol::Widget;
use serde_json::Value;

use crate::platform::{ActionHandler, ProviderCtx, Registry};

#[path = "web_public/markets.rs"]
mod markets;
#[path = "web_public/news.rs"]
mod news;
#[path = "web_public/push.rs"]
pub mod push;
#[path = "web_public/safe.rs"]
pub mod safe;
#[path = "web_public/sites.rs"]
mod sites;
#[cfg(test)]
#[path = "web_public/testutil.rs"]
mod testutil;

/// Base URLs of the public APIs (overridable so tests can use a fake server).
#[derive(Clone)]
pub struct Endpoints {
    pub yahoo: String,
    pub tencent_quote: String,
    pub tencent_minute: String,
    pub coingecko: String,
    pub frankfurter: String,
    pub cbr: String,
    pub algolia: String,
    pub guba: String,
    /// East Money list page (`<base>list,<code>,f.html`), the primary source of `guba`.
    pub guba_page: String,
}

impl Default for Endpoints {
    fn default() -> Self {
        Endpoints {
            yahoo: "https://query1.finance.yahoo.com".into(),
            tencent_quote: "https://qt.gtimg.cn/q=".into(),
            tencent_minute: "https://proxy.finance.qq.com/ifzqgtimg/appstock/app/minute/query?code=".into(),
            coingecko: "https://api.coingecko.com".into(),
            frankfurter: "https://api.frankfurter.dev".into(),
            cbr: "https://www.cbr-xml-daily.ru/daily_json.js".into(),
            algolia: "https://hn.algolia.com".into(),
            guba: "https://gbapi.eastmoney.com/webarticlelist/api/Article/Articlelist".into(),
            guba_page: "https://guba.eastmoney.com/".into(),
        }
    }
}

/// Browser-like agent string: Yahoo and East Money refuse unknown clients.
pub const BROWSER_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/124.0 Safari/537.36";

/// Split a user list (`a, b  c;d\ne`) into unique, non-empty items.
pub fn split_list(s: &str) -> Vec<String> {
    let mut seen = HashSet::new();
    s.split(|c: char| c == ',' || c == ';' || c == '|' || c.is_whitespace())
        .map(str::trim)
        .filter(|x| !x.is_empty())
        .filter(|x| seen.insert(x.to_string()))
        .map(String::from)
        .collect()
}

/// Percent-encode a query value.
pub fn url_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Downsample `v` to at most `max` points (keeps the first and the last).
pub fn thin(v: &[f64], max: usize) -> Vec<f64> {
    if v.len() <= max || max < 2 {
        return v.to_vec();
    }
    (0..max)
        .map(|i| v[i * (v.len() - 1) / (max - 1)])
        .collect()
}

/// Round to `d` decimals so the feed does not churn on float noise.
pub fn round(x: f64, d: i32) -> f64 {
    let k = 10f64.powi(d);
    (x * k).round() / k
}

struct Refresh;

impl ActionHandler for Refresh {
    fn actions(&self) -> &'static [&'static str] {
        &["web.refresh"]
    }
    fn handle(&self, _: &ProviderCtx, _: &Widget, _: &str, _: &Value) -> anyhow::Result<Value> {
        Ok(Value::Null)
    }
}

pub fn register(reg: &mut Registry) {
    markets::register(reg, Endpoints::default());
    news::register(reg, Endpoints::default());
    sites::register(reg);
    push::register(reg);
    reg.register_action_handler(Box::new(Refresh));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_and_helpers() {
        assert_eq!(split_list(" AAPL, msft ;AAPL\nBTC-USD "), ["AAPL", "msft", "BTC-USD"]);
        assert!(split_list(" , ").is_empty());
        assert_eq!(url_encode("a b&c/é"), "a%20b%26c%2F%C3%A9");
        let v: Vec<f64> = (0..100).map(f64::from).collect();
        let t = thin(&v, 10);
        assert_eq!((t.len(), t[0], t[9]), (10, 0.0, 99.0));
        assert_eq!(thin(&v[..5], 10).len(), 5);
        assert_eq!(round(1.23456, 2), 1.23);
    }

    #[test]
    fn every_catalogue_feed_has_a_provider() {
        let mut reg = Registry::new();
        crate::providers::register_all(&mut reg);
        for t in ["stocks", "crypto", "exchange", "feeds", "hackernews", "guba", "websites", "html", "image", "push"] {
            let def = rustbox_protocol::widget_def(t).unwrap_or_else(|| panic!("{t} missing in the catalogue"));
            for f in &def.feeds {
                let name = f.split(':').next().unwrap();
                assert!(reg.provider(name).is_some(), "no provider for feed {f}");
            }
            for a in &def.actions {
                assert!(reg.action_handler(a).is_some(), "no handler for action {a}");
            }
        }
    }
}
