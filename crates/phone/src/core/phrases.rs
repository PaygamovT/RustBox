//! Russian for the texts widgets write in English.
//!
//! The widgets draw plain English; [`say`] looks each text up right before it is measured or drawn
//! (`ui::text::Fonts`), so a widget needs no code of its own. `phrases_ru.json` maps the English
//! text to the Russian one: `#` stands for a number, `*` for any text (a name, an address), and
//! `(день|дня|дней)` picks the form for the number before it. Texts joined with `·` are looked up
//! one by one.
//!
//! What people wrote themselves must stay as it is, so nothing is translated outside a widget, and
//! widgets that show such texts (notes, songs, headlines, button names) only get whole sentences
//! translated, not single words.

#![allow(clippy::missing_const_for_thread_local)] // reported even for the `const` initializer

use std::borrow::Cow;
use std::cell::Cell;
use std::collections::HashMap;
use std::sync::OnceLock;

/// How much may be translated in what is being drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    Nothing,
    /// Texts of several words (or in capitals): the rest may be the user's own.
    Sentences,
    All,
}

thread_local! {
    static SCOPE: Cell<Scope> = const { Cell::new(Scope::Nothing) };
}

/// Set the scope, returning the previous one.
pub fn enter(scope: Scope) -> Scope {
    SCOPE.with(|s| s.replace(scope))
}

/// Scope of a widget type.
pub fn scope_of(kind: &str) -> Scope {
    const OWN_TEXTS: &[&str] = &[
        "media",
        "lyrics",
        "media-remote",
        "media-queue",
        "media-sources",
        "spotify-library",
        "playlists",
        "plex-queue",
        "plex-playlists",
        "radio",
        "soundboard",
        "note",
        "checklist",
        "label",
        "tasks",
        "tasknote",
        "feeds",
        "hackernews",
        "guba",
        "mail",
        "inbox",
        "slack",
        "trello",
        "clipboard",
        "snippets",
        "quote",
        "agenda",
        "nextup",
        "html",
        "push",
        "image",
        "camera",
        "shortcuts",
        "button",
        "app-dock",
        "hotkeys",
        "macro-pad",
        "script-pad",
        "task-runner",
        "dev-servers",
        "project-launcher",
        "display-profiles",
        "window-layouts",
        "midi-pad",
        "osc-pad",
        "workflow-runner",
        "services",
        "pagebuttons",
        "app-console",
        "ha",
        "ha-voice",
        "mqtt",
        "websites",
        "counter",
        "countdown",
        "command",
        "plugin",
        "apps",
        "phoneapps",
        "steam",
        "steam-activity",
        "steam-library",
        "games",
        "jellyfin",
        "discord",
        "discord-bar",
        "discord-chat",
        "discord-pings",
        "meeting-profile",
        "focus-profile",
        "audio-profiles",
        "hermes-office",
        "github",
        "gitea",
        "sessions",
        "worldclock",
        "topprocs",
        "processes",
        "docker",
        "stack",
    ];
    if OWN_TEXTS.contains(&kind) {
        Scope::Sentences
    } else {
        Scope::All
    }
}

/// Single words that the widgets of [`Scope::Sentences`] write themselves.
const WIDGET_WORDS: &[&str] = &[
    "Agenda",
    "Agents",
    "Apps",
    "Cancel",
    "Clipboard",
    "Command",
    "Computers",
    "Copied",
    "Games",
    "Loading...",
    "Loading…",
    "Measuring…",
    "Notifications",
    "Offline",
    "Online",
    "Opening…",
    "Processes",
    "Rules",
    "Session",
    "Unavailable",
    "idle",
    "lock",
    "running",
    "stopped",
    "timeout",
    "unreachable",
    "waiting",
    "working",
];

struct Book {
    /// Texts without `*`, numbers replaced by `#`.
    exact: HashMap<&'static str, &'static str>,
    /// Texts with `*`, longest first (the most specific wins).
    open: Vec<(&'static str, &'static str)>,
}

fn book() -> &'static Book {
    static B: OnceLock<Book> = OnceLock::new();
    B.get_or_init(|| {
        let all: HashMap<String, String> =
            serde_json::from_str(include_str!("../../phrases_ru.json")).unwrap_or_default();
        let mut b = Book {
            exact: HashMap::new(),
            open: Vec::new(),
        };
        for (en, ru) in all {
            let (en, ru): (&'static str, &'static str) = (en.leak(), ru.leak());
            if en.contains('*') {
                b.open.push((en, ru));
            } else {
                b.exact.insert(en, ru);
            }
        }
        b.open
            .sort_by_key(|(en, _)| (std::cmp::Reverse(en.len()), *en));
        b
    })
}

