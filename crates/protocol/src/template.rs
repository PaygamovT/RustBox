//! Templates (page presets) and the widget catalogue.

use std::sync::OnceLock;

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
    /// Widget types of this template that are not in the catalogue of this build (yet). Filled
    /// when the template is loaded; such widgets are left out by [`Template::to_page`].
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub pending_types: Vec<String>,
}

impl Template {
    /// Fill `pending_types` from the catalogue (sorted, unique).
    pub fn mark_pending(&mut self) {
        let known = known_widget_types();
        let mut p: Vec<String> = self
            .widgets
            .iter()
            .map(|w| w.kind.clone())
            .filter(|k| !known.contains(&k.as_str()))
            .collect();
        p.sort();
        p.dedup();
        self.pending_types = p;
    }

    /// Check a template: non-empty id/title, widgets inside a `cols` x `rows` grid without
    /// overlap, known widgets with valid options. Widgets whose type is listed in
    /// `pending_types` (not in the catalogue yet) are tolerated; any other unknown type is an error.
    pub fn validate(&self, cols: u32, rows: u32) -> Result<(), Vec<String>> {
        let mut errs = Vec::new();
        if self.id.is_empty() || self.title.is_empty() {
            errs.push("template needs an id and a title".to_string());
        }
        if self.widgets.is_empty() {
            errs.push(format!("{}: no widgets", self.id));
        }
        for (i, w) in self.widgets.iter().enumerate() {
            let name = format!("{}: widget {} ({})", self.id, i + 1, w.kind);
            if w.w == 0 || w.h == 0 || w.x + w.w > cols || w.y + w.h > rows {
                errs.push(format!("{name}: outside the {cols}x{rows} grid"));
            }
            for o in &self.widgets[..i] {
                if w.x < o.x + o.w && o.x < w.x + w.w && w.y < o.y + o.h && o.y < w.y + w.h {
                    errs.push(format!("{name}: overlaps {}", o.kind));
                }
            }
            match widget_def(&w.kind) {
                Some(def) => {
                    if w.w < def.min_w || w.h < def.min_h {
                        errs.push(format!(
                            "{name}: smaller than the minimum {}x{}",
                            def.min_w, def.min_h
                        ));
                    }
                    for (k, v) in &w.options {
                        if let Some(od) = def.options.iter().find(|o| &o.key == k) {
                            if let Err(e) = crate::config::check_option(od, v) {
                                errs.push(format!("{name}: option '{k}': {e}"));
                            }
                        }
                    }
                }
                None if self.pending_types.contains(&w.kind) => {}
                None => errs.push(format!(
                    "{name}: unknown widget type (not in pending_types)"
                )),
            }
        }
        for p in &self.pending_types {
            if known_widget_types().contains(&p.as_str()) {
                errs.push(format!("{}: pending type '{p}' exists now", self.id));
            }
        }
        if errs.is_empty() {
            Ok(())
        } else {
            Err(errs)
        }
    }

    /// Instantiate as a page; widgets get ids `w1`, `w2`, ... Widgets of pending (not yet
    /// implemented) types are left out, so the page always passes `Config::validate`.
    pub fn to_page(&self, page_id: &str) -> Page {
        let known = known_widget_types();
        Page {
            id: page_id.into(),
            title: self.title.clone(),
            icon: self.icon.clone(),
            widgets: self
                .widgets
                .iter()
                .filter(|t| known.contains(&t.kind.as_str()))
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
            ..Page::default()
        }
    }
}

/// Kind of a widget option (wire: lowercase name).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OptionKind {
    Enum,
    Bool,
    Multi,
    Number,
    #[default]
    String,
    /// Multi-line text.
    Text,
    Color,
    /// Name of a secret (never the value).
    Secret,
    Url,
    /// Array of strings.
    List,
    /// `HH:MM`.
    Time,
    /// A page id.
    Page,
    /// A city name, coordinates or a chosen place (see [`crate::place`]).
    Place,
    /// Array of page ids (`pagebuttons`).
    Pages,
    /// Array of `{ type, enabled, options }` objects (`stack`).
    #[serde(rename = "stack-widgets")]
    StackWidgets,
    /// Any kind this build does not know; never fails parsing.
    #[serde(other)]
    Unknown,
}

