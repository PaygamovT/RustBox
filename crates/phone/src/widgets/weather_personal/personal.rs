//! Personal widgets: `note`, `checklist`, `counter`, `quote`, `label`, `breathe`.
//!
//! `note`, `checklist` and `counter` keep what the user does on the phone in the widget-data
//! document (`PUT /api/widget-data`), so the editor and every phone see it. A value stored there
//! only wins over the editor option while the option it was based on is unchanged.

use macroquad::prelude::{Color, Vec2};
use serde_json::{json, Value};

use super::textinput;
use super::util::{day_key, hex_or, on_color, LocalDoc};
use crate::core::layout::Rect;
use crate::ui::pace;
use crate::ui::shapes::{circle, color, line, polyline, rounded_rect};
use crate::ui::text::{Align, Weight};
use crate::widgets::{Action, DrawCtx, TapCtx, WidgetImpl, WidgetRegistry, WidgetView};

pub fn register(reg: &mut WidgetRegistry) {
    reg.register("note", || Box::new(Note));
    reg.register("checklist", || Box::new(Checklist::default()));
    reg.register("counter", || Box::new(Counter::default()));
    reg.register("quote", || Box::new(Quote::default()));
    reg.register("label", || Box::new(Label));
    reg.register("breathe", || Box::new(Breathe::default()));
}

// ---------------------------------------------------------------- note

const NOTE_DEFAULT: &str = "Write something here…";
const NOTE_MAX: usize = 2000;

/// The note text to show: the phone-edited text while it is based on the current option.
pub fn note_text(option: &str, data: &Value) -> String {
    match (data["text"].as_str(), data["base"].as_str()) {
        (Some(t), Some(b)) if b == option => t.to_string(),
        _ => option.to_string(),
    }
}

struct Note;

impl Note {
    fn option(w: &WidgetView) -> String {
        w.opt_str("text").unwrap_or(NOTE_DEFAULT).to_string()
    }
}

impl WidgetImpl for Note {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        let data = w.data.map_or(Value::Null, |d| d.data.clone());
        let text = note_text(&Self::option(w), &data);
        let text = if crate::core::i18n::lang() == "ru" && text == NOTE_DEFAULT && !data["text"].is_string() {
            "Нажмите, чтобы написать заметку".to_owned()
        } else { text };
        let bg = hex_or(w.opt_str("color"), [0xfb, 0xbf, 0x24]);
        rounded_rect(rect, cx.radius, bg);
        let fg = on_color(bg);
        let r = cx.inner(rect);
        let mut chosen = (9.0, cx.fonts.wrap(&text, 9.0, r.w, Weight::Regular));
        for size in [26.0, 22.0, 18.0, 15.0, 13.0, 11.0, 9.0] {
            let lines = cx.fonts.wrap(&text, size, r.w, Weight::Regular);
            let widest = lines.iter().map(|l| cx.fonts.width(l, size, Weight::Regular)).fold(0.0, f32::max);
            if lines.len() as f32 * size * 1.25 <= r.h && widest <= r.w {
                chosen = (size, lines);
                break;
            }
        }
        let (size, lines) = chosen;
        let mut y = r.y + size;
        for l in lines {
            if y > r.bottom() + 2.0 {
                break;
            }
            cx.fonts.draw(&l, r.x, y, size, Weight::Regular, fg);
            y += size * 1.25;
        }
    }

    fn on_tap(&mut self, cx: &mut TapCtx, _rect: Rect, _pos: Vec2) -> Option<Action> {
        let w = cx.view;
        let option = Self::option(w);
        let data = w.data.map_or(Value::Null, |d| d.data.clone());
        textinput::open(textinput::Request {
            page: w.page.to_string(),
            widget: w.widget.id.clone(),
            title: if crate::core::i18n::lang() == "ru" {"Заметка"} else {"Note"}.into(),
            text: if option == NOTE_DEFAULT && !data["text"].is_string() {
                String::new()
            } else { note_text(&option, &data) },
            multiline: true,
            max_len: NOTE_MAX,
            finish: Box::new(move |t| json!({ "text": t, "base": option })),
        });
        None
    }
}

// ---------------------------------------------------------------- checklist