/// `text` in the panel's language, as far as the current scope allows.
pub fn say(text: &str) -> Cow<'_, str> {
    let scope = SCOPE.with(Cell::get);
    if scope == Scope::Nothing
        || !super::i18n::is_ru()
        || !text.bytes().any(|b| b.is_ascii_alphabetic())
    {
        return text.into();
    }
    translate(text, scope).unwrap_or(text.into())
}

/// `text` in the panel's language, whatever is being drawn: for the shell's own texts.
pub fn tr(text: &str) -> Cow<'_, str> {
    if !super::i18n::is_ru() {
        return text.into();
    }
    translate(text, Scope::All).unwrap_or(text.into())
}

fn translate(text: &str, scope: Scope) -> Option<Cow<'static, str>> {
    let allowed = |en: &str| {
        scope == Scope::All
            || en.trim().contains(' ')
            || en.contains('#')
            || (en.len() >= 4 && !en.bytes().any(|b| b.is_ascii_lowercase()))
            || WIDGET_WORDS.contains(&en)
    };
    let b = book();
    if let Some((en, ru)) = b.exact.get_key_value(text) {
        return allowed(en).then_some(Cow::Borrowed(*ru));
    }
    if text.contains('·') {
        let mut changed = false;
        let parts: Vec<Cow<str>> = text
            .split('·')
            .map(|p| match translate(p.trim(), scope) {
                Some(ru) => {
                    changed = true;
                    Cow::Owned(p.replacen(p.trim(), &ru, 1))
                }
                None => Cow::Borrowed(p),
            })
            .collect();
        if changed {
            return Some(Cow::Owned(parts.join("·")));
        }
    }
    if text.bytes().any(|b| b.is_ascii_digit()) {
        let (key, numbers) = without_numbers(text);
        if let Some(ru) = b.exact.get(key.as_str()).filter(|_| allowed(&key)) {
            return Some(Cow::Owned(fill(ru, &numbers, &[])));
        }
    }
    for (en, ru) in &b.open {
        if !allowed(en) {
            continue;
        }
        if let Some((numbers, texts)) = fits(en, text) {
            let texts: Vec<String> = texts
                .iter()
                .map(|t| {
                    translate(t, Scope::Sentences).map_or_else(|| (*t).to_string(), Cow::into_owned)
                })
                .collect();
            return Some(Cow::Owned(fill(ru, &numbers, &texts)));
        }
    }
    None
}

/// Length of the number `text` begins with ("12", "1.5", "10:30").
fn number_len(text: &str) -> usize {
    let b = text.as_bytes();
    let digit = |i: usize| b.get(i).is_some_and(u8::is_ascii_digit);
    let mut n = 0;
    while digit(n) || (n > 0 && matches!(b.get(n), Some(b'.' | b',' | b':')) && digit(n + 1)) {
        n += 1;
    }
    n
}

fn without_numbers(text: &str) -> (String, Vec<&str>) {
    let (mut key, mut numbers) = (String::with_capacity(text.len()), Vec::new());
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        let n = number_len(rest);
        if n > 0 {
            numbers.push(&rest[..n]);
            key.push('#');
            rest = &rest[n..];
        } else {
            key.push(c);
            rest = &rest[c.len_utf8()..];
        }
    }
    (key, numbers)
}

/// Match `text` against a pattern with `#` and `*`: the numbers and the texts found.
fn fits<'a>(pattern: &str, text: &'a str) -> Option<(Vec<&'a str>, Vec<&'a str>)> {
    let at = pattern.find(['#', '*']).unwrap_or(pattern.len());
    let rest = text.strip_prefix(&pattern[..at])?;
    let Some(mark) = pattern[at..].chars().next() else {
        return rest.is_empty().then(|| (Vec::new(), Vec::new()));
    };
    let after = &pattern[at + 1..];
    if mark == '#' {
        let n = number_len(rest);
        let (mut numbers, texts) = (n > 0).then(|| fits(after, &rest[n..])).flatten()?;
        numbers.insert(0, &rest[..n]);
        return Some((numbers, texts));
    }
    if after.is_empty() {
        return (!rest.is_empty()).then(|| (Vec::new(), vec![rest]));
    }
    // the shortest text that lets the remainder fit
    rest.char_indices().skip(1).map(|(i, _)| i).find_map(|i| {
        let (numbers, mut texts) = fits(after, &rest[i..])?;
        texts.insert(0, &rest[..i]);
        Some((numbers, texts))
    })
}

