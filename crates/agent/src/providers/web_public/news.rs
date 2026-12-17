//! `feeds` (RSS/Atom), `hackernews` and `guba` feeds plus the `feeds.open` action.

use std::sync::Mutex;
use std::time::Duration;

use anyhow::{anyhow, bail, Result};
use rustbox_protocol::Widget;
use serde_json::{json, Value};

use super::safe::{check_url, SafeHttp};
use super::{split_list, url_encode, Endpoints, BROWSER_UA};
use crate::platform::{ActionHandler, Provider, ProviderCtx, Registry};

const UA: &[(&str, &str)] = &[("User-Agent", BROWSER_UA), ("Accept", "application/json")];
const MAX_FEEDS: usize = 8;
const MAX_ITEMS: usize = 50;
const FEED_BYTES: u64 = 1_000_000;

/// Links of the latest `feeds` snapshots; `feeds.open` only opens one of these.
static LINKS: Mutex<Vec<String>> = Mutex::new(Vec::new());

pub fn register(reg: &mut Registry, ep: Endpoints) {
    reg.register_provider(Box::new(Feeds { http: SafeHttp::new(Duration::from_secs(6)) }));
    reg.register_provider(Box::new(HackerNews { ep: ep.clone() }));
    reg.register_provider(Box::new(Guba { ep }));
    reg.register_action_handler(Box::new(Open));
}

// ---------------------------------------------------------------- xml

