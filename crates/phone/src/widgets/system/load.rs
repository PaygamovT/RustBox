//! The full-screen page behind a tapped processor or memory widget: how busy the PC is and which
//! programs cause it. The PC counts its processes only while somebody looks: the shell asks for
//! [`FEED`] whenever [`frame`] says so, that is while the page is open.

#![allow(clippy::missing_const_for_thread_local)] // reported even for the `const` initializer

use std::cell::RefCell;
use std::collections::HashMap;

use macroquad::prelude::{get_time, Color};
use rustbox_protocol::{FeedEvent, State};

use super::metrics::{self, Metric, Src};
use super::procs::{fmt_mem, parse_groups, sorted, Group, Sort};
use super::util::leveled;
use crate::core::history::HISTORY_LEN;
use crate::core::i18n::is_ru;
use crate::core::layout::{Insets, Rect};
use crate::core::model::{Histories, Palette, Rgb};
use crate::ui::shapes::{color, rounded_rect, sparkline, with_alpha};
use crate::ui::sheet::{cross, Sheet};
use crate::ui::style;
use crate::ui::text::{Fonts, Weight};
use crate::widgets::WidgetView;

/// The processes of the PC.
pub const FEED: &str = "sys-procs";
/// Seconds between two requests. A quiet panel draws once a second, so it is every second time.
const ASK_EVERY: f64 = 1.9;
/// The PC sends the first so many programs by load and by memory; further down the list has gaps.
const LISTED: usize = 24;
/// Without a list after this many seconds the page says why.
const PATIENCE: f64 = 8.0;
const GAP: f32 = 6.0;

/// What the page shows, from the shell.
#[derive(Clone, Copy)]
pub struct Pc<'a> {
    pub state: Option<&'a State>,
    pub feeds: &'a HashMap<String, FeedEvent>,
    pub hist: &'a Histories,
}

struct Session {
    what: Sort,
    sheet: Sheet,
    asked: f64,
    /// The list that was there when the page opened: it may be from long ago.
    old: Option<(u64, i64)>,
    /// The switch between processor and memory.
    tabs: [(Rect, Sort); 2],
}

thread_local! {
    static SESSION: RefCell<Option<Session>> = const { RefCell::new(None) };
}

/// The page that explains a metric.
pub fn behind(m: Metric) -> Option<Sort> {
    match m {
        Metric::Cpu | Metric::CpuTemp | Metric::CpuPower => Some(Sort::Cpu),
        Metric::Ram | Metric::Swap => Some(Sort::Mem),
        _ => None,
    }
}

/// Open the page out of a widget.
pub fn open(view: &WidgetView, what: Sort, from: Rect) {
    let nowhere = Rect::new(0.0, 0.0, 0.0, 0.0);
    SESSION.with(|s| {
        *s.borrow_mut() = Some(Session {
            what,
            sheet: Sheet::new(from, view.time),
            asked: f64::NEG_INFINITY,
            old: view.feed(FEED).map(|f| (f.rev, f.t)),
            tabs: [(nowhere, Sort::Cpu), (nowhere, Sort::Mem)],
        });
    });
}

pub fn is_open() -> bool {
    SESSION.with(|s| s.borrow().is_some())
}

/// Where the parts go, before scrolling the list.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Layout {
    /// How busy it is.
    now: Rect,
    /// The card with the list.
    card: Rect,
    /// The rows inside the card.
    rows: Rect,
    row_h: f32,
    /// Text scale.
    scale: f32,
}

fn layout(w: f32, h: f32, insets: Insets) -> Layout {
    let area = Rect::new(
        insets.left + GAP,
        insets.top + GAP,
        w - insets.left - insets.right - 2.0 * GAP,
        h - insets.top - insets.bottom - 2.0 * GAP,
    );
    let wide = w > h;
    let scale = if wide { (h / 392.0).min(w / 873.0) } else { w / 390.0 }.clamp(0.8, 1.7);
    let (now, card) = if wide {
        let left = (area.w * 0.27).clamp(170.0 * scale, 250.0 * scale);
        let x = area.x + left + GAP;
        (Rect::new(area.x, area.y, left, area.h), Rect::new(x, area.y, area.right() - x, area.h))
    } else {
        let top = (area.h * 0.34).clamp(210.0 * scale, 300.0 * scale);
        let y = area.y + top + GAP;
        (Rect::new(area.x, area.y, area.w, top), Rect::new(area.x, y, area.w, area.bottom() - y))
    };
    let head = 44.0 * scale;
    let pad = 12.0 * scale;
    // whole rows only
    let room = card.h - head - 6.0 * scale;
    let count = (room / (30.0 * scale)).floor().max(1.0);
    Layout {
        now,
        card,
        rows: Rect::new(card.x + pad, card.y + head, card.w - 2.0 * pad, room),
        row_h: room / count,
        scale,
    }
}

