//! `Config`: pages and layout, with validation.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

#[cfg(test)]
use crate::template::known_widget_types;
use crate::template::{builtin_templates, widget_def, OptionDef, OptionKind};

/// Upper bound for `grid.cols`.
pub const MAX_GRID_COLS: u32 = 24;
/// Upper bound for `grid.rows`.
pub const MAX_GRID_ROWS: u32 = 24;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Grid {
    pub cols: u32,
    pub rows: u32,
}

impl Default for Grid {
    fn default() -> Self {
        Grid { cols: 12, rows: 6 }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Theme {
    pub bg: String,
    pub fg: String,
    pub accent: String,
    pub radius: u32,
    pub gap: u32,
    /// Glassy cards (gradient fill, thin border) and ambient background tint.
    pub glass: bool,
    /// Ambient tint colour mixed into the glass cards and the background.
    pub tint: String,
    /// Language of the panel and the editor: `auto` or a code from [`crate::locale`].
    pub lang: String,
    /// Font of the panel: `system`, `jetbrains`, `sharetech` or `vt323`.
    pub font: String,
    /// Card look: `glass`, `flat` or `outline`. Empty = follow the older `glass` switch.
    pub card_style: String,
    /// Wallpaper revision (`""` = none). The image itself is served by the agent.
    pub wallpaper: String,
    /// How much the wallpaper is darkened, 0..=100.
    pub wallpaper_dim: u32,
}

/// Fonts the panel can draw with.
pub const FONTS: [&str; 4] = ["system", "jetbrains", "sharetech", "vt323"];
/// Card looks.
pub const CARD_STYLES: [&str; 4] = ["glass", "flat", "outline", "classic"];

/// `#rrggbb`?
pub fn is_hex_color(s: &str) -> bool {
    s.len() == 7 && s.starts_with('#') && s[1..].bytes().all(|b| b.is_ascii_hexdigit())
}

impl Theme {
    /// Append every problem with the appearance fields (colours are not checked: the phone
    /// falls back to the defaults for a bad colour).
    pub fn validate(&self, errs: &mut Vec<String>) {
        if !crate::locale::is_valid(&self.lang) {
            errs.push(format!(
                "theme.lang '{}' is not a known language",
                self.lang
            ));
        }
        if !FONTS.contains(&self.font.as_str()) {
            errs.push(format!("theme.font must be one of {}", FONTS.join(", ")));
        }
        if !self.card_style.is_empty() && !CARD_STYLES.contains(&self.card_style.as_str()) {
            errs.push(format!(
                "theme.card_style must be one of {}",
                CARD_STYLES.join(", ")
            ));
        }
        if self.wallpaper_dim > 100 {
            errs.push("theme.wallpaper_dim must be 0..=100".into());
        }
        if self.wallpaper.len() > 64 || self.wallpaper.chars().any(|c| !c.is_ascii_alphanumeric()) {
            errs.push("theme.wallpaper must be a short alphanumeric revision".into());
        }
    }

    /// Effective card style (`glass`, `flat` or `outline`).
    pub fn card_style(&self) -> &str {
        match self.card_style.as_str() {
            "glass" | "flat" | "outline" | "classic" => &self.card_style,
            _ if self.glass => "glass",
            _ => "flat",
        }
    }
}

impl Default for Theme {
    fn default() -> Self {
        Theme {
            bg: "#0b0d12".into(),
            fg: "#e8ecf4".into(),
            accent: "#4da3ff".into(),
            radius: 12,
            gap: 6,
            glass: true,
            tint: "#8b5cf6".into(),
            lang: crate::locale::AUTO_LANG.into(),
            font: "system".into(),
            card_style: String::new(),
            wallpaper: String::new(),
            wallpaper_dim: 45,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LanConfig {
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Widget {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
    pub options: Map<String, Value>,
}

impl Default for Widget {
    fn default() -> Self {
        Widget {
            id: String::new(),
            kind: String::new(),
            x: 0,
            y: 0,
            w: 1,
            h: 1,
            options: Map::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Page {
    pub id: String,
    pub title: String,
    pub widgets: Vec<Widget>,
    /// Accent colour for this page only (`#rrggbb`), empty = the theme's.
    pub accent: String,
    /// Ambient tint for this page only (`#rrggbb`), empty = the theme's.
    pub tint: String,
    /// Hidden pages stay in the editor but do not participate in the phone panel.
    pub enabled: bool,
    /// A page reachable from a shortcut or page-button widget only.
    #[serde(alias = "subPage")]
    pub sub_page: bool,
    /// Override the global home-return timer. Zero keeps this page open.
    #[serde(alias = "idleSec")]
    pub idle_sec: Option<u32>,
    pub icon: String,
}

impl Default for Page {
    fn default() -> Self {
        Self {
            id: String::new(),
            title: String::new(),
            widgets: Vec::new(),
            accent: String::new(),
            tint: String::new(),
            enabled: true,
            sub_page: false,
            idle_sec: None,
            icon: String::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DisplayConfig {
    /// Zero disables automatic home return.
    #[serde(alias = "idleReturnSec")]
    pub idle_return_sec: u32,
    /// Empty selects the first ordinary page.
    #[serde(alias = "homePage")]
    pub home_page: String,
    #[serde(alias = "ringPages")]
    pub ring_pages: bool,
}

impl Default for DisplayConfig {
    fn default() -> Self {
        Self {
            idle_return_sec: 90,
            home_page: String::new(),
            ring_pages: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub config_rev: u64,
    pub grid: Grid,
    pub theme: Theme,
    pub display: DisplayConfig,
    pub ping_host: String,
    pub lan: LanConfig,
    pub pages: Vec<Page>,
}

impl Default for Config {
    /// A single "Home" page built from the Home template.
    fn default() -> Self {
        let home = builtin_templates()
            .into_iter()
            .next()
            .expect("builtin templates are never empty");
        Config {
            config_rev: 1,
            grid: Grid::default(),
            theme: Theme::default(),
            display: DisplayConfig::default(),
            ping_host: "1.1.1.1".into(),
            lan: LanConfig::default(),
            pages: vec![home.to_page("home")],
        }
    }
}

impl Config {
    /// The phone renders ordinary pages first, followed by enabled subpages.
    /// The stored configuration and the editor retain the original order.
    pub fn panel_config(&self) -> Self {
        let mut result = self.clone();
        result.pages.retain(|p| p.enabled);
        result.pages.sort_by_key(|p| p.sub_page);
        result
    }

    /// Number of pages that take part in swipes, dots and the overview.
    pub fn main_page_count(&self) -> usize {
        let n = self
            .pages
            .iter()
            .filter(|p| p.enabled && !p.sub_page)
            .count();
        if n == 0 {
            self.pages.iter().filter(|p| p.enabled).count()
        } else {
            n
        }
    }

    /// Resolve the ordinary home page in a panel configuration.
    pub fn home_index(&self) -> usize {
        self.pages
            .iter()
            .take(self.main_page_count())
            .position(|p| p.id == self.display.home_page && p.enabled)
            .unwrap_or(0)
    }

    /// Validate grid bounds, widget placement, unique ids and widget types.
    /// Returns every problem found.
    pub fn validate(&self) -> Result<(), Vec<String>> {
        let mut errs = Vec::new();
        let (cols, rows) = (self.grid.cols, self.grid.rows);
        if cols == 0 || cols > MAX_GRID_COLS {
            errs.push(format!("grid.cols must be 1..={MAX_GRID_COLS}, got {cols}"));
        }
        if rows == 0 || rows > MAX_GRID_ROWS {
            errs.push(format!("grid.rows must be 1..={MAX_GRID_ROWS}, got {rows}"));
        }
        self.theme.validate(&mut errs);
        if self.display.idle_return_sec > 3600 {
            errs.push("display.idle_return_sec must be 0..=3600".into());
        }
        let mut page_ids = HashSet::new();
        for page in &self.pages {
            if page.idle_sec.is_some_and(|s| s > 3600) {
                errs.push(format!("page '{}' idle_sec must be 0..=3600", page.id));
            }
            if page.icon.chars().count() > 16 {
                errs.push(format!(
                    "page '{}' icon must be at most 16 characters",
                    page.id
                ));
            }
            for (what, v) in [("accent", &page.accent), ("tint", &page.tint)] {
                if !v.is_empty() && !is_hex_color(v) {
                    errs.push(format!("page '{}' {what} must be #rrggbb", page.id));
                }
            }
            if page.id.is_empty() {
                errs.push("page id must not be empty".into());
            } else if !page_ids.insert(page.id.as_str()) {
                errs.push(format!("duplicate page id '{}'", page.id));
            }
            let mut widget_ids = HashSet::new();
            for (i, w) in page.widgets.iter().enumerate() {
                let name = format!("page '{}' widget '{}'", page.id, w.id);
                if w.id.is_empty() {
                    errs.push(format!("page '{}' widget #{i} has an empty id", page.id));
                } else if !widget_ids.insert(w.id.as_str()) {
                    errs.push(format!("{name}: duplicate widget id"));
                }
                match widget_def(&w.kind) {
                    None => errs.push(format!("{name}: unknown widget type '{}'", w.kind)),
                    Some(def) => {
                        for od in &def.options {
                            if let Some(v) = w.options.get(&od.key) {
                                if let Err(e) = check_option(od, v) {
                                    errs.push(format!("{name} option '{}': {e}", od.key));
                                }
                            }
                        }
                    }
                }
                if w.w == 0 || w.h == 0 {
                    errs.push(format!("{name}: size must be at least 1x1"));
                } else if u64::from(w.x) + u64::from(w.w) > u64::from(cols)
                    || u64::from(w.y) + u64::from(w.h) > u64::from(rows)
                {
                    errs.push(format!(
                        "{name}: does not fit the {cols}x{rows} grid (x={}, y={}, w={}, h={})",
                        w.x, w.y, w.w, w.h
                    ));
                }
            }
            for (i, a) in page.widgets.iter().enumerate() {
                for b in &page.widgets[i + 1..] {
                    if overlaps(a, b) {
                        errs.push(format!(
                            "page '{}': widgets '{}' and '{}' overlap",
                            page.id, a.id, b.id
                        ));
                    }
                }
            }
        }
        if errs.is_empty() {
            Ok(())
        } else {
            Err(errs)
        }
    }
}

#[cfg(test)]
mod navigation_tests {
    use super::*;

    #[test]
    fn original_layout_import_keeps_all_old_pages_enabled() {
        let page: Page = serde_json::from_str(r#"{"id":"old","title":"Old"}"#).unwrap();
        assert!(page.enabled);
        assert!(!page.sub_page);
        assert_eq!(page.idle_sec, None);
    }

    #[test]
    #[allow(clippy::field_reassign_with_default)]
    fn panel_orders_subpages_and_excludes_hidden_pages() {
        let mut cfg = Config::default();
        cfg.pages = vec![
            Page {
                id: "sub".into(),
                sub_page: true,
                ..Page::default()
            },
            Page {
                id: "hidden".into(),
                enabled: false,
                ..Page::default()
            },
            Page {
                id: "first".into(),
                ..Page::default()
            },
            Page {
                id: "home".into(),
                idle_sec: Some(0),
                ..Page::default()
            },
        ];
        cfg.display.home_page = "home".into();
        let panel = cfg.panel_config();
        assert_eq!(
            panel
                .pages
                .iter()
                .map(|p| p.id.as_str())
                .collect::<Vec<_>>(),
            ["first", "home", "sub"]
        );
        assert_eq!(panel.main_page_count(), 2);
        assert_eq!(panel.home_index(), 1);
        assert_eq!(panel.pages[1].idle_sec, Some(0));
        assert_eq!(cfg.pages.len(), 4);
    }
}

pub(crate) fn check_option(od: &OptionDef, v: &Value) -> Result<(), String> {
    let strings = |v: &Value| -> Option<Vec<String>> {
        v.as_array()?
            .iter()
            .map(|x| x.as_str().map(str::to_string))
            .collect()
    };
    match od.kind {
        OptionKind::Bool => {
            if !v.is_boolean() {
                return Err("expected a boolean".into());
            }
        }
        OptionKind::Number => {
            let n = v.as_f64().ok_or("expected a number")?;
            if let Some(min) = od.min {
                if n < min {
                    return Err(format!("expected a number >= {min}"));
                }
            }
            if let Some(max) = od.max {
                if n > max {
                    return Err(format!("expected a number <= {max}"));
                }
            }
        }
        OptionKind::String
        | OptionKind::Text
        | OptionKind::Color
        | OptionKind::Secret
        | OptionKind::Url
        | OptionKind::Time
        | OptionKind::Page
        | OptionKind::Place => {
            if !v.is_string() {
                return Err("expected a string".into());
            }
        }
        OptionKind::List | OptionKind::Pages => {
            if strings(v).is_none() {
                return Err("expected a list of strings".into());
            }
        }
        OptionKind::Enum => {
            if !v.as_str().is_some_and(|s| od.values.iter().any(|x| x == s)) {
                return Err(format!("expected one of {}", od.values.join(", ")));
            }
        }
        OptionKind::Multi => {
            let ok = strings(v).is_some_and(|l| l.iter().all(|s| od.values.contains(s)));
            if !ok {
                return Err(format!(
                    "expected a list with values from {}",
                    od.values.join(", ")
                ));
            }
        }
        OptionKind::StackWidgets => {
            let ok = v.as_array().is_some_and(|l| {
                l.iter()
                    .all(|e| e.get("type").is_some_and(Value::is_string))
            });
            if !ok {
                return Err("expected a list of { type, enabled, options } objects".into());
            }
        }
        OptionKind::Unknown => {}
    }
    Ok(())
}

fn overlaps(a: &Widget, b: &Widget) -> bool {
    if a.w == 0 || a.h == 0 || b.w == 0 || b.h == 0 {
        return false;
    }
    let (ax2, ay2) = (
        u64::from(a.x) + u64::from(a.w),
        u64::from(a.y) + u64::from(a.h),
    );
    let (bx2, by2) = (
        u64::from(b.x) + u64::from(b.w),
        u64::from(b.y) + u64::from(b.h),
    );
    u64::from(a.x) < bx2 && u64::from(b.x) < ax2 && u64::from(a.y) < by2 && u64::from(b.y) < ay2
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(id: &str, kind: &str, x: u32, y: u32, w: u32, h: u32) -> Widget {
        Widget {
            id: id.into(),
            kind: kind.into(),
            x,
            y,
            w,
            h,
            options: Map::new(),
        }
    }

    fn cfg(widgets: Vec<Widget>) -> Config {
        Config {
            pages: vec![Page {
                id: "p".into(),
                title: "P".into(),
                widgets,
                ..Page::default()
            }],
            ..Config::default()
        }
    }

    fn errs(c: &Config) -> String {
        c.validate().unwrap_err().join("\n")
    }

    #[test]
    fn default_is_valid_and_round_trips() {
        let c = Config::default();
        assert!(c.validate().is_ok());
        assert_eq!(c.pages[0].title, "Home");
        let j = serde_json::to_string(&c).unwrap();
        assert_eq!(serde_json::from_str::<Config>(&j).unwrap(), c);
    }

    #[test]
    fn parses_doc_example() {
        let j = r##"{"config_rev":3,"grid":{"cols":12,"rows":6},
          "theme":{"bg":"#0b0d12","fg":"#e8ecf4","accent":"#4da3ff","radius":12,"gap":6},
          "ping_host":"1.1.1.1","lan":{"enabled":false},
          "pages":[{"id":"home","title":"Home","widgets":[
            {"id":"w1","type":"stat","x":0,"y":0,"w":3,"h":2,"options":{"metric":"cpu"}}]}],"zzz":1}"##;
        let c: Config = serde_json::from_str(j).unwrap();
        assert_eq!(c.config_rev, 3);
        assert_eq!(c.pages[0].widgets[0].kind, "stat");
        assert!(c.validate().is_ok());
        let v = serde_json::to_value(&c).unwrap();
        assert_eq!(v["pages"][0]["widgets"][0]["type"], "stat");
    }

    #[test]
    fn missing_fields_default() {
        let c: Config =
            serde_json::from_str(r#"{"pages":[{"id":"a","widgets":[{"type":"clock"}]}]}"#).unwrap();
        assert_eq!(c.grid, Grid { cols: 12, rows: 6 });
        assert_eq!(c.pages[0].widgets[0].w, 1);
    }

    #[test]
    fn grid_bounds() {
        let mut c = Config::default();
        c.grid.cols = 0;
        c.grid.rows = 99;
        let e = errs(&c);
        assert!(e.contains("grid.cols") && e.contains("grid.rows"));
    }

    #[test]
    fn widget_out_of_grid() {
        let e = errs(&cfg(vec![w("a", "stat", 10, 0, 3, 1)]));
        assert!(e.contains("does not fit"));
        let e = errs(&cfg(vec![w("a", "stat", 0, 5, 1, 2)]));
        assert!(e.contains("does not fit"));
        let e = errs(&cfg(vec![w("a", "stat", 0, 0, 0, 1)]));
        assert!(e.contains("size"));
    }

    #[test]
    fn overlap_detected_and_adjacent_ok() {
        let e = errs(&cfg(vec![
            w("a", "stat", 0, 0, 3, 2),
            w("b", "stat", 2, 1, 3, 2),
        ]));
        assert!(e.contains("overlap"));
        assert!(
            cfg(vec![w("a", "stat", 0, 0, 3, 2), w("b", "stat", 3, 0, 3, 2)])
                .validate()
                .is_ok()
        );
    }

    #[test]
    fn duplicate_ids() {
        let e = errs(&cfg(vec![
            w("a", "stat", 0, 0, 1, 1),
            w("a", "stat", 1, 0, 1, 1),
        ]));
        assert!(e.contains("duplicate widget id"));
        let mut c = Config::default();
        c.pages.push(c.pages[0].clone());
        assert!(errs(&c).contains("duplicate page id"));
    }

    #[test]
    fn same_widget_id_on_different_pages_is_ok() {
        let mut c = cfg(vec![w("a", "stat", 0, 0, 1, 1)]);
        let mut p2 = c.pages[0].clone();
        p2.id = "q".into();
        c.pages.push(p2);
        assert!(c.validate().is_ok());
    }

    #[test]
    fn unknown_type_and_empty_ids() {
        let e = errs(&cfg(vec![w("a", "bogus", 0, 0, 1, 1)]));
        assert!(e.contains("unknown widget type"));
        let e = errs(&cfg(vec![w("", "stat", 0, 0, 1, 1)]));
        assert!(e.contains("empty id"));
        let mut c = Config::default();
        c.pages[0].id = String::new();
        assert!(errs(&c).contains("page id"));
    }

    #[test]
    fn all_known_types_accepted() {
        for t in known_widget_types() {
            // one widget per config, so the test never outgrows the 12 x 6 grid as the catalogue grows
            assert!(cfg(vec![w("a", t, 0, 0, 1, 1)]).validate().is_ok());
        }
    }

    #[test]
    fn known_types_match_catalogue() {
        let defs = crate::template::builtin_widget_defs();
        assert_eq!(defs.len(), known_widget_types().len());
        for t in known_widget_types() {
            assert!(widget_def(t).is_some(), "{t}");
        }
    }

    fn with_opts(kind: &str, opts: Value) -> Config {
        let mut wd = w("w1", kind, 0, 0, 1, 1);
        wd.options = opts.as_object().cloned().unwrap();
        let mut c = cfg(vec![wd]);
        c.pages[0].id = "home".into();
        c
    }

    #[test]
    fn option_validation_enum_multi_bool() {
        use serde_json::json;
        assert!(with_opts("stat", json!({"metric": "ram"}))
            .validate()
            .is_ok());
        let e = errs(&with_opts("stat", json!({"metric": "bogus"})));
        assert!(e.starts_with("page 'home' widget 'w1' option 'metric': expected one of cpu, ram"));
        assert!(errs(&with_opts("stat", json!({"metric": 3}))).contains("expected one of"));
        assert!(with_opts("chart", json!({"metrics": ["cpu", "ram"]}))
            .validate()
            .is_ok());
        assert!(errs(&with_opts("chart", json!({"metrics": ["cpu", "x"]})))
            .contains("option 'metrics'"));
        assert!(errs(&with_opts("chart", json!({"metrics": "cpu"}))).contains("option 'metrics'"));
        assert!(with_opts("clock", json!({"hour24": false}))
            .validate()
            .is_ok());
        assert!(errs(&with_opts("clock", json!({"hour24": "yes"}))).contains("expected a boolean"));
        // unknown keys are allowed
        assert!(with_opts("clock", json!({"future": [1]}))
            .validate()
            .is_ok());
    }

    #[test]
    fn option_validation_other_kinds() {
        use serde_json::json;
        let mk = |kind, min, max| OptionDef {
            key: "k".into(),
            kind,
            min,
            max,
            ..OptionDef::default()
        };
        let n = mk(OptionKind::Number, Some(1.0), Some(5.0));
        assert!(check_option(&n, &json!(3)).is_ok());
        assert!(check_option(&n, &json!(2.5)).is_ok());
        assert!(check_option(&n, &json!(0)).unwrap_err().contains(">= 1"));
        assert!(check_option(&n, &json!(6)).unwrap_err().contains("<= 5"));
        assert!(check_option(&n, &json!("3")).is_err());
        for k in [
            OptionKind::String,
            OptionKind::Text,
            OptionKind::Color,
            OptionKind::Secret,
            OptionKind::Url,
            OptionKind::Time,
            OptionKind::Page,
            OptionKind::Place,
        ] {
            let d = mk(k, None, None);
            assert!(check_option(&d, &json!("x")).is_ok());
            assert!(check_option(&d, &json!(1)).is_err());
            assert!(check_option(&d, &Value::Null).is_err());
        }
        let l = mk(OptionKind::List, None, None);
        assert!(check_option(&l, &json!(["a", "b"])).is_ok());
        assert!(check_option(&l, &json!([])).is_ok());
        assert!(check_option(&l, &json!(["a", 1])).is_err());
        assert!(check_option(&l, &json!("a")).is_err());
        assert!(check_option(&mk(OptionKind::Unknown, None, None), &json!(1)).is_ok());
    }

    #[test]
    fn appearance_fields_default_and_validate() {
        let c = Config::default();
        assert_eq!(c.theme.card_style(), "glass");
        let mut flat = Theme {
            glass: false,
            ..Theme::default()
        };
        assert_eq!(flat.card_style(), "flat");
        flat.card_style = "outline".into();
        assert_eq!(flat.card_style(), "outline");
        // an old config without the new fields still loads with safe defaults
        let old: Config =
            serde_json::from_str(r##"{"theme":{"bg":"#000000"},"pages":[{"id":"a"}]}"##).unwrap();
        assert!(old.validate().is_ok());
        assert_eq!(old.theme.font, "system");
        assert_eq!(old.theme.wallpaper_dim, 45);
        let mut bad = Config::default();
        bad.theme.lang = "xx".into();
        bad.theme.font = "comic".into();
        bad.theme.card_style = "neon".into();
        bad.theme.wallpaper_dim = 200;
        bad.theme.wallpaper = "../x".into();
        bad.pages[0].accent = "red".into();
        let e = errs(&bad);
        for needle in [
            "lang",
            "font",
            "card_style",
            "wallpaper_dim",
            "wallpaper must",
            "accent",
        ] {
            assert!(e.contains(needle), "{needle} in {e}");
        }
        let mut ok = Config::default();
        ok.pages[0].tint = "#112233".into();
        ok.theme.lang = "de".into();
        assert!(ok.validate().is_ok());
    }

    #[test]
    fn collects_multiple_errors() {
        let e = cfg(vec![w("a", "x", 0, 0, 1, 1), w("a", "y", 0, 0, 1, 1)])
            .validate()
            .unwrap_err();
        assert!(e.len() >= 3);
    }
}