/// Decode the five XML entities and numeric references.
pub fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        let tail = &rest[i..];
        match tail.find(';').filter(|e| *e <= 10) {
            Some(e) => {
                let ent = &tail[1..e];
                let ch = match ent {
                    "amp" => Some('&'),
                    "lt" => Some('<'),
                    "gt" => Some('>'),
                    "quot" => Some('"'),
                    "apos" => Some('\''),
                    "nbsp" => Some(' '),
                    _ => ent
                        .strip_prefix("#x")
                        .or_else(|| ent.strip_prefix("#X"))
                        .and_then(|h| u32::from_str_radix(h, 16).ok())
                        .or_else(|| ent.strip_prefix('#').and_then(|d| d.parse().ok()))
                        .and_then(char::from_u32),
                };
                match ch {
                    Some(c) => {
                        out.push(c);
                        rest = &tail[e + 1..];
                    }
                    None => {
                        out.push('&');
                        rest = &tail[1..];
                    }
                }
            }
            None => {
                out.push('&');
                rest = &tail[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// Text of a tag body: CDATA and entities decoded, inner tags removed, spaces collapsed.
fn clean_text(raw: &str) -> String {
    let mut out = String::new();
    let mut rest = raw;
    while !rest.is_empty() {
        if let Some(r) = rest.strip_prefix("<![CDATA[") {
            let end = r.find("]]>").unwrap_or(r.len());
            out.push_str(&clean_text(&r[..end]));
            rest = r.get(end + 3..).unwrap_or("");
        } else if rest.starts_with('<') && rest[1..].starts_with(|c: char| c.is_ascii_alphabetic() || c == '/' || c == '!') {
            let end = rest.find('>').map_or(rest.len(), |e| e + 1);
            rest = &rest[end..];
        } else {
            let next = rest[1..].find('<').map_or(rest.len(), |e| e + 1);
            out.push_str(&unescape(&rest[..next]));
            rest = &rest[next..];
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Blocks `<tag ...>...</tag>` (case-insensitive tag name), as `(attributes, body)`.
fn blocks<'a>(xml: &'a str, tag: &str) -> Vec<(&'a str, &'a str)> {
    let lower = xml.to_ascii_lowercase();
    let (open, close) = (format!("<{tag}"), format!("</{tag}>"));
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(i) = lower[at..].find(&open).map(|i| i + at) {
        let after = i + open.len();
        // `<item` must be followed by `>`, `/` or whitespace (not `<items`)
        let Some(c) = lower[after..].chars().next() else { break };
        if !(c == '>' || c == '/' || c.is_whitespace()) {
            at = after;
            continue;
        }
        let Some(gt) = lower[after..].find('>').map(|g| g + after) else { break };
        if lower.as_bytes()[gt - 1] == b'/' {
            out.push((&xml[after..gt - 1], ""));
            at = gt + 1;
            continue;
        }
        let Some(end) = lower[gt..].find(&close).map(|e| e + gt) else { break };
        out.push((&xml[after..gt], &xml[gt + 1..end]));
        at = end + close.len();
    }
    out
}

fn first_text(xml: &str, tags: &[&str]) -> Option<String> {
    tags.iter()
        .find_map(|t| blocks(xml, t).into_iter().map(|(_, b)| clean_text(b)).find(|s| !s.is_empty()))
}

fn attr(attrs: &str, name: &str) -> Option<String> {
    let lower = attrs.to_ascii_lowercase();
    let i = lower.find(&format!("{name}="))? + name.len() + 1;
    let q = attrs[i..].chars().next().filter(|c| *c == '"' || *c == '\'')?;
    let end = attrs[i + 1..].find(q)?;
    Some(unescape(&attrs[i + 1..i + 1 + end]))
}

/// Publication time in ms from RFC 2822 (RSS) or RFC 3339 (Atom).
pub fn parse_time(s: &str) -> Option<i64> {
    let s = s.trim();
    chrono::DateTime::parse_from_rfc2822(s)
        .or_else(|_| chrono::DateTime::parse_from_rfc3339(s))
        .ok()
        .map(|d| d.timestamp_millis())
}

pub struct Item {
    pub title: String,
    pub link: String,
    pub t: Option<i64>,
}

/// `(feed title, items)` of an RSS 2.0, RSS 1.0 or Atom document.
pub fn parse_feed(xml: &str) -> Result<(String, Vec<Item>)> {
    let mut entries = blocks(xml, "item");
    let atom = entries.is_empty();
    if atom {
        entries = blocks(xml, "entry");
    }
    if entries.is_empty() {
        bail!("not an RSS or Atom feed");
    }
    // the channel title is the first <title> before the first entry
    let first = xml.to_ascii_lowercase().find(if atom { "<entry" } else { "<item" }).unwrap_or(xml.len());
    let title = first_text(&xml[..first], &["title"]).unwrap_or_default();
    let items = entries
        .into_iter()
        .filter_map(|(_, body)| {
            let title = first_text(body, &["title"])?;
            let link = if atom {
                let links = blocks(body, "link");
                links
                    .iter()
                    .find(|(a, _)| attr(a, "rel").is_none_or(|r| r == "alternate"))
                    .or(links.first())
                    .and_then(|(a, _)| attr(a, "href"))
                    .unwrap_or_default()
            } else {
                first_text(body, &["link"]).unwrap_or_default()
            };
            let t = first_text(body, &["pubdate", "published", "updated", "dc:date"]).and_then(|d| parse_time(&d));
            Some(Item { title, link, t })
        })
        .collect();
    Ok((title, items))
}

// ---------------------------------------------------------------- feeds

struct Feeds {
    http: SafeHttp,
}

/// `Name=https://...` or a bare URL.
fn feed_spec(token: &str) -> (Option<String>, String) {
    match token.split_once('=') {
        Some((n, u)) if !n.is_empty() && !n.contains('/') && !n.contains(':') && u.starts_with("http") => {
            (Some(n.replace('_', " ")), u.to_string())
        }
        _ => (None, token.to_string()),
    }
}

fn host_of(url: &str) -> String {
    check_url(url)
        .ok()
        .and_then(|u| u.host().map(|h| h.trim_start_matches("www.").to_string()))
        .unwrap_or_else(|| url.to_string())
}

impl Provider for Feeds {
    fn name(&self) -> &'static str {
        "feeds"
    }
    fn interval(&self, _: Option<&str>) -> Duration {
        Duration::from_secs(10 * 60)
    }
    fn sample(&self, _ctx: &ProviderCtx, param: Option<&str>) -> Result<Value> {
        let specs: Vec<_> = split_list(param.ok_or_else(|| anyhow!("no feeds"))?)
            .iter()
            .take(MAX_FEEDS)
            .map(|t| feed_spec(t))
            .collect();
        if specs.is_empty() {
            bail!("no feed addresses");
        }
        let results: Vec<Result<(String, Vec<Item>)>> = std::thread::scope(|s| {
            let hs: Vec<_> = specs
                .iter()
                .map(|(_, url)| {
                    s.spawn(move || {
                        let r = self.http.get(url, &[("Accept", "application/rss+xml, application/atom+xml, text/xml, */*")], FEED_BYTES)?;
                        if !(200..300).contains(&r.status) {
                            bail!("HTTP {}", r.status);
                        }
                        parse_feed(&r.text())
                    })
                })
                .collect();
            hs.into_iter().map(|h| h.join().unwrap_or_else(|_| Err(anyhow!("worker failed")))).collect()
        });
        let (mut items, mut feeds) = (Vec::new(), Vec::new());
        for ((name, url), r) in specs.iter().zip(results) {
            match r {
                Ok((title, list)) => {
                    let name = name.clone().or(Some(title).filter(|t| !t.is_empty())).unwrap_or_else(|| host_of(url));
                    feeds.push(json!({ "name": name, "ok": true }));
                    for i in list.into_iter().take(MAX_ITEMS) {
                        items.push(json!({ "title": i.title, "link": i.link, "source": name, "t": i.t }));
                    }
                }
                Err(e) => feeds.push(json!({ "name": name.clone().unwrap_or_else(|| host_of(url)), "ok": false, "error": e.to_string() })),
            }
        }
        if items.is_empty() && feeds.iter().all(|f| f["ok"] == false) {
            bail!("{}", feeds[0]["error"].as_str().unwrap_or("no feed could be read"));
        }
        // newest first, undated last (stable: keeps each feed's own order)
        items.sort_by_key(|i| std::cmp::Reverse(i["t"].as_i64().unwrap_or(i64::MIN)));
        items.truncate(MAX_ITEMS);
        *LINKS.lock().unwrap() = items.iter().filter_map(|i| i["link"].as_str().map(String::from)).collect();
        Ok(json!({ "items": items, "feeds": feeds }))
    }
}

struct Open;

impl ActionHandler for Open {
    fn actions(&self) -> &'static [&'static str] {
        &["feeds.open"]
    }
    fn handle(&self, _: &ProviderCtx, w: &Widget, _: &str, args: &Value) -> Result<Value> {
        if w.options.get("open").and_then(Value::as_bool) != Some(true) {
            bail!("opening articles on the PC is switched off in the widget options");
        }
        let link = args["link"].as_str().ok_or_else(|| anyhow!("no link"))?;
        if !LINKS.lock().unwrap().iter().any(|l| l == link) {
            bail!("unknown link");
        }
        check_url(link)?;
        open_in_browser(link)?;
        Ok(Value::Null)
    }
}

fn open_in_browser(url: &str) -> Result<()> {
    use std::process::{Command, Stdio};
    let mut cmd = if cfg!(windows) {
        let mut c = Command::new("rundll32");
        c.args(["url.dll,FileProtocolHandler", url]);
        c
    } else if cfg!(target_os = "macos") {
        let mut c = Command::new("open");
        c.arg(url);
        c
    } else {
        let mut c = Command::new("xdg-open");
        c.arg(url);
        c
    };
    cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    cmd.spawn().map_err(|e| anyhow!("cannot start the browser: {e}"))?;
    Ok(())
}

// ---------------------------------------------------------------- hacker news

struct HackerNews {
    ep: Endpoints,
}

pub fn shape_hn(raw: &Value) -> Result<Value> {
    let hits = raw["hits"].as_array().ok_or_else(|| anyhow!("unexpected answer"))?;
    let stories: Vec<Value> = hits
        .iter()
        .filter_map(|h| {
            let title = h["title"].as_str()?;
            let id = h["objectID"].as_str()?;
            let url = h["url"].as_str().map(String::from).unwrap_or_else(|| format!("https://news.ycombinator.com/item?id={id}"));
            Some(json!({
                "id": id, "title": title, "domain": host_of(&url), "url": url,
                "score": h["points"].as_i64().unwrap_or(0), "by": h["author"].as_str().unwrap_or(""),
                "comments": h["num_comments"].as_i64().unwrap_or(0),
                "t": h["created_at_i"].as_i64().map(|s| s * 1000),
            }))
        })
        .take(30)
        .collect();
    if stories.is_empty() {
        bail!("no stories");
    }
    Ok(json!({ "stories": stories }))
}

impl Provider for HackerNews {
    fn name(&self) -> &'static str {
        "hackernews"
    }
    fn interval(&self, _: Option<&str>) -> Duration {
        Duration::from_secs(15 * 60)
    }
    fn sample(&self, ctx: &ProviderCtx, _: Option<&str>) -> Result<Value> {
        let url = format!("{}/api/v1/search?tags=front_page&hitsPerPage=30", self.ep.algolia);
        shape_hn(&ctx.http.get_json(&url, &[])?)
    }
}

// ---------------------------------------------------------------- guba

struct Guba {
    ep: Endpoints,
}

pub fn shape_guba(raw: &Value, code: &str, count: usize) -> Result<Value> {
    let list = raw["re"].as_array().ok_or_else(|| anyhow!("unexpected answer (rate limited?)"))?;
    let s = |v: &Value| match v {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        o => o.to_string(),
    };
    let posts: Vec<Value> = list
        .iter()
        .filter(|a| a["post_top_status"].as_i64().unwrap_or(0) == 0) // not pinned
        .filter(|a| a["post_title"].as_str().is_some_and(|t| !t.is_empty()))
        .take(count)
        .map(|a| {
            json!({ "id": s(&a["post_id"]), "title": s(&a["post_title"]), "author": s(&a["user_nickname"]),
                    "time": s(&a["post_publish_time"]), "reads": a["post_click_count"].as_i64().unwrap_or(0),
                    "comments": a["post_comment_count"].as_i64().unwrap_or(0) })
        })
        .collect();
    Ok(json!({ "code": code, "posts": posts }))
}

/// The JSON object after `article_list=` in an East Money list page.
pub fn embedded_list(html: &str) -> Option<Value> {
    let at = html.find("article_list=")? + "article_list=".len();
    serde_json::Deserializer::from_str(&html[at..]).into_iter::<Value>().next()?.ok()
}

impl Provider for Guba {
    fn name(&self) -> &'static str {
        "guba"
    }
    fn interval(&self, _: Option<&str>) -> Duration {
        Duration::from_secs(120)
    }
    fn sample(&self, ctx: &ProviderCtx, param: Option<&str>) -> Result<Value> {
        let mut it = param.ok_or_else(|| anyhow!("no stock code"))?.split('|');
        let code = it.next().unwrap_or("").trim();
        if code.len() != 6 || !code.bytes().all(|b| b.is_ascii_digit()) {
            bail!("the stock code must have six digits");
        }
        let count = it.next().and_then(|c| c.trim().parse::<usize>().ok()).unwrap_or(10).clamp(1, 15);
        // the list page embeds `article_list={"re":[...]}` and is rarely rate limited; the JSON API
        // ("system busy" answers with an empty list) is the fallback
        let page = format!("{}list,{code},f.html", self.ep.guba_page);
        let from_page = ctx
            .http
            .get_text(&page, &[("User-Agent", BROWSER_UA)])
            .ok()
            .and_then(|html| embedded_list(&html))
            .and_then(|raw| shape_guba(&raw, code, count).ok())
            .filter(|d| !d["posts"].as_array().is_some_and(Vec::is_empty));
        if let Some(d) = from_page {
            return Ok(d);
        }
        let url = format!("{}?code={}&type=0&ps={}", self.ep.guba, url_encode(code), count + 5);
        let d = shape_guba(&ctx.http.get_json(&url, UA)?, code, count)?;
        if d["posts"].as_array().is_some_and(Vec::is_empty) {
            bail!("the forum answered with no posts (rate limited?)");
        }
        Ok(d)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::providers::web_public::testutil::{ctx, serve};

    const RSS: &str = r#"<?xml version="1.0"?><rss version="2.0"><channel><title>Daily &amp; News</title>
      <item><title><![CDATA[First <b>story</b>]]></title><link>https://example.com/1</link>
        <pubDate>Thu, 17 Dec 2026 10:00:00 GMT</pubDate></item>
      <item><title>Second &#8211; &quot;quoted&quot;</title><link>https://example.com/2</link>
        <pubDate>Thu, 17 Dec 2026 12:00:00 GMT</pubDate></item>
      <item><title>No date</title><link>https://example.com/3</link></item></channel></rss>"#;
    const ATOM: &str = r#"<feed xmlns="http://www.w3.org/2005/Atom"><title>Atom blog</title>
      <entry><title>Hello</title><link rel="self" href="https://x/self"/><link rel="alternate" href="https://x/a?b=1&amp;c=2"/>
        <updated>2026-12-17T11:00:00+00:00</updated></entry></feed>"#;

    #[test]
    fn rss_and_atom_parse() {
        let (t, items) = parse_feed(RSS).unwrap();
        assert_eq!((t.as_str(), items.len()), ("Daily & News", 3));
        assert_eq!(items[0].title, "First story");
        assert_eq!(items[1].title, "Second \u{2013} \"quoted\"");
        assert_eq!(items[1].t, Some(1_797_508_800_000));
        assert_eq!(items[2].t, None);
        let (t, items) = parse_feed(ATOM).unwrap();
        assert_eq!((t.as_str(), items[0].link.as_str()), ("Atom blog", "https://x/a?b=1&c=2"));
        assert!(items[0].t.is_some());
        assert!(parse_feed("<html><body>nope</body></html>").is_err());
        assert_eq!(unescape("a &amp b &#x41; &unknown; &"), "a &amp b A &unknown; &");
    }

    #[test]
    fn feeds_merge_sort_and_report_errors() {
        let base = serve(|p, _| match p {
            "/a.xml" => (200, "text/xml", RSS.as_bytes().to_vec()),
            "/b.xml" => (200, "text/xml", ATOM.as_bytes().to_vec()),
            _ => (500, "text/plain", b"boom".to_vec()),
        });
        let dir = tempfile::tempdir().unwrap();
        let p = Feeds { http: SafeHttp::new(Duration::from_secs(5)) };
        let spec = format!("Alpha={base}/a.xml {base}/b.xml, {base}/bad.xml");
        let d = p.sample(&ctx(dir.path()), Some(&spec)).unwrap();
        let items = d["items"].as_array().unwrap();
        assert_eq!(items.len(), 4);
        assert_eq!(items[0]["title"], "Second \u{2013} \"quoted\"");
        assert_eq!(items[0]["source"], "Alpha");
        assert_eq!(items[3]["title"], "No date");
        assert_eq!(d["feeds"][1]["name"], "Atom blog");
        assert_eq!(d["feeds"][2]["ok"], false);
        assert!(LINKS.lock().unwrap().contains(&"https://example.com/2".to_string()));
        assert!(p.sample(&ctx(dir.path()), Some(&format!("{base}/bad.xml"))).is_err());
        assert!(p.sample(&ctx(dir.path()), Some("file:///etc/passwd")).is_err());
    }

    #[test]
    fn open_action_is_guarded() {
        let dir = tempfile::tempdir().unwrap();
        let c = ctx(dir.path());
        let mk = |open: bool| Widget { options: json!({ "open": open }).as_object().unwrap().clone(), ..Widget::default() };
        assert!(Open.handle(&c, &mk(false), "feeds.open", &json!({"link": "https://example.com/1"})).is_err());
        let e = Open.handle(&c, &mk(true), "feeds.open", &json!({"link": "https://evil.example/not-in-feed"})).unwrap_err();
        assert!(e.to_string().contains("unknown link"));
        assert!(Open.handle(&c, &mk(true), "feeds.open", &json!({})).is_err());
    }

    #[test]
    fn hackernews_and_guba_shapes() {
        let raw = json!({"hits": [
            {"objectID": "1", "title": "A", "url": "https://www.example.org/x", "points": 10, "author": "bob", "num_comments": 3, "created_at_i": 100},
            {"objectID": "2", "title": "Ask HN", "url": null, "points": 5},
            {"objectID": "3", "title": null}]});
        let d = shape_hn(&raw).unwrap();
        let s = d["stories"].as_array().unwrap();
        assert_eq!(s.len(), 2);
        assert_eq!((s[0]["domain"].as_str(), s[0]["t"].as_i64()), (Some("example.org"), Some(100_000)));
        assert_eq!(s[1]["url"], "https://news.ycombinator.com/item?id=2");
        assert!(shape_hn(&json!({"hits": []})).is_err());

        let g = json!({"re": [
            {"post_id": 1, "post_title": "pinned", "post_top_status": 1},
            {"post_id": 2, "post_title": "hello", "user_nickname": "u", "post_publish_time": "2026-01-01 10:00:00", "post_click_count": 9, "post_comment_count": 2},
            {"post_id": "3", "post_title": "more"}]});
        let d = shape_guba(&g, "002317", 10).unwrap();
        assert_eq!(d["posts"].as_array().unwrap().len(), 2);
        assert_eq!((d["posts"][0]["id"].as_str(), d["posts"][0]["reads"].as_i64()), (Some("2"), Some(9)));
        assert_eq!(shape_guba(&g, "002317", 1).unwrap()["posts"].as_array().unwrap().len(), 1);
        assert!(shape_guba(&json!({"x": 1}), "002317", 1).is_err());
    }

    #[test]
    fn guba_prefers_the_page_and_falls_back_to_the_api() {
        let html = r#"<html><script>var x=1;article_list={"re":[{"post_id":5,"post_title":"from page"}],"count":1};var y=2;</script>"#;
        let base = serve(move |p, _| {
            if p.starts_with("/page/list,002317,f.html") {
                (200, "text/html", html.as_bytes().to_vec())
            } else if p.starts_with("/page/list,000001") {
                (200, "text/html", b"<html>captcha</html>".to_vec())
            } else if p.contains("code=000001") {
                (200, "application/json", json!({"re": [{"post_id": 6, "post_title": "from api"}]}).to_string().into_bytes())
            } else {
                (200, "application/json", json!({"re": [], "me": "busy"}).to_string().into_bytes())
            }
        });
        let ep = Endpoints { guba: format!("{base}/api"), guba_page: format!("{base}/page/"), ..Endpoints::default() };
        let dir = tempfile::tempdir().unwrap();
        let c = ctx(dir.path());
        assert_eq!(Guba { ep: ep.clone() }.sample(&c, Some("002317|5")).unwrap()["posts"][0]["title"], "from page");
        assert_eq!(Guba { ep: ep.clone() }.sample(&c, Some("000001|5")).unwrap()["posts"][0]["title"], "from api");
        assert!(Guba { ep }.sample(&c, Some("000002|5")).is_err(), "busy and empty is an error, not an empty list");
        assert_eq!(embedded_list("nothing"), None);
    }

    #[test]
    fn guba_and_hn_providers_use_the_endpoints() {
        let base = serve(|p, _| {
            if p.starts_with("/hn") {
                (200, "application/json", json!({"hits": [{"objectID": "9", "title": "T"}]}).to_string().into_bytes())
            } else {
                assert!(p.contains("code=002317") && p.contains("ps=8"), "{p}");
                (200, "application/json", json!({"re": [{"post_id": 1, "post_title": "x"}]}).to_string().into_bytes())
            }
        });
        let ep = Endpoints { algolia: format!("{base}/hn"), guba: format!("{base}/guba"), guba_page: format!("{base}/nopage/"), ..Endpoints::default() };
        let dir = tempfile::tempdir().unwrap();
        let c = ctx(dir.path());
        assert_eq!(HackerNews { ep: ep.clone() }.sample(&c, None).unwrap()["stories"][0]["id"], "9");
        assert_eq!(Guba { ep: ep.clone() }.sample(&c, Some("002317|3")).unwrap()["posts"][0]["title"], "x");
        assert!(Guba { ep }.sample(&c, Some("12|3")).is_err());
    }
}
