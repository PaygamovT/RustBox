//! Russian texts of the widget catalogue (`catalogue/*.json` and the core widgets are English).
//!
//! `catalogue_ru.json`: `widgets` has name and description by type; `labels` and `hints` translate
//! the English text of options (an empty hint hides one that only explains the English choices);
//! `choices` has the names of `enum` / `multi` values, `<type>.<option>=<value>` before `<value>`.
//! The editor loads the file as it is, the phone shows the names.

use std::collections::HashMap;
use std::sync::OnceLock;

use serde::Deserialize;

pub const JSON: &str = include_str!("../catalogue_ru.json");

#[derive(Deserialize, Default)]
struct Table {
    /// type -> (name, description)
    widgets: HashMap<String, (String, String)>,
    #[cfg_attr(not(test), allow(dead_code))]
    labels: HashMap<String, String>,
    #[cfg_attr(not(test), allow(dead_code))]
    hints: HashMap<String, String>,
}

fn table() -> &'static Table {
    static T: OnceLock<Table> = OnceLock::new();
    T.get_or_init(|| serde_json::from_str(JSON).unwrap_or_default())
}

/// Russian name of a widget type.
pub fn widget_name(kind: &str) -> Option<&'static str> {
    table().widgets.get(kind).map(|w| w.0.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::template::builtin_widget_defs;

    #[test]
    fn everything_in_the_catalogue_is_translated() {
        let t: Table = serde_json::from_str(JSON).unwrap();
        let mut missing = Vec::new();
        for d in builtin_widget_defs() {
            if !t.widgets.contains_key(&d.kind) {
                missing.push(format!("widget {}", d.kind));
            }
            for o in &d.options {
                let label = o.label.as_deref().unwrap_or("(no label)");
                if !t.labels.contains_key(label) {
                    missing.push(format!("{}.{}: {label}", d.kind, o.key));
                }
                if o.help.as_ref().is_some_and(|h| !t.hints.contains_key(h)) {
                    missing.push(format!("hint of {}.{}", d.kind, o.key));
                }
            }
        }
        assert!(missing.is_empty(), "{missing:#?}");
        assert_eq!(widget_name("weather"), Some("Погода"));
        assert_eq!(widget_name("nope"), None);
    }

    #[test]
    fn nothing_is_left_over() {
        let t: Table = serde_json::from_str(JSON).unwrap();
        let defs = builtin_widget_defs();
        let options = || defs.iter().flat_map(|d| &d.options);
        for k in t.widgets.keys() {
            assert!(defs.iter().any(|d| d.kind == *k), "no widget {k}");
        }
        for k in t.labels.keys() {
            assert!(
                options().any(|o| o.label.as_ref() == Some(k)),
                "no label {k:?}"
            );
        }
        for k in t.hints.keys() {
            assert!(
                options().any(|o| o.help.as_ref() == Some(k)),
                "no hint {k:?}"
            );
        }
    }
}