/// One line of the list.
#[derive(Debug, Clone, PartialEq)]
struct Row {
    title: String,
    count: u64,
    /// Length of the bar, `0..=1`.
    bar: f32,
    value: String,
    note: String,
}

/// The lines for `what`, the biggest first. `ram_mb` is the whole memory of the PC.
fn rows(groups: &[Group], what: Sort, ram_mb: f64, ru: bool) -> Vec<Row> {
    let mem = |mb: f64| {
        let t = fmt_mem(mb);
        if ru { t.replace("GB", "ГБ").replace("MB", "МБ") } else { t }
    };
    let list: Vec<&Group> = sorted(groups, what).into_iter().take(LISTED).collect();
    let size = |g: &Group| if what == Sort::Cpu { g.cpu } else { g.mem_mb };
    // the longest bar belongs to the biggest one, unless even that is nothing much
    let little = if what == Sort::Cpu { 10.0 } else { ram_mb * 0.05 };
    let most = list.first().map_or(0.0, |g| size(g)).max(little).max(0.1);
    list.into_iter()
        .map(|g| {
            let (value, note) = match what {
                Sort::Cpu => (format!("{:.1}%", g.cpu), mem(g.mem_mb)),
                Sort::Mem if ram_mb > 0.0 => (mem(g.mem_mb), format!("{:.0}%", g.mem_mb / ram_mb * 100.0)),
                Sort::Mem => (mem(g.mem_mb), String::new()),
            };
            Row { title: g.title.clone(), count: g.count, bar: (size(g) / most).clamp(0.0, 1.0) as f32, value, note }
        })
        .collect()
}

/// What to say instead of the list.
fn excuse(feed: Option<&FeedEvent>, waited: f64, ru: bool) -> Option<&'static str> {
    match feed {
        Some(f) if f.ok => None,
        None if waited < PATIENCE => Some(if ru { "Считаю процессы…" } else { "Counting processes…" }),
        _ => Some(if ru { "ПК не прислал список. Обновите RustBox на компьютере." } else { "The PC sent no list. Update RustBox on the computer." }),
    }
}

/// Text lines next to the big number: `(text, important)`.
fn facts(what: Sort, s: &Src, total: Option<u64>, ru: bool) -> Vec<(String, bool)> {
    let mut v = Vec::new();
    let Some(st) = s.state else { return v };
    let gb = |b: f64| metrics::gb_text(b);
    match what {
        Sort::Cpu => {
            if let Some(name) = s.x.and_then(|x| x["cpu"]["name"].as_str()).map(metrics::cpu_model).filter(|n| !n.is_empty()) {
                v.push((name, true));
            }
            let mut line = Vec::new();
            if !st.cpu.cores.is_empty() {
                line.push(if ru { format!("Потоков: {}", st.cpu.cores.len()) } else { format!("{} threads", st.cpu.cores.len()) });
            }
            if let Some(mhz) = st.cpu.freq_mhz.filter(|m| *m > 0) {
                line.push(format!("{:.1} {}", mhz as f64 / 1000.0, if ru { "ГГц" } else { "GHz" }));
            }
            let sensors = s.x.map(|x| (x["cpu"]["temp"].as_f64(), x["cpu"]["power"].as_f64()));
            if let Some(t) = sensors.and_then(|p| p.0) {
                line.push(format!("{t:.0}°C"));
            }
            if let Some(p) = sensors.and_then(|p| p.1) {
                line.push(format!("{p:.0} {}", if ru { "Вт" } else { "W" }));
            }
            if !line.is_empty() {
                v.push((line.join(" · "), false));
            }
        }
        Sort::Mem => {
            let (used, all) = (st.ram.used as f64, st.ram.total as f64);
            v.push((if ru { format!("Занято {} из {} ГБ", gb(used), gb(all)) } else { format!("{} of {} GB used", gb(used), gb(all)) }, true));
            let free = gb((all - used).max(0.0));
            v.push((if ru { format!("Свободно {free} ГБ") } else { format!("{free} GB free") }, false));
            let swap = s.x.map(|x| (x["swap"]["used"].as_f64().unwrap_or(0.0), x["swap"]["total"].as_f64().unwrap_or(0.0)));
            if let Some((used, all)) = swap.filter(|p| p.1 > 0.0) {
                let (used, all) = (gb(used), gb(all));
                v.push((if ru { format!("Файл подкачки {used} из {all} ГБ") } else { format!("Swap {used} of {all} GB") }, false));
            }
        }
    }
    if let Some(n) = total {
        v.push((if ru { format!("Процессов: {n}") } else { format!("{n} processes") }, false));
    }
    v
}