const CL_DEFAULT: [&str; 3] = ["Water the plants", "Stretch", "Inbox zero"];
const CL_MAX_ITEMS: usize = 50;
const CL_MAX_LEN: usize = 120;

/// Option items (a list of strings; default when the option is missing).
fn option_items(w: &WidgetView) -> Vec<String> {
    match w.options().get("items") {
        Some(Value::Array(a)) => a
            .iter()
            .filter_map(|v| v.as_str().map(str::to_string).or_else(|| v.as_f64().map(|n| n.to_string())))
            .collect(),
        _ => CL_DEFAULT.iter().map(|s| s.to_string()).collect(),
    }
}

/// Items to show: the phone-edited list while it is based on the current option list.
pub fn checklist_items(option: &[String], data: &Value) -> Vec<String> {
    let based_on = data["src"].as_array().map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect::<Vec<_>>());
    match (data["items"].as_array(), based_on) {
        (Some(items), Some(src)) if src == option => items.iter().filter_map(|v| v.as_str().map(str::to_string)).collect(),
        _ => option.to_vec(),
    }
}

/// Ticked rows of `data` for today (`daily` unticks everything on a new day).
pub fn checklist_done(data: &Value, today: &str, daily: bool, len: usize) -> Vec<usize> {
    if daily && data["day"].as_str() != Some(today) {
        return Vec::new();
    }
    data["done"]
        .as_array()
        .map(|a| a.iter().filter_map(Value::as_u64).map(|i| i as usize).filter(|i| *i < len).collect())
        .unwrap_or_default()
}

/// The ticks after the list changed from `before` to `after`: a tick follows its text.
pub fn remap_done(before: &[String], done: &[usize], after: &[String]) -> Vec<usize> {
    let mut keep: Vec<usize> = Vec::new();
    for &i in done {
        let Some(text) = before.get(i) else { continue };
        if after.get(i) == Some(text) && !keep.contains(&i) {
            keep.push(i);
        } else if let Some(j) = after.iter().enumerate().position(|(k, t)| t == text && !keep.contains(&k) && after.get(k) != before.get(k)) {
            keep.push(j);
        }
    }
    keep.sort_unstable();
    keep
}

/// Items typed one per line.
pub fn parse_items(text: &str) -> Vec<String> {
    text.lines()
        .map(|l| l.trim().chars().take(CL_MAX_LEN).collect::<String>())
        .filter(|l| !l.is_empty())
        .take(CL_MAX_ITEMS)
        .collect()
}

#[derive(Default)]
struct Checklist {
    doc: LocalDoc,
    /// First visible row when the list is longer than the widget.
    offset: usize,
}

struct ClGeom {
    edit: Rect,
    rows: Vec<Rect>,
    /// How many rows fit; the last slot becomes "+N more" when the list is longer.
    more: Option<Rect>,
}

fn cl_geom(r: Rect, n: usize, offset: usize) -> ClGeom {
    let top = r.y + 22.0;
    let body_h = (r.bottom() - top).max(10.0);
    let row_h = (body_h / n.max(1) as f32).clamp(22.0, 30.0);
    let fit = ((body_h / row_h).floor() as usize).max(1);
    let paged = n > fit;
    let shown = if paged { fit.saturating_sub(1).max(1) } else { n };
    let rows = (0..shown.min(n.saturating_sub(offset)))
        .map(|i| Rect::new(r.x, top + i as f32 * row_h, r.w, row_h))
        .collect();
    let more = paged.then(|| Rect::new(r.x, top + shown as f32 * row_h, r.w, row_h));
    ClGeom { edit: Rect::new(r.right() - 26.0, r.y - 4.0, 30.0, 24.0), rows, more }
}

impl Checklist {
    fn state(&self, w: &WidgetView) -> (Vec<String>, Vec<usize>, Value) {
        let data = self.doc.current(w);
        let option = option_items(w);
        let items = checklist_items(&option, &data);
        let done = checklist_done(&data, &day_key(w.now), w.opt_bool("daily", true), items.len());
        (items, done, data)
    }
}

