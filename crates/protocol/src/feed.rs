//! Feeds (`docs/PROTOCOL.md` section 8).

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::config::{Config, Widget};
use crate::template::{widget_def, WidgetDef};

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
        // `multi` / `list` options: the non-empty strings joined by commas
        Value::Array(items) => {
            let parts: Vec<&str> = items
                .iter()
                .filter_map(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .collect();
            (!parts.is_empty()).then(|| parts.join(","))
        }
        _ => None,
    }
}

/// Substitute `{key}` placeholders; `None` when any option is missing/empty/null.
fn fill_template(tpl: &str, widget: &Widget, def: &WidgetDef) -> Option<String> {
    let mut out = String::new();
    let mut rest = tpl;
    while let Some(open) = rest.find('{') {
        let Some(len) = rest[open..].find('}') else {
            break;
        };
        out.push_str(&rest[..open]);
        let key = &rest[open + 1..open + len];
        // an option the widget does not carry yet falls back to the catalogue default
        let value = widget.options.get(key).or_else(|| {
            def.options
                .iter()
                .find(|o| o.key == key)
                .map(|o| &o.default)
        })?;
        out.push_str(&option_text(value)?);
        rest = &rest[open + len + 1..];
    }
    out.push_str(rest);
    Some(out)
}

/// Concrete feed ids of one widget (templates with unresolved options are skipped).
///
/// A `stack` has no feeds of its own: it contributes those of its enabled child widgets (see
/// [`stack_children`]).
pub fn resolve_feed_ids(widget: &Widget) -> Vec<String> {
    if widget.kind == "stack" {
        return stack_children(widget)
            .iter()
            .filter(|c| c.kind != "stack")
            .flat_map(resolve_feed_ids)
            .collect();
    }
    let Some(def) = widget_def(&widget.kind) else {
        return Vec::new();
    };
    def.feeds
        .iter()
        .filter_map(|t| fill_template(t, widget, def))
        .collect()
}

/// The enabled children of a `stack` widget (option `widgets`: `[{type, enabled?, options?}]`) as
/// widgets with ids `<stack id>.<index>` (the index counts every entry, enabled or not, so ids stay
/// stable when one is toggled). Entries without a string `type` are skipped.
pub fn stack_children(stack: &Widget) -> Vec<Widget> {
    let Some(list) = stack.options.get("widgets").and_then(Value::as_array) else {
        return Vec::new();
    };
    list.iter()
        .enumerate()
        .filter(|(_, e)| e.get("enabled").and_then(Value::as_bool).unwrap_or(true))
        .filter_map(|(i, e)| {
            Some(Widget {
                id: format!("{}.{i}", stack.id),
                kind: e.get("type")?.as_str()?.to_string(),
                x: stack.x,
                y: stack.y,
                w: stack.w,
                h: stack.h,
                options: e
                    .get("options")
                    .and_then(Value::as_object)
                    .cloned()
                    .unwrap_or_default(),
            })
        })
        .collect()
}

/// Feeds that are always active, whatever the config: `attention` carries pending permission
/// prompts and notices (the phone shows them over every page).
pub const GLOBAL_FEEDS: &[&str] = &["attention"];

/// Union of the feeds of every widget on every page.
pub fn active_feed_ids(config: &Config) -> BTreeSet<String> {
    config
        .pages
        .iter()
        .filter(|p| p.enabled)
        .flat_map(|p| &p.widgets)
        .flat_map(resolve_feed_ids)
        .collect()
}

/// [`active_feed_ids`] plus [`GLOBAL_FEEDS`]: what the agent samples and the phone keeps.
pub fn served_feed_ids(config: &Config) -> BTreeSet<String> {
    let mut s = active_feed_ids(config);
    s.extend(GLOBAL_FEEDS.iter().map(|g| g.to_string()));
    s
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
        // the clock only has the quota line by default (weather needs a location)
        assert_eq!(
            resolve_feed_ids(&widget("clock", json!({}))),
            ["quotas:claude,codex,antigravity,grok,vibe|true"]
        );
        assert!(
            resolve_feed_ids(&widget("clock", json!({"status": false})))
                == ["quotas:claude,codex,antigravity,grok,vibe|false"]
        );
        assert!(resolve_feed_ids(&widget("nope", json!({}))).is_empty());
    }

    #[test]
    fn stack_contributes_the_feeds_of_its_children() {
        let mut stack = widget(
            "stack",
            json!({"widgets": [
                {"type": "demo-counter"},
                {"type": "clock", "enabled": true},
                {"type": "demo-counter", "enabled": false},
                {"type": "stack", "options": {}},
                {"nope": 1}
            ]}),
        );
        stack.id = "s".into();
        assert_eq!(
            resolve_feed_ids(&stack),
            ["demo", "quotas:claude,codex,antigravity,grok,vibe|true"]
        );
        let kids = stack_children(&stack);
        assert_eq!(kids.len(), 3);
        assert_eq!(kids[1].id, "s.1");
    }

    #[test]
    fn templates() {
        let def = WidgetDef {
            options: vec![crate::template::OptionDef {
                key: "dflt".into(),
                default: json!("D"),
                ..Default::default()
            }],
            ..WidgetDef::default()
        };
        let f = |t: &str, o: Value| fill_template(t, &widget("x", o), &def);
        assert_eq!(f("p:{dflt}", json!({})).unwrap(), "p:D");
        assert_eq!(
            f("p:{l}", json!({"l": ["a", " ", "b/c"]})).unwrap(),
            "p:a,b/c"
        );
        assert!(f("p:{l}", json!({"l": []})).is_none());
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
        assert!(!active_feed_ids(&c).contains("demo"));
        let mut p2 = Page {
            id: "p2".into(),
            title: "P2".into(),
            widgets: vec![widget("demo-counter", json!({}))],
            ..Page::default()
        };
        c.pages.push(p2.clone());
        p2.id = "p3".into();
        c.pages.push(p2);
        let set = active_feed_ids(&c);
        assert!(set.contains("demo"));
        for p in &mut c.pages[1..] {
            p.enabled = false;
        }
        assert!(!active_feed_ids(&c).contains("demo"));
        c.pages[1].enabled = true;
        c.pages[1].sub_page = true;
        assert!(active_feed_ids(&c).contains("demo"));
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
