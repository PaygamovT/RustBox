//! Translation tables shared by the editor and the phone app.
//!
//! One flat JSON object per language in `locales/<code>.json` (`key -> text`, `{name}` placeholders).
//! `en` is the reference: every other table must have exactly its keys (checked by a test), and a
//! missing key falls back to English, then to the key itself, so a half translated table never
//! shows a blank. Keys beginning with `_` are metadata (`_name` = the language in its own
//! language, `_dir` = `ltr` or `rtl`). Prefixes: `p.` phone panel, `e.` editor.

use std::collections::HashMap;
use std::sync::OnceLock;

include!(concat!(env!("OUT_DIR"), "/locale_files.rs"));

/// Language used when nothing else matches.
pub const DEFAULT_LANG: &str = "en";
/// `theme.lang` value that means "pick for me" (editor: the browser language, phone: device locale, default English).
pub const AUTO_LANG: &str = "auto";

type Table = HashMap<String, String>;

fn tables() -> &'static HashMap<&'static str, Table> {
    static T: OnceLock<HashMap<&'static str, Table>> = OnceLock::new();
    T.get_or_init(|| {
        LOCALE_FILES
            .iter()
            .map(|(code, text)| {
                let t: Table = serde_json::from_str(text).unwrap_or_default();
                (*code, t)
            })
            .collect()
    })
}

/// Language codes we ship, sorted (`en` first).
pub fn languages() -> Vec<&'static str> {
    let mut v: Vec<&'static str> = LOCALE_FILES.iter().map(|(c, _)| *c).collect();
    v.sort_by_key(|c| (*c != DEFAULT_LANG, *c));
    v
}

/// `(code, native name, rtl)` of every shipped language.
pub fn language_list() -> Vec<(&'static str, String, bool)> {
    languages()
        .into_iter()
        .map(|c| {
            let name = table(c).get("_name").cloned().unwrap_or_else(|| c.into());
            (c, name, is_rtl(c))
        })
        .collect()
}

/// Map a free-form tag (`pt-BR`, `zh_CN`, `RU`, `auto`, `` ) to a shipped code (`en` if unknown).
pub fn normalize(tag: &str) -> &'static str {
    let t = tag.trim().to_ascii_lowercase().replace('_', "-");
    let base = t.split('-').next().unwrap_or("");
    LOCALE_FILES
        .iter()
        .map(|(c, _)| *c)
        .find(|c| *c == base)
        .unwrap_or(DEFAULT_LANG)
}

/// Is `tag` exactly `auto` or a shipped code?
pub fn is_valid(tag: &str) -> bool {
    tag == AUTO_LANG || LOCALE_FILES.iter().any(|(c, _)| *c == tag)
}

fn table(lang: &str) -> &'static Table {
    static EMPTY: OnceLock<Table> = OnceLock::new();
    tables()
        .get(normalize(lang))
        .unwrap_or_else(|| EMPTY.get_or_init(Table::new))
}

/// Raw JSON text of one language (served to the editor).
pub fn json(lang: &str) -> Option<&'static str> {
    LOCALE_FILES
        .iter()
        .find(|(c, _)| *c == lang)
        .map(|(_, t)| *t)
}

/// Does the language read right to left?
pub fn is_rtl(lang: &str) -> bool {
    table(lang).get("_dir").is_some_and(|d| d == "rtl")
}

/// Translate `key` (language, then English, then the key itself).
pub fn tr<'a>(lang: &str, key: &'a str) -> &'a str {
    if let Some(s) = table(lang).get(key) {
        return s;
    }
    table(DEFAULT_LANG).get(key).map_or(key, String::as_str)
}

/// Translate and fill `{name}` placeholders.
pub fn tr_args(lang: &str, key: &str, args: &[(&str, &str)]) -> String {
    let mut s = tr(lang, key).to_string();
    for (k, v) in args {
        s = s.replace(&format!("{{{k}}}"), v);
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn placeholders(s: &str) -> Vec<String> {
        let mut v: Vec<String> = s
            .split('{')
            .skip(1)
            .filter_map(|r| r.split_once('}').map(|(n, _)| n.to_string()))
            .collect();
        v.sort();
        v
    }

    #[test]
    fn at_least_thirteen_languages_and_same_keys() {
        let langs = languages();
        assert!(langs.len() >= 13, "{langs:?}");
        assert_eq!(langs[0], "en");
        let en = table("en");
        for l in &langs {
            let t = table(l);
            let missing: Vec<_> = en.keys().filter(|k| !t.contains_key(*k)).collect();
            let extra: Vec<_> = t.keys().filter(|k| !en.contains_key(*k)).collect();
            assert!(missing.is_empty(), "{l} misses {missing:?}");
            assert!(extra.is_empty(), "{l} has unknown {extra:?}");
            for (k, v) in t {
                assert!(!v.trim().is_empty(), "{l}.{k} is empty");
                if !k.starts_with('_') {
                    assert_eq!(
                        placeholders(v),
                        placeholders(&en[k]),
                        "{l}.{k} placeholders"
                    );
                }
            }
        }
    }

    #[test]
    fn lookup_fallbacks() {
        assert_eq!(normalize("pt-BR"), "pt");
        assert_eq!(normalize("ZH_cn"), "zh");
        assert_eq!(normalize("auto"), "en");
        assert_eq!(normalize("xx"), "en");
        assert!(is_valid("auto") && is_valid("de") && !is_valid("xx"));
        assert_eq!(tr("de", "no.such.key"), "no.such.key");
        assert_ne!(tr("ru", "p.conn.offline"), tr("en", "p.conn.offline"));
        assert_eq!(
            tr_args("en", "p.pair.done", &[("pc", "PC"), ("check", "AB-12-CD")]),
            "Paired with PC (check AB-12-CD)"
        );
        assert!(is_rtl("ar") && !is_rtl("en"));
    }
}