/// Draws with the page's text scale.
struct Pen<'a> {
    fonts: &'a Fonts,
    pal: Palette,
    s: f32,
    tint: Rgb,
    ru: bool,
}

impl Pen<'_> {
    fn fg(&self) -> Color {
        color(self.pal.fg)
    }
    fn muted(&self) -> Color {
        color(self.pal.muted())
    }
    fn track(&self) -> Color {
        with_alpha(self.pal.fg, 0.10)
    }
    /// Text of at most `w`, shrunk when it is longer.
    #[allow(clippy::too_many_arguments)]
    fn text(&self, text: &str, x: f32, y: f32, size: f32, w: f32, anchor: f32, weight: Weight, col: Color) {
        self.fonts.draw_fit(text, x, y, size * self.s, w, anchor, weight, col);
    }

    fn now(&self, r: Rect, what: Sort, src: &Src, total: Option<u64>) {
        let s = self.s;
        let (x, w) = (r.x + 6.0 * s, r.w - 18.0 * s);
        // on an upright screen the facts stand next to the number, not below it
        let beside = r.w > r.h;
        let (facts_x, facts_w) = if beside { (x + w * 0.42, w * 0.58) } else { (x, w) };
        let metric = if what == Sort::Cpu { Metric::Cpu } else { Metric::Ram };
        let name = match (what, self.ru) {
            (Sort::Cpu, true) => "Процессор",
            (Sort::Cpu, false) => "Processor",
            (Sort::Mem, true) => "Память",
            (Sort::Mem, false) => "Memory",
        };
        self.text(name, x, r.y + 20.0 * s, 17.0, w, 0.0, Weight::Bold, color(self.tint));
        let reading = metrics::reading(metric, src, true);
        let load = reading.pct.map_or("—".into(), |p| format!("{p:.0}%"));
        self.text(&load, x, r.y + 76.0 * s, 58.0, if beside { w * 0.4 } else { w }, 0.0, Weight::Bold, leveled(self.fg(), metrics::level(metric, &reading)));
        let mut y = r.y + if beside { 20.0 } else { 100.0 } * s;
        for (text, important) in facts(what, src, total, self.ru) {
            let (size, weight, col) = if important { (15.0, Weight::Bold, self.fg()) } else { (13.0, Weight::Regular, self.muted()) };
            self.text(&text, facts_x, y, size, facts_w, 0.0, weight, col);
            y += (size + 6.0) * s;
        }
        if beside {
            y = r.y + 90.0 * s;
        }
        // the last minute fills the rest
        let caption = 16.0 * s;
        let plot = Rect::new(x, y, w, r.bottom() - 4.0 * s - caption - y);
        if plot.h < 24.0 * s {
            return;
        }
        let cores = src.state.map(|st| st.cpu.cores.as_slice()).unwrap_or_default();
        let plot = if what == Sort::Cpu && (2..=64).contains(&cores.len()) && plot.h > 80.0 * s {
            let bars = Rect::new(plot.x, plot.y, plot.w, 34.0 * s);
            self.cores(bars, cores);
            Rect::new(plot.x, bars.bottom() + 10.0 * s, plot.w, plot.bottom() - bars.bottom() - 10.0 * s)
        } else {
            plot
        };
        let (points, _) = metrics::series(metric, src, 0.0);
        rounded_rect(Rect::new(plot.x, plot.bottom() - 1.0, plot.w, 1.0), 0.0, self.track());
        style::sparkline_fill(plot, &points, HISTORY_LEN, self.tint);
        sparkline(plot, &points, HISTORY_LEN, 1.8 * s, color(self.tint));
        self.text(if self.ru { "за последнюю минуту" } else { "the last minute" }, x, plot.bottom() + 14.0 * s, 11.0, w, 0.0, Weight::Regular, self.muted());
    }

    /// A bar for every thread of the processor.
    fn cores(&self, r: Rect, cores: &[f64]) {
        let step = r.w / cores.len() as f32;
        let gap = (step * 0.28).clamp(1.0, 5.0 * self.s);
        for (i, load) in cores.iter().enumerate() {
            let slot = Rect::new(r.x + i as f32 * step, r.y, step - gap, r.h);
            let radius = (slot.w / 2.0).min(3.0 * self.s);
            rounded_rect(slot, radius, self.track());
            let h = (slot.h * (load / 100.0).clamp(0.0, 1.0) as f32).max(2.0);
            rounded_rect(Rect::new(slot.x, slot.bottom() - h, slot.w, h), radius.min(h / 2.0), color(self.tint));
        }
    }

    /// Title, the switch and the cross; returns what a finger can hit.
    fn head(&self, card: Rect, what: Sort) -> [(Rect, Sort); 2] {
        let s = self.s;
        let mid = card.y + 23.0 * s;
        cross(card.right() - 20.0 * s, mid, s, &self.pal);
        let tab = (card.w * 0.17).clamp(58.0 * s, 104.0 * s);
        let names = if self.ru { ["Процессор", "Память"] } else { ["Processor", "Memory"] };
        let x = card.right() - 42.0 * s - 2.0 * tab;
        let track = Rect::new(x, mid - 14.0 * s, 2.0 * tab, 28.0 * s);
        rounded_rect(track, track.h / 2.0, self.track());
        let tabs = [(0, Sort::Cpu), (1, Sort::Mem)].map(|(i, sort)| {
            let r = Rect::new(x + i as f32 * tab, track.y, tab, track.h);
            let on = sort == what;
            if on {
                rounded_rect(r, r.h / 2.0, color(self.tint));
            }
            let col = if on { color(self.pal.bg) } else { self.muted() };
            self.text(names[i], r.x + tab / 2.0, mid + 4.6 * s, 13.0, tab - 14.0 * s, 0.5, Weight::Bold, col);
            // a little larger for the finger
            (Rect::new(r.x, card.y, r.w, 46.0 * s), sort)
        });
        let title = match (what, self.ru) {
            (Sort::Cpu, true) => "Что нагружает процессор",
            (Sort::Cpu, false) => "What keeps it busy",
            (Sort::Mem, true) => "Что занимает память",
            (Sort::Mem, false) => "What takes the memory",
        };
        let left = card.x + 12.0 * s;
        self.text(title, left, mid + 5.6 * s, 16.0, x - left - 10.0 * s, 0.0, Weight::Bold, self.fg());
        tabs
    }

    fn row(&self, r: Rect, row: &Row, alpha: f32) {
        let s = self.s;
        let fade = |c: Color| Color { a: c.a * alpha, ..c };
        let base = r.y + r.h / 2.0 + 5.2 * s;
        let (note_w, value_w) = (r.w * 0.13, r.w * 0.15);
        let name_w = r.w * 0.38;
        let count = if row.count > 1 { format!("×{}", row.count) } else { String::new() };
        let count_w = if count.is_empty() { 0.0 } else { self.fonts.width(&count, 12.0 * s, Weight::Regular) + 6.0 * s };
        let size = self.fonts.fit_size(&row.title, 15.0 * s, name_w - count_w, Weight::Regular).max(12.0 * s);
        let title = self.fonts.ellipsize(&row.title, size, name_w - count_w, Weight::Regular);
        self.fonts.draw(&title, r.x, base, size, Weight::Regular, fade(self.fg()));
        if !count.is_empty() {
            let x = r.x + self.fonts.width(&title, size, Weight::Regular) + 6.0 * s;
            self.fonts.draw(&count, x, base, 12.0 * s, Weight::Regular, fade(self.muted()));
        }
        let x = r.x + name_w + 10.0 * s;
        let bar = Rect::new(x, r.y + r.h / 2.0 - 3.0 * s, r.right() - note_w - value_w - 8.0 * s - x, 6.0 * s);
        rounded_rect(bar, bar.h / 2.0, fade(self.track()));
        if row.bar > 0.004 {
            rounded_rect(Rect::new(bar.x, bar.y, (bar.w * row.bar).max(bar.h), bar.h), bar.h / 2.0, fade(color(self.tint)));
        }
        self.text(&row.value, r.right() - note_w, base, 15.0, value_w, 1.0, Weight::Bold, fade(self.fg()));
        self.text(&row.note, r.right(), base, 13.0, note_w - 8.0 * s, 1.0, Weight::Regular, fade(self.muted()));
    }
}