impl WidgetImpl for Checklist {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        let r = cx.inner(rect);
        let (items, done, _) = self.state(w);
        let title = w.opt_str("title").filter(|t| !t.is_empty()).unwrap_or(if crate::core::i18n::lang() == "ru" {"Сегодня"} else {"Today"});
        let ticked = done.len();
        let g = cl_geom(r, items.len(), self.offset);
        let all = ticked == items.len() && !items.is_empty();
        let head = format!("{ticked} / {}", items.len());
        cx.fonts.draw_aligned(title, r.x, r.y + 12.0, r.w * 0.6, 13.0, Align::Left, Weight::Bold, cx.muted());
        cx.fonts.draw_aligned(&head, r.x, r.y + 12.0, r.w - 28.0, 12.0, Align::Right, Weight::Regular, if all { color([0x4a, 0xde, 0x80]) } else { cx.muted() });
        cx.fonts.draw_icon("✎", g.edit.x + g.edit.w / 2.0, g.edit.y + 10.0, 14.0, cx.muted());
        for (i, row) in g.rows.iter().enumerate() {
            let idx = self.offset + i;
            let is_done = done.contains(&idx);
            let b = Rect::new(row.x, row.y + (row.h - 16.0) / 2.0, 16.0, 16.0);
            rounded_rect(b, 4.0, if is_done { cx.accent() } else { cx.track() });
            if is_done {
                polyline(&[(b.x + 3.5, b.y + 8.5), (b.x + 6.5, b.y + 11.5), (b.x + 12.5, b.y + 4.5)], 2.0, color(cx.pal.bg));
            }
            let col = if is_done { cx.muted() } else { cx.fg() };
            let text_x = b.right() + 8.0;
            cx.fonts.draw_aligned(&items[idx], text_x, row.y + row.h / 2.0 + 5.0, row.right() - text_x, 14.0, Align::Left, Weight::Regular, col);
            if is_done {
                let tw = cx.fonts.width(&items[idx], 14.0, Weight::Regular).min(row.right() - text_x);
                line(text_x, row.y + row.h / 2.0, text_x + tw, row.y + row.h / 2.0, 1.2, cx.muted());
            }
        }
        if let Some(m) = g.more {
            let left = items.len().saturating_sub(self.offset + g.rows.len());
            let text = if left > 0 { format!("+{left} more ›") } else { "‹ back to top".to_string() };
            cx.fonts.draw_aligned(&text, m.x, m.y + m.h / 2.0 + 4.0, m.w, 12.0, Align::Center, Weight::Regular, cx.accent());
        }
        if items.is_empty() {
            cx.fonts.draw_aligned(if crate::core::i18n::lang() == "ru" {"Нажмите на карандаш, чтобы добавить задачи"} else {"Tap the pencil to add items"}, r.x, r.y + r.h / 2.0 + 20.0, r.w, 13.0, Align::Center, Weight::Regular, cx.muted());
        }
    }

    fn on_tap(&mut self, cx: &mut TapCtx, rect: Rect, pos: Vec2) -> Option<Action> {
        let w = cx.view;
        let r = Rect::new(rect.x + 8.0, rect.y + 8.0, rect.w - 16.0, rect.h - 16.0);
        let (items, done, data) = self.state(w);
        let g = cl_geom(r, items.len(), self.offset);
        let option = option_items(w);
        if g.edit.contains(pos.x, pos.y) || (pos.x > r.right() - 30.0 && pos.y < r.y + 22.0) {
            let (day, finish_done) = (day_key(w.now), done.clone());
            let (before, src) = (items.clone(), option);
            textinput::open(textinput::Request {
                page: w.page.to_string(),
                widget: w.widget.id.clone(),
                title: "Checklist items (one per line)".into(),
                text: items.join("\n"),
                multiline: true,
                max_len: 3000,
                finish: Box::new(move |t| {
                    let after = parse_items(&t);
                    let done = remap_done(&before, &finish_done, &after);
                    json!({ "items": after, "src": src, "done": done, "day": day })
                }),
            });
            return None;
        }
        if let Some(m) = g.more {
            if m.contains(pos.x, pos.y) {
                let step = g.rows.len().max(1);
                self.offset = if self.offset + step < items.len() { self.offset + step } else { 0 };
                return None;
            }
        }
        for (i, row) in g.rows.iter().enumerate() {
            if row.contains(pos.x, pos.y) {
                let idx = self.offset + i;
                let mut now_done = done;
                if let Some(p) = now_done.iter().position(|d| *d == idx) {
                    now_done.remove(p);
                } else {
                    now_done.push(idx);
                }
                now_done.sort_unstable();
                let mut doc = data;
                doc["done"] = json!(now_done);
                doc["day"] = json!(day_key(w.now));
                if doc["items"].is_null() {
                    // keep the base so a later option edit still wins
                    doc["src"] = json!(option);
                    doc["items"] = json!(items);
                }
                self.doc.write(cx, doc);
                break;
            }
        }
        None
    }
}

