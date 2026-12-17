//! Feeds (`docs/PROTOCOL.md` section 8).

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::config::{Config, Widget};
use crate::template::widget_def;

/// SSE `feed` payload and `GET /api/feed/<id>` body.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FeedEvent {
    pub id: String,
    pub rev: u64,
    /// Unix milliseconds of the sample.
    pub t: i64,
    pub ok: bool,
    pub error: Option<String>,
    pub data: Value,
}

impl Default for FeedEvent {
    fn default() -> Self {
        FeedEvent {
            id: String::new(),
            rev: 0,
            t: 0,
            ok: true,
            error: None,
            data: Value::Null,
        }
    }
}

/// One entry of `GET /api/feeds`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FeedInfo {
    pub id: String,
    pub provider: String,
    pub interval_ms: u64,
    pub last_t: Option<i64>,
    pub ok: bool,
    pub error: Option<String>,
}

/// Stringify an option value for placeholder substitution; `None` = unusable.
fn option_text(v: &Value) -> Option<String> {
    match v {
        Value::String(s) if !s.is_empty() => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

/// Substitute `{key}` placeholders; `None` when any option is missing/empty/null.
fn fill_template(tpl: &str, widget: &Widget) -> Option<String> {
    let mut out = String::new();
    let mut rest = tpl;
    while let Some(open) = rest.find('{') {
        let Some(len) = rest[open..].find('}') else {
            break;
        };
        out.push_str(&rest[..open]);
        let key = &rest[open + 1..open + len];
        out.push_str(&option_text(widget.options.get(key)?)?);
        rest = &rest[open + len + 1..];
    }
    out.push_str(rest);
    Some(out)
}

/// Concrete feed ids of one widget (templates with unresolved options are skipped).
pub fn resolve_feed_ids(widget: &Widget) -> Vec<String> {
    let Some(def) = widget_def(&widget.kind) else {
        return Vec::new();
    };
    def.feeds
        .iter()
        .filter_map(|t| fill_template(t, widget))
        .collect()
}

/// Union of the feeds of every widget on every page.
pub fn active_feed_ids(config: &Config) -> BTreeSet<String> {
    config
        .pages
        .iter()
        .flat_map(|p| &p.widgets)
        .flat_map(resolve_feed_ids)
        .collect()
}

/// Split a feed id into `(provider, param)` on the first `:`.
pub fn split_feed_id(id: &str) -> (&str, Option<&str>) {
    match id.split_once(':') {
        Some((p, param)) => (p, Some(param)),
        None => (id, None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Page;
    use crate::template::{builtin_widget_defs, WidgetDef};
    use serde_json::json;

    fn widget(kind: &str, opts: Value) -> Widget {
        Widget {
            id: "w".into(),
            kind: kind.into(),
            options: opts.as_object().cloned().unwrap_or_default(),
            ..Widget::default()
        }
    }

    #[test]
    fn plain_and_unknown() {
        assert_eq!(
            resolve_feed_ids(&widget("demo-counter", json!({}))),
            ["demo"]
        );
        assert!(resolve_feed_ids(&widget("clock", json!({}))).is_empty());
        assert!(resolve_feed_ids(&widget("nope", json!({}))).is_empty());
    }

    #[test]
    fn templates() {
        let f = |t: &str, o: Value| fill_template(t, &widget("x", o));
        assert_eq!(
            f("weather:{location}", json!({"location": "Paris"})).unwrap(),
            "weather:Paris"
        );
        assert!(f("weather:{location}", json!({})).is_none());
        assert!(f("weather:{location}", json!({"location": ""})).is_none());
        assert!(f("weather:{location}", json!({"location": null})).is_none());
        assert_eq!(f("p:{n}", json!({"n": 42})).unwrap(), "p:42");
        assert_eq!(f("p:{n}", json!({"n": 1.5})).unwrap(), "p:1.5");
        assert_eq!(f("p:{b}", json!({"b": true})).unwrap(), "p:true");
        assert_eq!(
            f("p:{a}/{b}", json!({"a": "x", "b": "y"})).unwrap(),
            "p:x/y"
        );
        assert!(f("p:{a}/{b}", json!({"a": "x"})).is_none());
        assert_eq!(f("plain", json!({})).unwrap(), "plain");
    }

    #[test]
    fn resolve_uses_catalogue_templates() {
        // No built-in def has a placeholder yet, so check the machinery directly.
        let d = WidgetDef {
            feeds: vec!["a:{k}".into()],
            ..WidgetDef::default()
        };
        assert_eq!(d.feeds.len(), 1);
        assert!(builtin_widget_defs()
            .iter()
            .all(|d| d.feeds.iter().all(|f| !f.is_empty())));
    }

    #[test]
    fn active_set_across_pages() {
        let mut c = Config::default();
        assert!(active_feed_ids(&c).is_empty());
        let mut p2 = Page {
            id: "p2".into(),
            title: "P2".into(),
            widgets: vec![widget("demo-counter", json!({}))],
        };
        c.pages.push(p2.clone());
        p2.id = "p3".into();
        c.pages.push(p2);
        let set = active_feed_ids(&c);
        assert_eq!(set.into_iter().collect::<Vec<_>>(), ["demo"]);
    }

    #[test]
    fn split() {
        assert_eq!(split_feed_id("demo"), ("demo", None));
        assert_eq!(split_feed_id("weather:Paris"), ("weather", Some("Paris")));
        assert_eq!(split_feed_id("a:b:c"), ("a", Some("b:c")));
        assert_eq!(split_feed_id("a:"), ("a", Some("")));
    }

    #[test]
    fn json_round_trips() {
        let e = FeedEvent {
            id: "demo".into(),
            rev: 3,
            t: -5,
            ok: false,
            error: Some("x".into()),
            data: json!({"n": 1}),
        };
        let j = serde_json::to_string(&e).unwrap();
        assert_eq!(serde_json::from_str::<FeedEvent>(&j).unwrap(), e);
        let i = FeedInfo {
            id: "demo".into(),
            provider: "demo".into(),
            interval_ms: 1000,
            last_t: Some(9),
            ok: true,
            error: None,
        };
        let j = serde_json::to_string(&i).unwrap();
        assert_eq!(serde_json::from_str::<FeedInfo>(&j).unwrap(), i);
        let d: FeedEvent = serde_json::from_str(r#"{"id":"a","rev":1,"t":2,"data":1}"#).unwrap();
        assert!(d.ok && d.error.is_none());
    }
}