/// Show an option only when another option matches: it equals `eq`, or (when `includes_any` is not
/// empty) it is one of those strings / a list that contains at least one of them.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct OptionWhen {
    pub key: String,
    pub eq: Value,
    /// `includesAny` rule: matches when the other option (a string or a list of strings)
    /// shares at least one entry with this list. Takes precedence over `eq`.
    #[serde(alias = "includesAny", skip_serializing_if = "Vec::is_empty")]
    pub includes_any: Vec<String>,
}

impl OptionWhen {
    /// Does the current value of the controlling option satisfy the rule?
    pub fn matches(&self, cur: &Value) -> bool {
        if self.includes_any.is_empty() {
            return *cur == self.eq;
        }
        let hit = |v: &Value| {
            v.as_str()
                .is_some_and(|s| self.includes_any.iter().any(|x| x == s))
        };
        match cur {
            Value::Array(l) => l.iter().any(hit),
            other => hit(other),
        }
    }

    /// Visibility of an option inside `def` given the widget's `options` (defaults fill gaps).
    pub fn visible(&self, def: &WidgetDef, options: &Map<String, Value>) -> bool {
        let cur = options
            .get(&self.key)
            .or_else(|| {
                def.options
                    .iter()
                    .find(|o| o.key == self.key)
                    .map(|o| &o.default)
            })
            .cloned()
            .unwrap_or(Value::Null);
        self.matches(&cur)
    }
}

/// One configurable option of a widget type.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct OptionDef {
    pub key: String,
    pub label: Option<String>,
    pub kind: OptionKind,
    /// Allowed values for `enum` / `multi`.
    pub values: Vec<String>,
    pub default: Value,
    pub help: Option<String>,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub step: Option<f64>,
    pub when: Option<OptionWhen>,
}

fn one() -> u32 {
    1
}

/// A catalogue entry: widget type, default size, options, feeds and actions.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WidgetDef {
    #[serde(rename = "type")]
    pub kind: String,
    pub name: String,
    pub category: String,
    pub icon: String,
    pub desc: String,
    pub w: u32,
    pub h: u32,
    #[serde(default = "one")]
    pub min_w: u32,
    #[serde(default = "one")]
    pub min_h: u32,
    pub options: Vec<OptionDef>,
    /// Feed id templates, e.g. `weather:{location}`.
    pub feeds: Vec<String>,
    /// Actions the widget may invoke.
    pub actions: Vec<String>,
    /// Hidden from the editor palette unless `?dev=1`.
    pub hidden: bool,
}

impl Default for WidgetDef {
    fn default() -> Self {
        WidgetDef {
            kind: String::new(),
            name: String::new(),
            category: String::new(),
            icon: String::new(),
            desc: String::new(),
            w: 0,
            h: 0,
            min_w: 1,
            min_h: 1,
            options: Vec::new(),
            feeds: Vec::new(),
            actions: Vec::new(),
            hidden: false,
        }
    }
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
        pending_types: Vec::new(),
    }
}

mod generated_templates {
    include!(concat!(env!("OUT_DIR"), "/template_files.rs"));
}

/// Template groups loaded from `templates/*.json` as `(file name, templates)`, `pending_types`
/// filled. Panics (so tests fail loudly) when a file is malformed.
pub fn template_groups() -> Vec<(&'static str, Vec<Template>)> {
    generated_templates::TEMPLATE_FILES
        .iter()
        .map(|(name, text)| {
            let mut list: Vec<Template> =
                serde_json::from_str(text).unwrap_or_else(|e| panic!("templates/{name}.json: {e}"));
            list.iter_mut().for_each(Template::mark_pending);
            (*name, list)
        })
        .collect()
}