/// Put numbers and texts into the Russian side.
fn fill(ru: &str, numbers: &[&str], texts: &[String]) -> String {
    let mut out = String::with_capacity(ru.len() + 16);
    let (mut numbers, mut texts, mut last) = (numbers.iter(), texts.iter(), "");
    let mut rest = ru;
    while let Some(c) = rest.chars().next() {
        rest = &rest[c.len_utf8()..];
        match c {
            '#' => {
                last = numbers.next().copied().unwrap_or("");
                out.push_str(last);
            }
            '*' => out.push_str(texts.next().map_or("", String::as_str)),
            '(' => match rest
                .split_once(')')
                .filter(|(forms, _)| forms.split('|').count() == 3)
            {
                Some((forms, tail)) => {
                    out.push_str(forms.split('|').nth(plural(last)).unwrap_or(""));
                    rest = tail;
                }
                None => out.push('('),
            },
            c => out.push(c),
        }
    }
    out
}

/// 0 for "1 день", 1 for "2 дня", 2 for "5 дней".
fn plural(number: &str) -> usize {
    let Ok(n) = number.parse::<u64>() else {
        return 1; // "1.5 дня"
    };
    match (n % 10, n % 100) {
        (1, r) if r != 11 => 0,
        (2..=4, r) if !(12..=14).contains(&r) => 1,
        _ => 2,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(text: &str) -> Option<String> {
        translate(text, Scope::All).map(Cow::into_owned)
    }

    #[test]
    fn words_numbers_and_names() {
        assert_eq!(all("Loading...").unwrap(), "Загружаю…");
        assert_eq!(all("Page 2 / 5 ›").unwrap(), "Страница 2 / 5 ›");
        assert_eq!(all("in 2h 05m").unwrap(), "через 2 ч 05 м");
        assert_eq!(all("Ping example.com").unwrap(), "Пинг example.com");
        assert_eq!(
            all("No containers match \"db\"").unwrap(),
            "Нет контейнеров с «db»"
        );
        assert_eq!(all("Some headline nobody translated"), None);
    }

    #[test]
    fn plural_forms() {
        for (n, word) in [
            ("1", "день"),
            ("3", "дня"),
            ("5", "дней"),
            ("11", "дней"),
            ("21", "день"),
            ("112", "дней"),
        ] {
            assert_eq!(
                all(&format!("next {n} days")).unwrap(),
                format!("на {n} {word}")
            );
        }
        assert_eq!(plural("1.5"), 1);
    }

    #[test]
    fn joined_texts_are_translated_one_by_one() {
        assert_eq!(
            all("2 working · 1 waiting · 0 idle").unwrap(),
            "работают: 2 · ждут: 1 · свободны: 0"
        );
        assert_eq!(all("Now  ·  until 18:30").unwrap(), "Сейчас  ·  до 18:30");
        assert_eq!(all("Alice · Bob"), None);
    }

    #[test]
    fn the_users_own_words_stay() {
        let own = |t: &str| translate(t, Scope::Sentences).map(Cow::into_owned);
        assert_eq!(scope_of("media"), Scope::Sentences);
        assert_eq!(scope_of("timer"), Scope::All);
        assert_eq!(own("Yesterday"), None, "a song");
        assert_eq!(own("Home"), None, "a button");
        assert_eq!(own("Nothing is playing").unwrap(), "Ничего не играет");
        assert_eq!(own("PLAYLISTS").unwrap(), "ПЛЕЙЛИСТЫ");
        assert_eq!(
            say("Loading..."),
            "Loading...",
            "outside a widget nothing changes"
        );
    }

    #[test]
    fn both_sides_have_the_same_places() {
        let all: HashMap<String, String> =
            serde_json::from_str(include_str!("../../phrases_ru.json")).unwrap();
        assert!(all.len() > 500);
        for (en, ru) in &all {
            for mark in ['#', '*'] {
                assert!(
                    ru.matches(mark).count() <= en.matches(mark).count(),
                    "{en} -> {ru}"
                );
            }
            assert!(
                ru.contains('#') || !ru.contains("(") || ru.matches('|').count() != 2,
                "{ru}: a form without a number"
            );
        }
    }
}