// ---------------------------------------------------------------- counter

/// Counter value for today (`daily` starts from zero on a new day).
pub fn counter_value(data: &Value, today: &str, daily: bool) -> i64 {
    if daily && data["day"].as_str() != Some(today) {
        return 0;
    }
    data["n"].as_i64().unwrap_or(0)
}

#[derive(Default)]
struct Counter {
    doc: LocalDoc,
}

fn counter_layout(r: Rect) -> (Rect, Rect, Rect) {
    let bh = (r.h * 0.3).clamp(26.0, 46.0);
    let gap = 8.0;
    let bw = ((r.w - gap) / 2.0).max(20.0);
    let by = r.bottom() - bh;
    (
        Rect::new(r.right() - 56.0, r.y - 4.0, 60.0, 22.0),
        Rect::new(r.x, by, bw, bh),
        Rect::new(r.x + bw + gap, by, bw, bh),
    )
}

impl WidgetImpl for Counter {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        let r = cx.inner(rect);
        let data = self.doc.current(w);
        let n = counter_value(&data, &day_key(w.now), w.opt_bool("daily", true));
        let tint = hex_or(w.opt_str("color"), [0xa7, 0x8b, 0xfa]);
        let label = w.opt_str("label").filter(|l| !l.is_empty()).unwrap_or(if crate::core::i18n::lang() == "ru" {"Счётчик"} else {"Counter"});
        let (reset, minus, plus) = counter_layout(r);
        let ls = cx.fonts.fit_size(label, 13.0, r.w - 40.0, Weight::Bold).max(9.5);
        cx.fonts.draw_aligned(label, r.x, r.y + 12.0, r.w - 40.0, ls, Align::Left, Weight::Bold, cx.muted());
        cx.fonts.draw_aligned(if crate::core::i18n::lang() == "ru" {"Сброс"} else {"Reset"}, reset.x, r.y + 12.0, reset.w, 11.0, Align::Right, Weight::Regular, cx.muted());
        let text = n.to_string();
        let area_h = (minus.y - r.y - 20.0).max(20.0);
        let size = cx.fonts.fit_size(&text, (area_h * 0.85).clamp(18.0, 70.0), r.w, Weight::Bold);
        cx.fonts.draw_aligned(&text, r.x, r.y + 20.0 + area_h / 2.0 + size * 0.35, r.w, size, Align::Center, Weight::Bold, tint);
        for (b, sign, main) in [(minus, "−", false), (plus, "+", true)] {
            rounded_rect(b, 10.0, if main { tint } else { cx.track() });
            let tc = if main { on_color(tint) } else { cx.fg() };
            cx.fonts.draw_aligned(sign, b.x, b.y + b.h / 2.0 + b.h * 0.18, b.w, b.h * 0.6, Align::Center, Weight::Bold, tc);
        }
    }

    fn on_tap(&mut self, cx: &mut TapCtx, rect: Rect, pos: Vec2) -> Option<Action> {
        let w = cx.view;
        let r = Rect::new(rect.x + 8.0, rect.y + 8.0, rect.w - 16.0, rect.h - 16.0);
        let (reset, minus, plus) = counter_layout(r);
        let step = w.opt_f64("step", 1.0).round().max(1.0) as i64;
        let data = self.doc.current(w);
        let n = counter_value(&data, &day_key(w.now), w.opt_bool("daily", true));
        let next = if plus.contains(pos.x, pos.y) {
            n + step
        } else if minus.contains(pos.x, pos.y) {
            n - step
        } else if reset.contains(pos.x, pos.y) || pos.y < r.y + 20.0 && pos.x > r.right() - 60.0 {
            0
        } else {
            return None;
        };
        self.doc.write(cx, json!({ "n": next, "day": day_key(w.now) }));
        None
    }
}

// ---------------------------------------------------------------- quote

