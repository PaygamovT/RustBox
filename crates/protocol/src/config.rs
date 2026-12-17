//! `Config`: pages and layout, with validation.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::template::builtin_templates;

/// Widget types accepted by the MVP.
pub const KNOWN_WIDGET_TYPES: [&str; 7] =
    ["clock", "stat", "gauge", "chart", "meters", "net", "ping"];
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
}

impl Default for Theme {
    fn default() -> Self {
        Theme {
            bg: "#0b0d12".into(),
            fg: "#e8ecf4".into(),
            accent: "#4da3ff".into(),
            radius: 12,
            gap: 6,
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

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Page {
    pub id: String,
    pub title: String,
    pub widgets: Vec<Widget>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub config_rev: u64,
    pub grid: Grid,
    pub theme: Theme,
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
            ping_host: "1.1.1.1".into(),
            lan: LanConfig::default(),
            pages: vec![home.to_page("home")],
        }
    }
}

impl Config {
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
        let mut page_ids = HashSet::new();
        for page in &self.pages {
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
                if !KNOWN_WIDGET_TYPES.contains(&w.kind.as_str()) {
                    errs.push(format!("{name}: unknown widget type '{}'", w.kind));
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
        for (i, t) in KNOWN_WIDGET_TYPES.iter().enumerate() {
            assert!(cfg(vec![w("a", t, i as u32, 0, 1, 1)]).validate().is_ok());
        }
    }

    #[test]
    fn collects_multiple_errors() {
        let e = cfg(vec![w("a", "x", 0, 0, 1, 1), w("a", "y", 0, 0, 1, 1)])
            .validate()
            .unwrap_err();
        assert!(e.len() >= 3);
    }
}