/// Built-in page templates: the four core ones (Home, System, Network, Minimal) followed by every
/// group file in `templates/` (an id defined twice keeps the first). The first entry (Home) is
/// also the default config's page.
pub fn builtin_templates() -> Vec<Template> {
    let mut all = core_templates();
    for (_, list) in template_groups() {
        for t in list {
            if !all.iter().any(|x| x.id == t.id) {
                all.push(t);
            }
        }
    }
    all
}

fn core_templates() -> Vec<Template> {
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

fn opt(key: &str, kind: OptionKind, values: &[&str], default: Value) -> OptionDef {
    OptionDef {
        key: key.into(),
        kind,
        values: values.iter().map(|s| s.to_string()).collect(),
        default,
        ..OptionDef::default()
    }
}

/// An option with a name for people.
fn named(label: &str, o: OptionDef) -> OptionDef {
    OptionDef {
        label: Some(label.into()),
        ..o
    }
}

fn def(
    kind: &str,
    name: &str,
    category: &str,
    (w, h): (u32, u32),
    options: Vec<OptionDef>,
) -> WidgetDef {
    WidgetDef {
        kind: kind.into(),
        name: name.into(),
        category: category.into(),
        w,
        h,
        options,
        ..WidgetDef::default()
    }
}

mod generated {
    include!(concat!(env!("OUT_DIR"), "/catalogue_files.rs"));
}

/// Widget groups loaded from `catalogue/*.json` as `(file name, definitions)`.
/// Panics (so tests fail loudly) when a file is malformed.
pub fn catalogue_groups() -> Vec<(&'static str, Vec<WidgetDef>)> {
    generated::CATALOGUE_FILES
        .iter()
        .map(|(name, text)| {
            let defs: Vec<WidgetDef> =
                serde_json::from_str(text).unwrap_or_else(|e| panic!("catalogue/{name}.json: {e}"));
            (*name, defs)
        })
        .collect()
}

/// The widget catalogue (single source of truth for valid widget types): the core definitions
/// below plus every group file in `catalogue/`. A type defined twice keeps the first definition.
pub fn builtin_widget_defs() -> Vec<WidgetDef> {
    let mut all = core_widget_defs();
    for (_, defs) in catalogue_groups() {
        for d in defs {
            if !all.iter().any(|x| x.kind == d.kind) {
                all.push(d);
            }
        }
    }
    all
}

/// Every valid widget type name.
pub fn known_widget_types() -> Vec<&'static str> {
    static TYPES: OnceLock<Vec<&'static str>> = OnceLock::new();
    TYPES
        .get_or_init(|| {
            crate::template::builtin_widget_defs()
                .into_iter()
                .map(|d| &*Box::leak(d.kind.into_boxed_str()))
                .collect()
        })
        .clone()
}

const CLOCK_PROVIDERS: [&str; 13] = [
    "claude",
    "codex",
    "antigravity",
    "grok",
    "ollama",
    "opencode",
    "opencodego",
    "zai",
    "minimax",
    "commandcode",
    "vibe",
    "kiro",
    "kimi",
];