/// Proverbs for the Russian panel.
const QUOTES_RU: [&str; 16] = [
    "Дорогу осилит идущий.",
    "Терпение и труд всё перетрут.",
    "Глаза боятся, а руки делают.",
    "Тише едешь, дальше будешь.",
    "Семь раз отмерь, один раз отрежь.",
    "Капля камень точит.",
    "Утро вечера мудренее.",
    "Век живи, век учись.",
    "Без труда не вытащишь и рыбку из пруда.",
    "Делу время, потехе час.",
    "Повторение — мать учения.",
    "Не ошибается тот, кто ничего не делает.",
    "Лиха беда начало.",
    "Москва не сразу строилась.",
    "Лучше поздно, чем никогда.",
    "Сделал дело, гуляй смело.",
];

pub const QUOTES: [(&str, &str); 24] = [
    ("The best way out is always through.", "Robert Frost"),
    ("Simplicity is the ultimate sophistication.", "Leonardo da Vinci"),
    ("Well begun is half done.", "Aristotle"),
    ("Talk is cheap. Show me the code.", "Linus Torvalds"),
    ("Make it work, make it right, make it fast.", "Kent Beck"),
    ("What stands in the way becomes the way.", "Marcus Aurelius"),
    ("We suffer more often in imagination than in reality.", "Seneca"),
    ("Do what you can, with what you have, where you are.", "Theodore Roosevelt"),
    ("Nothing in life is to be feared, it is only to be understood.", "Marie Curie"),
    ("Imagination is more important than knowledge.", "Albert Einstein"),
    ("Measure twice, cut once.", "Proverb"),
    ("Drop by drop, a lake is formed.", "Proverb"),
    ("A journey of a thousand miles begins with a single step.", "Laozi"),
    ("The only way to do great work is to love what you do.", "Steve Jobs"),
    ("Fall seven times, stand up eight.", "Japanese proverb"),
    ("Quality is not an act, it is a habit.", "Will Durant"),
    ("It always seems impossible until it is done.", "Nelson Mandela"),
    ("Done is better than perfect.", "Sheryl Sandberg"),
    ("Slow is smooth, smooth is fast.", "Proverb"),
    ("Action is the foundational key to all success.", "Pablo Picasso"),
    ("The harder I work, the luckier I get.", "Samuel Goldwyn"),
    ("Stay hungry, stay foolish.", "Stewart Brand"),
    ("Small steps every day.", "Proverb"),
    ("Begin anywhere.", "John Cage"),
];

/// `"text — author"` lines to (text, author); lines without a dash have no author.
pub fn parse_quotes(lines: &[String]) -> Vec<(String, String)> {
    lines
        .iter()
        .map(|l| l.trim())
        .filter(|l| !l.is_empty())
        .map(|l| match l.rfind(" — ") {
            Some(i) if i > 0 => (l[..i].to_string(), l[i + " — ".len()..].to_string()),
            _ => (l.to_string(), String::new()),
        })
        .collect()
}

/// Index of the quote on show (changes every `minutes`; `offset` counts taps).
pub fn quote_index(unix_secs: u64, minutes: u64, offset: usize, len: usize) -> usize {
    ((unix_secs / (minutes.max(1) * 60)) as usize + offset) % len.max(1)
}

#[derive(Default)]
struct Quote {
    offset: usize,
}

