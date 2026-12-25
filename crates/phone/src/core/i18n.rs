//! The panel's language: a process-wide setting fed from `theme.lang`, and `t()` lookups into
//! the shared tables of `rustbox_protocol::locale`.

use std::sync::RwLock;

use rustbox_protocol::locale;

static LANG: RwLock<&'static str> = RwLock::new(locale::DEFAULT_LANG);

/// Select the resolved language (`auto` and unknown tags mean English if no device locale was available).
pub fn set_lang(tag: &str) {
    let code = locale::normalize(tag);
    if *LANG.read().unwrap() != code {
        *LANG.write().unwrap() = code;
    }
}

/// Current language code.
pub fn lang() -> &'static str {
    *LANG.read().unwrap()
}

/// Is the panel shown in Russian? (Texts of single widgets exist in English and Russian only.)
pub fn is_ru() -> bool {
    lang() == "ru"
}

/// Translate a phone key (`p.*`).
pub fn t(key: &str) -> &str {
    locale::tr(lang(), key)
}

/// Translate and fill `{name}` placeholders.
pub fn t_args(key: &str, args: &[(&str, &str)]) -> String {
    locale::tr_args(lang(), key, args)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switching_language_changes_phone_strings() {
        set_lang("ru");
        assert_eq!(t("p.nopages"), "Нет страниц");
        assert_eq!(
            t_args("p.banner.paired", &[("pc", "PC"), ("check", "AA-BB-CC")]),
            "Подключено к PC — проверка AA-BB-CC"
        );
        set_lang("auto");
        assert_eq!(t("p.nopages"), "No pages configured");
        assert_eq!(t("p.unknown.key"), "p.unknown.key");
    }
}