fn core_widget_defs() -> Vec<WidgetDef> {
    use OptionKind::{Bool, Enum, Multi};
    vec![
        WidgetDef {
            desc: "Big clock and date; optional status line and current weather.".into(),
            // second feed: provider quota line (group ai-code); `|false` makes it a no-op on the agent
            feeds: vec![
                "weather:{location}".into(),
                "quotas:{providers}|{status}".into(),
            ],
            ..def(
                "clock",
                "Clock",
                "Time",
                (3, 2),
                // (`show_date` of old configs still hides the date)
                vec![
                    named("Show the date", opt("date", Bool, &[], json!(true))),
                    named("Show seconds", opt("show_seconds", Bool, &[], json!(false))),
                    named("24-hour clock", opt("hour24", Bool, &[], json!(true))),
                    named("Blinking colon", opt("blinkColon", Bool, &[], json!(true))),
                    named(
                        "Align",
                        opt("align", Enum, &["start", "center"], json!("center")),
                    ),
                    named(
                        "Status line (CPU, RAM, AI limits)",
                        opt("status", Bool, &[], json!(true)),
                    ),
                    OptionDef {
                        when: Some(OptionWhen {
                            key: "status".into(),
                            eq: json!(true),
                            ..OptionWhen::default()
                        }),
                        ..named(
                            "AI limits in the status line",
                            opt(
                                "providers",
                                Multi,
                                &CLOCK_PROVIDERS,
                                json!(["claude", "codex", "antigravity", "grok", "vibe"]),
                            ),
                        )
                    },
                    named("Show the weather", opt("weather", Bool, &[], json!(true))),
                    OptionDef {
                        when: Some(OptionWhen {
                            key: "weather".into(),
                            eq: json!(true),
                            ..OptionWhen::default()
                        }),
                        ..named(
                            "Location",
                            opt("location", OptionKind::Place, &[], json!("")),
                        )
                    },
                ],
            )
        },
        WidgetDef {
            desc: "Network speed of the PC.".into(),
            ..def("net", "Network", "Computer", (4, 2), vec![])
        },
        WidgetDef {
            desc: "Delay of the internet connection.".into(),
            ..def("ping", "Ping", "Computer", (3, 2), vec![])
        },
        WidgetDef {
            desc: "Platform test widget: counter fed by the demo provider".into(),
            feeds: vec!["demo".into()],
            actions: vec!["demo.bump".into()],
            hidden: true,
            ..def("demo-counter", "Demo counter", "Layout", (3, 2), vec![])
        },
    ]
}