impl WidgetImpl for Quote {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        let r = cx.inner(rect);
        let custom: Vec<String> = w
            .options()
            .get("quotes")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
            .unwrap_or_default();
        let mut list = parse_quotes(&custom);
        if list.is_empty() {
            list = if crate::core::i18n::is_ru() {
                QUOTES_RU.iter().map(|q| (q.to_string(), "Пословица".to_string())).collect()
            } else {
                QUOTES.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
            };
        }
        let secs = (crate::core::clock::now_ms() / 1000).max(0) as u64;
        let (text, author) = &list[quote_index(secs, w.opt_f64("minutes", 30.0).max(1.0) as u64, self.offset, list.len())];
        if r.h >= 60.0 {
            cx.fonts.draw("“", r.x, r.y + 30.0, 44.0, Weight::Bold, cx.track());
        }
        // one row has room for the words only
        let author = if r.h < 56.0 { "" } else { author.as_str() };
        let author_h = if author.is_empty() { 0.0 } else { 18.0 };
        let avail = Rect::new(r.x + 4.0, r.y, r.w - 8.0, r.h - author_h);
        let mut size = 22.0;
        let mut lines = cx.fonts.wrap(text, size, avail.w, Weight::Regular);
        for s in [22.0, 19.0, 17.0, 15.0, 13.0, 11.0] {
            size = s;
            lines = cx.fonts.wrap(text, s, avail.w, Weight::Regular);
            let widest = lines.iter().map(|l| cx.fonts.width(l, s, Weight::Regular)).fold(0.0, f32::max);
            if lines.len() as f32 * s * 1.25 <= avail.h && widest <= avail.w {
                break;
            }
        }
        let block = lines.len() as f32 * size * 1.25;
        let mut y = avail.y + ((avail.h - block) / 2.0).max(0.0) + size;
        for l in &lines {
            cx.fonts.draw(l, avail.x, y, size, Weight::Regular, cx.fg());
            y += size * 1.25;
        }
        if !author.is_empty() {
            cx.fonts.draw_aligned(&format!("— {author}"), r.x, r.bottom() - 3.0, r.w, 13.0, Align::Right, Weight::Regular, cx.muted());
        }
    }

    fn on_tap(&mut self, _cx: &mut TapCtx, _rect: Rect, _pos: Vec2) -> Option<Action> {
        self.offset += 1;
        None
    }
}

// ---------------------------------------------------------------- label

struct Label;

impl WidgetImpl for Label {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        let r = cx.inner(rect);
        let text = w.opt_str("text").unwrap_or("");
        let size = (r.h * 0.62).clamp(14.0, 60.0);
        cx.fonts.draw_fit(text, r.x + 2.0, r.y + r.h / 2.0 + size * 0.34, size, r.w - 4.0, 0.0, Weight::Bold, cx.fg());
    }
}

// ---------------------------------------------------------------- breathe

/// Phases `(name, seconds)` of a breathing pattern.
pub fn pattern(name: &str) -> Vec<(&'static str, f64)> {
    match name {
        "relax" => vec![("Inhale", 4.0), ("Hold", 7.0), ("Exhale", 8.0)],
        "calm" => vec![("Inhale", 5.0), ("Exhale", 5.0)],
        _ => vec![("Inhale", 4.0), ("Hold", 4.0), ("Exhale", 4.0), ("Hold", 4.0)],
    }
}

