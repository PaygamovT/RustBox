//! Templates (page presets) and the widget catalogue.

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

use crate::config::{Page, Widget};

/// A widget inside a template (no id; ids are assigned on use).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TemplateWidget {
    #[serde(rename = "type")]
    pub kind: String,
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
    pub options: Map<String, Value>,
}

impl Default for TemplateWidget {
    fn default() -> Self {
        TemplateWidget {
            kind: String::new(),
            x: 0,
            y: 0,
            w: 1,
            h: 1,
            options: Map::new(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Template {
    pub id: String,
    pub title: String,
    pub icon: String,
    pub desc: String,
    pub widgets: Vec<TemplateWidget>,
}

impl Template {
    /// Instantiate as a page; widgets get ids `w1`, `w2`, ...
    pub fn to_page(&self, page_id: &str) -> Page {
        Page {
            id: page_id.into(),
            title: self.title.clone(),
            widgets: self
                .widgets
                .iter()
                .enumerate()
                .map(|(i, t)| Widget {
                    id: format!("w{}", i + 1),
                    kind: t.kind.clone(),
                    x: t.x,
                    y: t.y,
                    w: t.w,
                    h: t.h,
                    options: t.options.clone(),
                })
                .collect(),
        }
    }
}

/// One configurable option of a widget type.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct OptionDef {
    pub key: String,
    /// `enum`, `bool`, `number`, `string` or `multi` (list of enum values).
    pub kind: String,
    /// Allowed values for `enum` / `multi`.
    pub values: Vec<String>,
    pub default: Value,
}

/// A catalogue entry: widget type, default size and options.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WidgetDef {
    #[serde(rename = "type")]
    pub kind: String,
    pub name: String,
    pub w: u32,
    pub h: u32,
    pub options: Vec<OptionDef>,
}

fn tw(kind: &str, x: u32, y: u32, w: u32, h: u32, options: Value) -> TemplateWidget {
    TemplateWidget {
        kind: kind.into(),
        x,
        y,
        w,
        h,
        options: options.as_object().cloned().unwrap_or_default(),
    }
}

fn tpl(id: &str, title: &str, icon: &str, desc: &str, widgets: Vec<TemplateWidget>) -> Template {
    Template {
        id: id.into(),
        title: title.into(),
        icon: icon.into(),
        desc: desc.into(),
        widgets,
    }
}

/// Built-in page templates: Home, System, Network, Minimal.
/// The first entry (Home) is also the default config's page.
pub fn builtin_templates() -> Vec<Template> {
    vec![
        tpl(
            "home",
            "Home",
            "\u{1F3E0}",
            "Clock, key stats and a live chart",
            vec![
                tw("clock", 0, 0, 3, 2, json!({})),
                tw("stat", 3, 0, 3, 2, json!({"metric": "cpu"})),
                tw("stat", 6, 0, 3, 2, json!({"metric": "ram"})),
                tw("ping", 9, 0, 3, 2, json!({})),
                tw("chart", 0, 2, 8, 4, json!({"metrics": ["cpu", "ram"]})),
                tw("meters", 8, 2, 4, 2, json!({})),
                tw("net", 8, 4, 4, 2, json!({})),
            ],
        ),
        tpl(
            "system",
            "System",
            "\u{1F4CA}",
            "CPU, memory and disk at a glance",
            vec![
                tw("gauge", 0, 0, 4, 3, json!({"metric": "cpu"})),
                tw("gauge", 4, 0, 4, 3, json!({"metric": "ram"})),
                tw("gauge", 8, 0, 4, 3, json!({"metric": "disk"})),
                tw("chart", 0, 3, 8, 3, json!({"metrics": ["cpu", "ram"]})),
                tw("meters", 8, 3, 4, 3, json!({})),
            ],
        ),
        tpl(
            "network",
            "Network",
            "\u{1F310}",
            "Throughput and latency",
            vec![
                tw("net", 0, 0, 6, 2, json!({})),
                tw("ping", 6, 0, 6, 2, json!({})),
                tw(
                    "chart",
                    0,
                    2,
                    12,
                    4,
                    json!({"metrics": ["net_down", "net_up"]}),
                ),
            ],
        ),
        tpl(
            "minimal",
            "Minimal",
            "\u{2B1C}",
            "Clock and CPU only",
            vec![
                tw("clock", 0, 0, 6, 6, json!({})),
                tw("gauge", 6, 0, 6, 6, json!({"metric": "cpu"})),
            ],
        ),
    ]
}

fn opt(key: &str, kind: &str, values: &[&str], default: Value) -> OptionDef {
    OptionDef {
        key: key.into(),
        kind: kind.into(),
        values: values.iter().map(|s| s.to_string()).collect(),
        default,
    }
}

const METRICS: [&str; 6] = ["cpu", "ram", "disk", "net_down", "net_up", "ping"];

fn def(kind: &str, name: &str, w: u32, h: u32, options: Vec<OptionDef>) -> WidgetDef {
    WidgetDef {
        kind: kind.into(),
        name: name.into(),
        w,
        h,
        options,
    }
}

/// Catalogue of the MVP widget types.
pub fn builtin_widget_defs() -> Vec<WidgetDef> {
    vec![
        def(
            "clock",
            "Clock",
            3,
            2,
            vec![
                opt("show_date", "bool", &[], json!(true)),
                opt("show_seconds", "bool", &[], json!(false)),
                opt("hour24", "bool", &[], json!(true)),
            ],
        ),
        def(
            "stat",
            "Stat tile",
            3,
            2,
            vec![opt("metric", "enum", &METRICS, json!("cpu"))],
        ),
        def(
            "gauge",
            "Gauge",
            3,
            3,
            vec![opt("metric", "enum", &METRICS, json!("cpu"))],
        ),
        def(
            "chart",
            "Line chart",
            6,
            3,
            vec![opt("metrics", "multi", &METRICS, json!(["cpu"]))],
        ),
        def("meters", "Meters", 4, 2, vec![]),
        def("net", "Network", 4, 2, vec![]),
        def("ping", "Ping", 3, 2, vec![]),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Config, KNOWN_WIDGET_TYPES};

    #[test]
    fn templates_present_and_valid() {
        let t = builtin_templates();
        let ids: Vec<_> = t.iter().map(|t| t.id.as_str()).collect();
        for want in ["home", "system", "network", "minimal"] {
            assert!(ids.contains(&want), "missing {want}");
        }
        for tpl in &t {
            let c = Config {
                pages: vec![tpl.to_page(&tpl.id)],
                ..Config::default()
            };
            assert!(c.validate().is_ok(), "{}: {:?}", tpl.id, c.validate());
        }
    }

    #[test]
    fn template_round_trip() {
        for t in builtin_templates() {
            let j = serde_json::to_string(&t).unwrap();
            assert_eq!(serde_json::from_str::<Template>(&j).unwrap(), t);
        }
        let v = serde_json::to_value(&builtin_templates()[0]).unwrap();
        assert_eq!(v["widgets"][0]["type"], "clock");
        assert!(v["widgets"][0].get("id").is_none());
    }

    #[test]
    fn widget_defs_cover_known_types_and_round_trip() {
        let defs = builtin_widget_defs();
        for k in KNOWN_WIDGET_TYPES {
            assert!(defs.iter().any(|d| d.kind == k), "no def for {k}");
        }
        for d in &defs {
            let j = serde_json::to_string(d).unwrap();
            assert_eq!(&serde_json::from_str::<WidgetDef>(&j).unwrap(), d);
        }
        let stat = defs.iter().find(|d| d.kind == "stat").unwrap();
        let v = serde_json::to_value(stat).unwrap();
        assert_eq!(v["options"][0]["kind"], "enum");
        assert_eq!(v["options"][0]["default"], "cpu");
    }

    #[test]
    fn default_widget_sizes_fit_default_grid() {
        for d in builtin_widget_defs() {
            assert!(d.w >= 1 && d.w <= 12 && d.h >= 1 && d.h <= 6);
        }
    }
}