/// Look up a catalogue entry by widget type.
pub fn widget_def(type_: &str) -> Option<&'static WidgetDef> {
    static DEFS: OnceLock<Vec<WidgetDef>> = OnceLock::new();
    DEFS.get_or_init(builtin_widget_defs)
        .iter()
        .find(|d| d.kind == type_)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalogue_groups_are_well_formed() {
        const CATS: [&str; 8] = [
            "Web & data",
            "Time",
            "Personal",
            "Weather & sky",
            "Computer",
            "AI & code",
            "Layout",
            "Control Deck",
        ];
        let mut seen: std::collections::BTreeMap<String, &str> = Default::default();
        for d in core_widget_defs() {
            seen.insert(d.kind.clone(), "core");
        }
        for (file, defs) in catalogue_groups() {
            for d in defs {
                assert!(
                    !d.kind.is_empty() && !d.name.is_empty(),
                    "{file}: empty type/name"
                );
                assert!(
                    CATS.contains(&d.category.as_str()),
                    "{file}: {} bad category {:?}",
                    d.kind,
                    d.category
                );
                assert!(
                    d.w >= 1 && d.h >= 1 && d.min_w <= d.w && d.min_h <= d.h,
                    "{file}: {} bad size",
                    d.kind
                );
                if let Some(prev) = seen.insert(d.kind.clone(), file) {
                    panic!("{file}: widget type {} already defined in {prev}", d.kind);
                }
            }
        }
    }

    use crate::config::Config;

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
    fn template_groups_are_valid_and_complete() {
        let mut ids = std::collections::BTreeSet::new();
        let mut n = 0;
        for t in core_templates() {
            ids.insert(t.id);
        }
        for (file, list) in template_groups() {
            for t in list {
                n += 1;
                assert!(
                    ids.insert(t.id.clone()),
                    "{file}: duplicate template id {}",
                    t.id
                );
                if let Err(e) = t.validate(12, 6) {
                    panic!("{file}/{}: {e:?}", t.id);
                }
            }
        }
        assert_eq!(n, 36, "the original ships 36 templates");
    }

    #[test]
    fn validation_tolerates_only_declared_pending_types() {
        let mut t = tpl(
            "x",
            "X",
            "",
            "",
            vec![tw("not-a-widget", 0, 0, 2, 2, json!({}))],
        );
        assert!(t.validate(12, 6).is_err(), "undeclared unknown type");
        t.pending_types = vec!["not-a-widget".into()];
        assert!(t.validate(12, 6).is_ok());
        // applying skips the pending widget, keeps the page valid
        assert!(t.to_page("p").widgets.is_empty());
        t.pending_types = vec!["clock".into()];
        assert!(t.validate(12, 6).is_err(), "'clock' is not pending");
        let bad = tpl(
            "y",
            "Y",
            "",
            "",
            vec![tw("stat", 0, 0, 3, 2, json!({"metric": "nope"}))],
        );
        assert!(bad.validate(12, 6).is_err(), "bad option value");
        let overlap = tpl(
            "z",
            "Z",
            "",
            "",
            vec![
                tw("clock", 0, 0, 3, 2, json!({})),
                tw("ping", 2, 1, 3, 2, json!({})),
            ],
        );
        assert!(overlap.validate(12, 6).is_err());
    }

    /// Lists which templates still wait for widgets (run with `--nocapture`). The set shrinks as
    /// groups land; the test only checks that the marking is consistent with the catalogue.
    #[test]
    fn pending_templates_are_listed() {
        let known = known_widget_types();
        let mut report = Vec::new();
        for t in builtin_templates() {
            let want: std::collections::BTreeSet<_> = t
                .widgets
                .iter()
                .map(|w| w.kind.as_str())
                .filter(|k| !known.contains(k))
                .collect();
            let have: std::collections::BTreeSet<_> =
                t.pending_types.iter().map(String::as_str).collect();
            assert_eq!(want, have, "{}", t.id);
            if !have.is_empty() {
                report.push(format!("{}: {}", t.id, t.pending_types.join(", ")));
            }
        }
        println!(
            "templates with pending widget types:\n{}",
            report.join("\n")
        );
        // the layout widgets exist, so `stack`/`pagebuttons` are never pending
        assert!(known.contains(&"stack") && known.contains(&"pagebuttons"));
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
        for k in known_widget_types() {
            assert!(defs.iter().any(|d| d.kind == k), "no def for {k}");
            assert_eq!(widget_def(k).unwrap().kind, k);
        }
        assert_eq!(defs.len(), known_widget_types().len());
        assert!(widget_def("nope").is_none());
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
    fn catalogue_v2_shape() {
        let c = widget_def("clock").unwrap();
        assert_eq!(c.category, "Time");
        assert!(!c.hidden);
        for t in ["stat", "gauge", "chart", "meters", "net", "ping"] {
            assert_eq!(widget_def(t).unwrap().category, "Computer");
        }
        let d = widget_def("demo-counter").unwrap();
        assert!(d.hidden);
        assert_eq!(d.category, "Layout");
        assert_eq!(d.feeds, ["demo"]);
        assert_eq!(d.actions, ["demo.bump"]);
        let v = serde_json::to_value(d).unwrap();
        assert_eq!(v["min_w"], 1);
        assert_eq!(v["hidden"], true);
    }

    #[test]
    fn v1_samples_still_parse() {
        let d: WidgetDef = serde_json::from_str(
            r#"{"type":"stat","name":"Stat","w":3,"h":2,"options":
            [{"key":"metric","kind":"enum","values":["cpu"],"default":"cpu"}]}"#,
        )
        .unwrap();
        assert_eq!((d.min_w, d.min_h, d.hidden), (1, 1, false));
        assert!(d.feeds.is_empty() && d.actions.is_empty() && d.category.is_empty());
        assert_eq!(d.options[0].kind, OptionKind::Enum);
        assert_eq!(d.options[0].label, None);
        assert_eq!(d.options[0].when, None);
    }

    #[test]
    fn option_kinds_wire_and_unknown() {
        for (k, s) in [
            (OptionKind::Enum, "enum"),
            (OptionKind::Bool, "bool"),
            (OptionKind::Multi, "multi"),
            (OptionKind::Number, "number"),
            (OptionKind::String, "string"),
            (OptionKind::Text, "text"),
            (OptionKind::Color, "color"),
            (OptionKind::Secret, "secret"),
            (OptionKind::Url, "url"),
            (OptionKind::List, "list"),
            (OptionKind::Time, "time"),
            (OptionKind::Page, "page"),
            (OptionKind::Place, "place"),
        ] {
            assert_eq!(serde_json::to_value(k).unwrap(), s);
            assert_eq!(serde_json::from_value::<OptionKind>(json!(s)).unwrap(), k);
        }
        let o: OptionDef = serde_json::from_str(r#"{"key":"x","kind":"hologram"}"#).unwrap();
        assert_eq!(o.kind, OptionKind::Unknown);
    }

    #[test]
    fn full_option_def_round_trip() {
        let o = OptionDef {
            key: "n".into(),
            label: Some("N".into()),
            kind: OptionKind::Number,
            default: json!(5),
            help: Some("h".into()),
            min: Some(0.0),
            max: Some(100.0),
            step: Some(0.5),
            when: Some(OptionWhen {
                key: "mode".into(),
                eq: json!("custom"),
                ..OptionWhen::default()
            }),
            ..OptionDef::default()
        };
        let j = serde_json::to_string(&o).unwrap();
        assert_eq!(serde_json::from_str::<OptionDef>(&j).unwrap(), o);
        let w = WidgetDef {
            kind: "x".into(),
            options: vec![o],
            feeds: vec!["a:{n}".into()],
            actions: vec!["a.b".into()],
            hidden: true,
            ..WidgetDef::default()
        };
        let j = serde_json::to_string(&w).unwrap();
        assert_eq!(serde_json::from_str::<WidgetDef>(&j).unwrap(), w);
    }

    #[test]
    fn includes_any_rule() {
        let w: OptionWhen =
            serde_json::from_str(r#"{"key":"metrics","includesAny":["cpu","gpu"]}"#).unwrap();
        assert_eq!(w.includes_any, ["cpu", "gpu"]);
        assert!(w.matches(&json!(["ram", "gpu"])));
        assert!(w.matches(&json!("cpu")));
        assert!(!w.matches(&json!(["ram"])));
        assert!(!w.matches(&json!([])));
        assert!(!w.matches(&Value::Null));
        let eq = OptionWhen {
            key: "k".into(),
            eq: json!(true),
            ..OptionWhen::default()
        };
        assert!(eq.matches(&json!(true)) && !eq.matches(&json!(false)));
        // old catalogue files (no includesAny) still parse and an empty list is not serialized
        let old: OptionWhen = serde_json::from_str(r#"{"key":"a","eq":"x"}"#).unwrap();
        assert!(!serde_json::to_string(&old)
            .unwrap()
            .contains("includes_any"));
        // visibility falls back to the controlling option's default
        let def = WidgetDef {
            options: vec![OptionDef {
                key: "metrics".into(),
                default: json!(["cpu"]),
                ..OptionDef::default()
            }],
            ..WidgetDef::default()
        };
        assert!(w.visible(&def, &Map::new()));
        let mut o = Map::new();
        o.insert("metrics".into(), json!(["ram"]));
        assert!(!w.visible(&def, &o));
    }

    #[test]
    fn default_widget_sizes_fit_default_grid() {
        for d in builtin_widget_defs() {
            assert!(d.w >= 1 && d.w <= 12 && d.h >= 1 && d.h <= 6);
        }
    }
}