/// `(phase name, seconds left in the phase, ball scale 0.45..1)` after `t` seconds.
pub fn breathe_at(phases: &[(&'static str, f64)], t: f64) -> (&'static str, f64, f64) {
    let cycle: f64 = phases.iter().map(|p| p.1).sum();
    let mut t = t.rem_euclid(cycle);
    let mut prev_scale = 0.45;
    for (name, secs) in phases {
        if t < *secs {
            let k = t / secs;
            let e = k * k * (3.0 - 2.0 * k);
            let scale = match *name {
                "Inhale" => 0.45 + 0.55 * e,
                "Exhale" => 1.0 - 0.55 * e,
                _ => prev_scale,
            };
            return (name, secs - t, scale);
        }
        t -= secs;
        prev_scale = match *name {
            "Inhale" => 1.0,
            "Exhale" => 0.45,
            _ => prev_scale,
        };
    }
    (phases[0].0, phases[0].1, 0.45)
}

#[derive(Default)]
struct Breathe {
    start: Option<f64>,
}

impl WidgetImpl for Breathe {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        let r = cx.inner(rect);
        let phases = pattern(w.opt_str("pattern").unwrap_or("box"));
        let (word, count, scale) = match self.start {
            Some(s) => {
                pace::want(30.0);
                let (n, left, sc) = breathe_at(&phases, w.time - s);
                (n.to_string(), format!("{}", left.ceil() as i64), sc)
            }
            None => ("Tap to start".to_string(), String::new(), 0.45),
        };
        let max_r = r.w.min(r.h) / 2.0;
        let (mx, my) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
        circle(mx, my, max_r, cx.track());
        let ball: Color = cx.accent();
        circle(mx, my, max_r * scale as f32, Color::new(ball.r, ball.g, ball.b, 0.55));
        let size = (max_r * 0.3).clamp(12.0, 26.0);
        cx.fonts.draw_fit(&word, mx, my + if count.is_empty() { size * 0.35 } else { -2.0 }, size, r.w, 0.5, Weight::Bold, cx.fg());
        if !count.is_empty() {
            cx.fonts.draw_aligned(&count, r.x, my + size * 1.2, r.w, size * 1.1, Align::Center, Weight::Regular, cx.fg());
        }
    }

    fn on_tap(&mut self, cx: &mut TapCtx, _rect: Rect, _pos: Vec2) -> Option<Action> {
        self.start = match self.start {
            Some(_) => None,
            None => Some(cx.view.time),
        };
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn note_data_wins_only_while_its_base_matches() {
        let d = json!({"text": "phone edit", "base": "orig"});
        assert_eq!(note_text("orig", &d), "phone edit");
        assert_eq!(note_text("changed in editor", &d), "changed in editor");
        assert_eq!(note_text("orig", &Value::Null), "orig");
    }

    #[test]
    fn checklist_items_and_ticks() {
        let opt = s(&["a", "b", "c"]);
        let d = json!({"items": ["a", "x"], "src": ["a", "b", "c"], "done": [0, 1, 7], "day": "2026-12-18"});
        assert_eq!(checklist_items(&opt, &d), s(&["a", "x"]));
        assert_eq!(checklist_items(&s(&["other"]), &d), s(&["other"]), "option edited in the editor wins");
        assert_eq!(checklist_done(&d, "2026-12-18", true, 2), vec![0, 1]);
        assert!(checklist_done(&d, "2026-12-19", true, 2).is_empty(), "daily reset");
        assert_eq!(checklist_done(&d, "2026-12-19", false, 2), vec![0, 1], "no daily reset");
    }

    #[test]
    fn ticks_follow_their_text_when_rows_move() {
        let before = s(&["a", "b", "c"]);
        let after = s(&["b", "c", "d"]);
        assert_eq!(remap_done(&before, &[1, 2], &after), vec![0, 1]);
        assert_eq!(remap_done(&before, &[0], &after), Vec::<usize>::new(), "removed item loses its tick");
        assert_eq!(remap_done(&before, &[0, 2], &before), vec![0, 2]);
        let dup_before = s(&["x", "x"]);
        assert_eq!(remap_done(&dup_before, &[0, 1], &dup_before), vec![0, 1]);
    }

    #[test]
    fn items_are_parsed_one_per_line() {
        assert_eq!(parse_items("  a \n\n b\n"), s(&["a", "b"]));
        assert_eq!(parse_items(&"x\n".repeat(80)).len(), CL_MAX_ITEMS);
        assert_eq!(parse_items(&"y".repeat(500))[0].chars().count(), CL_MAX_LEN);
    }

    #[test]
    fn counter_resets_daily() {
        let d = json!({"n": 7, "day": "2026-12-18"});
        assert_eq!(counter_value(&d, "2026-12-18", true), 7);
        assert_eq!(counter_value(&d, "2026-12-19", true), 0);
        assert_eq!(counter_value(&d, "2026-12-19", false), 7);
        assert_eq!(counter_value(&Value::Null, "x", true), 0);
    }

    #[test]
    fn quotes_parse_and_rotate() {
        let q = parse_quotes(&s(&["Be kind — Someone", "no author", "", "a — b — c"]));
        assert_eq!(q[0], ("Be kind".into(), "Someone".into()));
        assert_eq!(q[1], ("no author".into(), String::new()));
        assert_eq!(q[2], ("a — b".into(), "c".into()));
        assert_eq!(q.len(), 3);
        assert_eq!(quote_index(0, 30, 0, 5), 0);
        assert_eq!(quote_index(1800, 30, 0, 5), 1);
        assert_eq!(quote_index(1800, 30, 4, 5), 0);
        assert_eq!(quote_index(10, 0, 0, 0), 0);
    }

    #[test]
    fn breathing_cycle() {
        let p = pattern("box");
        assert_eq!(breathe_at(&p, 0.0).0, "Inhale");
        let (n, left, sc) = breathe_at(&p, 2.0);
        assert_eq!(n, "Inhale");
        assert!((left - 2.0).abs() < 1e-9 && sc > 0.6 && sc < 0.9);
        assert_eq!(breathe_at(&p, 5.0), ("Hold", 3.0, 1.0));
        assert_eq!(breathe_at(&p, 9.0).0, "Exhale");
        assert_eq!(breathe_at(&p, 13.0), ("Hold", 3.0, 0.45));
        assert_eq!(breathe_at(&p, 16.5).0, "Inhale", "cycle repeats");
        assert_eq!(pattern("relax").len(), 3);
        assert_eq!(pattern("calm").len(), 2);
    }

    // ---- tap behaviour (no GL needed)
    use crate::core::model::{ClockTime, Histories, Palette};
    use rustbox_protocol::{Theme, Widget};
    use std::collections::HashMap;

    fn with_view<R>(kind: &str, options: Value, f: impl FnOnce(&WidgetView) -> R) -> R {
        let theme = Theme::default();
        let (feeds, hist) = (HashMap::new(), Histories::default());
        let widget = Widget { id: "w1".into(), kind: kind.into(), options: options.as_object().cloned().unwrap_or_default(), ..Widget::default() };
        let view = WidgetView {
            page: "home",
            widget: &widget,
            state: None,
            feeds: &feeds,
            data: None,
            theme: &theme,
            pal: Palette::from_theme(&theme),
            history: &hist,
            now: ClockTime { year: 2026, month: 12, day: 18, weekday: 4, hour: 10, minute: 0, second: 0 },
            time: 5.0,
        };
        f(&view)
    }

    #[test]
    fn counter_taps_accumulate_before_the_agent_echoes() {
        with_view("counter", json!({"step": 5}), |view| {
            let mut c = Counter::default();
            let rect = Rect::new(0.0, 0.0, 200.0, 150.0);
            let r = Rect::new(8.0, 8.0, 184.0, 134.0);
            let (_, minus, plus) = counter_layout(r);
            let mut cx = TapCtx::new(view);
            c.on_tap(&mut cx, rect, Vec2::new(plus.x + 3.0, plus.y + 3.0));
            c.on_tap(&mut cx, rect, Vec2::new(plus.x + 3.0, plus.y + 3.0));
            c.on_tap(&mut cx, rect, Vec2::new(minus.x + 3.0, minus.y + 3.0));
            assert_eq!(cx.data_write.as_ref().unwrap()["n"], 5, "+5 +5 -5");
            assert_eq!(cx.data_write.as_ref().unwrap()["day"], "2026-12-18");
            c.on_tap(&mut cx, rect, Vec2::new(r.right() - 10.0, r.y + 4.0));
            assert_eq!(cx.data_write.unwrap()["n"], 0, "reset");
        });
    }

    #[test]
    fn checklist_tap_toggles_rows_and_edit_opens_the_editor() {
        with_view("checklist", json!({"items": ["a", "b", "c"]}), |view| {
            let mut c = Checklist::default();
            let rect = Rect::new(0.0, 0.0, 240.0, 200.0);
            let r = Rect::new(8.0, 8.0, 224.0, 184.0);
            let g = cl_geom(r, 3, 0);
            let mut cx = TapCtx::new(view);
            c.on_tap(&mut cx, rect, Vec2::new(g.rows[1].x + 5.0, g.rows[1].y + 5.0));
            c.on_tap(&mut cx, rect, Vec2::new(g.rows[2].x + 5.0, g.rows[2].y + 5.0));
            assert_eq!(cx.data_write.as_ref().unwrap()["done"], json!([1, 2]));
            c.on_tap(&mut cx, rect, Vec2::new(g.rows[1].x + 5.0, g.rows[1].y + 5.0));
            assert_eq!(cx.data_write.as_ref().unwrap()["done"], json!([2]));
            assert!(!textinput::is_open());
            c.on_tap(&mut cx, rect, Vec2::new(g.edit.x + 5.0, g.edit.y + 5.0));
            assert!(textinput::is_open());
            textinput::close();
        });
    }

    #[test]
    fn note_tap_opens_the_editor_with_the_current_text() {
        with_view("note", json!({"text": "hello"}), |view| {
            let mut cx = TapCtx::new(view);
            Note.on_tap(&mut cx, Rect::new(0.0, 0.0, 100.0, 100.0), Vec2::new(5.0, 5.0));
            assert!(textinput::is_open());
            textinput::close();
            assert!(!textinput::is_open());
        });
    }
}