/// Draw the page and handle its touches; `true` when the shell should ask the PC for [`FEED`].
pub fn frame(fonts: &Fonts, pal: Palette, radius: f32, pc: Pc, screen: (f32, f32), insets: Insets) -> bool {
    let now = get_time();
    let (mut done, mut ask) = (false, false);
    SESSION.with(|cell| {
        let mut slot = cell.borrow_mut();
        let Some(sess) = slot.as_mut() else { return };
        let ru = is_ru();
        let l = layout(screen.0, screen.1, insets);
        let feed = pc.feeds.get(FEED);
        let data = feed.filter(|f| f.ok).map(|f| &f.data);
        let ram_mb = pc.state.map_or(0.0, |s| s.ram.total as f64 / 1048576.0);
        let list = data.map(|d| rows(&parse_groups(d), sess.what, ram_mb, ru)).unwrap_or_default();

        let most = (list.len() as f32 * l.row_h - l.rows.h).max(0.0);
        if let Some((x, y)) = sess.sheet.touch(now, most) {
            match sess.tabs.iter().find(|(r, _)| r.contains(x, y)) {
                Some((_, what)) => sess.what = *what,
                None => sess.sheet.close(now),
            }
        }
        if now - sess.asked >= ASK_EVERY {
            sess.asked = now;
            ask = true;
        }

        let x = pc.feeds.get("sys-x").filter(|f| f.ok).map(|f| &f.data);
        let src = Src { state: pc.state, x, hist: pc.hist };
        let what = sess.what;
        let tint = style::label_rgb(if what == Sort::Cpu { "CPU" } else { "RAM" }).unwrap_or(pal.accent);
        let pen = Pen { fonts, pal, s: l.scale, tint, ru };
        // the numbers of the last visit stay pale until the first new ones arrive
        let old = sess.old.is_some() && sess.old == feed.map(|f| (f.rev, f.t));
        let waited = sess.sheet.age(now);
        let mut tabs = sess.tabs;
        done = !sess.sheet.draw(now, screen, &pal, || {
            pen.now(l.now, what, &src, data.and_then(|d| d["total"].as_u64()));
            style::card(l.card, radius, &pal);
            tabs = pen.head(l.card, what);
            if let Some(text) = excuse(feed, waited, ru) {
                pen.text(text, l.rows.x + l.rows.w / 2.0, l.rows.y + l.rows.h / 2.0, 15.0, l.rows.w, 0.5, Weight::Regular, pen.muted());
            }
        });
        if !done && !list.is_empty() {
            sess.sheet.draw_part(now, screen, l.rows, || {
                for (i, row) in list.iter().enumerate() {
                    let r = sess.sheet.scrolled(Rect::new(l.rows.x, l.rows.y + i as f32 * l.row_h, l.rows.w, l.row_h));
                    if r.bottom() > l.rows.y && r.y < l.rows.bottom() {
                        pen.row(r, row, if old { 0.45 } else { 1.0 });
                    }
                }
            });
        }
        sess.tabs = tabs;
    });
    if done {
        SESSION.with(|s| *s.borrow_mut() = None);
    }
    ask && !done
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustbox_protocol::{Cpu, Ram};
    use serde_json::json;

    const GB: u64 = 1 << 30;

    fn groups() -> Vec<Group> {
        parse_groups(&json!({ "total": 231, "groups": [
            { "name": "chrome", "title": "Google Chrome", "cpu": 12.4, "mem_mb": 1843.2, "count": 14 },
            { "name": "claude", "title": "Claude", "cpu": 3.1, "mem_mb": 2457.6, "count": 9 },
            { "name": "system", "title": "System", "cpu": 0.0, "mem_mb": 0.1, "count": 1 },
        ]}))
    }

    #[test]
    fn the_biggest_comes_first_with_its_share() {
        let cpu = rows(&groups(), Sort::Cpu, 12288.0, true);
        assert_eq!((cpu[0].title.as_str(), cpu[0].count, cpu[0].bar), ("Google Chrome", 14, 1.0));
        assert_eq!((cpu[0].value.as_str(), cpu[0].note.as_str()), ("12.4%", "1.8 ГБ"));
        assert!((cpu[1].bar - 0.25).abs() < 0.01);
        assert_eq!(cpu[2].bar, 0.0);
        let mem = rows(&groups(), Sort::Mem, 12288.0, false);
        assert_eq!((mem[0].title.as_str(), mem[0].value.as_str(), mem[0].note.as_str()), ("Claude", "2.4 GB", "20%"));
        assert_eq!(rows(&groups(), Sort::Mem, 0.0, false)[0].note, "", "no share without the PC's memory");
        // on an idle PC the bars stay short
        let idle = parse_groups(&json!({ "groups": [{ "name": "a", "title": "A", "cpu": 0.5, "mem_mb": 10.0 }] }));
        assert_eq!(rows(&idle, Sort::Cpu, 0.0, true)[0].bar, 0.05);
        assert!(rows(&[], Sort::Cpu, 0.0, true).is_empty());
    }

    #[test]
    fn metrics_with_a_page() {
        assert_eq!(behind(Metric::Cpu), Some(Sort::Cpu));
        assert_eq!(behind(Metric::CpuTemp), Some(Sort::Cpu));
        assert_eq!(behind(Metric::Ram), Some(Sort::Mem));
        assert_eq!(behind(Metric::Net), None);
    }

    #[test]
    fn it_explains_a_missing_list() {
        let feed = |ok| FeedEvent { id: FEED.into(), rev: 1, t: 1, ok, error: None, data: json!({}) };
        assert_eq!(excuse(Some(&feed(true)), 60.0, true), None);
        assert_eq!(excuse(None, 1.0, true), Some("Считаю процессы…"));
        assert!(excuse(None, 60.0, false).unwrap().contains("Update RustBox"));
        assert!(excuse(Some(&feed(false)), 1.0, false).unwrap().contains("Update RustBox"));
    }

    #[test]
    fn facts_say_what_is_known() {
        let state = State {
            cpu: Cpu { total: 14.0, cores: vec![0.0; 12], freq_mhz: Some(2100), temp_c: None },
            ram: Ram { used: 7 * GB, total: 11 * GB, percent: 63.6 },
            ..State::default()
        };
        let x = json!({ "cpu": { "name": "AMD Ryzen 5 5500U with Radeon Graphics", "temp": 61.0 }, "swap": { "used": 4 * GB, "total": 14 * GB } });
        let hist = Histories::default();
        let texts = |what, x, ru| facts(what, &Src { state: Some(&state), x, hist: &hist }, Some(231), ru).into_iter().map(|f| f.0).collect::<Vec<_>>();
        assert_eq!(texts(Sort::Cpu, Some(&x), true), ["Ryzen 5 5500U", "Потоков: 12 · 2.1 ГГц · 61°C", "Процессов: 231"]);
        assert_eq!(texts(Sort::Mem, Some(&x), true), ["Занято 7.0 из 11 ГБ", "Свободно 4.0 ГБ", "Файл подкачки 4.0 из 14 ГБ", "Процессов: 231"]);
        assert_eq!(texts(Sort::Mem, None, false), ["7.0 of 11 GB used", "4.0 GB free", "231 processes"]);
        assert!(facts(Sort::Cpu, &Src { state: None, x: None, hist: &hist }, None, true).is_empty());
    }

    #[test]
    fn parts_fit_the_screen_without_overlap() {
        let phone = Insets { left: 32.0, right: 32.0, top: 4.0, bottom: 4.0 };
        for (w, h) in [(873.0, 393.0), (780.0, 360.0), (1280.0, 800.0), (393.0, 873.0)] {
            let l = layout(w, h, phone);
            for r in [l.now, l.card] {
                assert!(r.x >= 32.0 && r.right() <= w - 32.0 && r.y >= 4.0 && r.bottom() <= h - 4.0 + 0.5, "{w}x{h} {r:?}");
            }
            assert!(l.now.right() < l.card.x || l.now.bottom() < l.card.y);
            assert!(l.rows.y > l.card.y + 40.0 * l.scale && l.rows.bottom() < l.card.bottom());
            let count = l.rows.h / l.row_h;
            assert!((count - count.round()).abs() < 0.01 && count > 7.0, "{w}x{h}: {count} rows");
        }
    }
}
