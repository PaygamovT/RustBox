//! `pomodoro`, `focushistory`, `timer`, `stopwatch`, `alarm` and `water-intake`.
//!
//! All state is derived from the widget's data document (see `logic.rs` / `pomo.rs`); a tap
//! computes the new document and writes it, so phone and editor always agree.

use macroquad::prelude::Vec2;
use serde_json::{json, Value};

use super::clockmath::*;
use super::logic::*;
use super::pomo::{self, PomoState, Plan};
use super::ui::*;
use crate::core::layout::Rect;
use crate::ui::pace;
use crate::ui::shapes::{circle, color, line, polyline, rounded_rect};
use crate::ui::text::{Align, Weight};
use crate::widgets::{sound_of, Action, Bell, DrawCtx, TapCtx, WidgetImpl, WidgetRegistry, WidgetView};

pub fn register(reg: &mut WidgetRegistry) {
    reg.register("pomodoro", || Box::new(Pomodoro::default()));
    reg.register("focushistory", || Box::new(FocusHistory::default()));
    reg.register("timer", || Box::new(Timer::default()));
    reg.register("stopwatch", || Box::new(StopwatchW::default()));
    reg.register("alarm", || Box::new(AlarmW::default()));
    reg.register("water-intake", || Box::new(WaterW::default()));
}

/// Dial square + side area: side by side on wide rects, stacked on tall ones.
fn split_layout(r: Rect) -> (Rect, Rect) {
    if r.w > r.h * 1.35 {
        let d = r.h.min(r.w * 0.5);
        (Rect::new(r.x, r.y + (r.h - d) / 2.0, d, d), Rect::new(r.x + d + 10.0, r.y, r.w - d - 10.0, r.h))
    } else {
        let d = (r.h * 0.62).min(r.w);
        (Rect::new(r.x + (r.w - d) / 2.0, r.y, d, d), Rect::new(r.x, r.y + d + 4.0, r.w, r.h - d - 4.0))
    }
}

fn ts_guess(r: Rect) -> f32 {
    small(r)
}

fn day_of_ms(ms: i64) -> String {
    day_key(local_civil(ms))
}

// ------------------------------------------------------------------ pomodoro

#[derive(Default)]
struct Pomodoro {
    hits: Hits,
}

const P_RESET: usize = 0;
const P_PLAY: usize = 1;
const P_SKIP: usize = 2;

fn plan_of(w: &WidgetView) -> Plan {
    Plan::from_options(
        w.opt_f64("focus", 25.0),
        w.opt_f64("break", 5.0),
        w.opt_f64("longEvery", 0.0),
        w.opt_f64("longBreak", 15.0),
        w.opt_str("sequence").unwrap_or(""),
        w.opt_f64("rounds", 0.0),
        w.opt_bool("tapToStart", false),
    )
}

/// What to do after a step ended.
fn step_message(plan: &Plan, rep: &pomo::Replayed) -> &'static str {
    match plan.steps[rep.state.step].kind {
        _ if rep.finished => "Sequence finished, well done",
        pomo::Kind::Long => "Time for a long break",
        pomo::Kind::Break => "Time for a break",
        pomo::Kind::Focus => "Back to focus",
    }
}

impl WidgetImpl for Pomodoro {
    fn bell(&mut self, w: &WidgetView) -> Option<Bell> {
        let (plan, now) = (plan_of(w), now_ms());
        let anchor = PomoState::load(doc(w), &plan, &day_of_ms(now));
        let rep = pomo::replay(&plan, &anchor, now, &day_of_ms);
        Some(Bell {
            since: rep.last_end?,
            text: step_message(&plan, &rep).into(),
            insist: false,
            sound: sound_of(w, false),
            vibrate: true,
        })
    }

    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        self.hits.clear();
        let r = cx.inner(rect);
        let plan = plan_of(w);
        let now = now_ms();
        let doc = doc(w);
        let today = day_of_ms(now);
        let anchor = PomoState::load(doc, &plan, &today);
        let rep = pomo::replay(&plan, &anchor, now, &day_of_ms);
        let st = &rep.state;
        let kind = plan.steps[st.step].kind;
        let accent = if kind == pomo::Kind::Focus { cx.pal.accent } else { [0x4c, 0xd9, 0x7a] };
        let accent_c = color(accent);
        let (dial, side) = split_layout(r);
        let c = (dial.x + dial.w / 2.0, dial.y + dial.h / 2.0);
        let rad = dial.w.min(dial.h) / 2.0 - 4.0;
        let thick = (rad * 0.11).clamp(4.0, 14.0);
        let total = plan.steps[st.step].ms;
        let left = pomo::remaining(st, now);
        ring_progress(cx, c, rad - thick / 2.0, thick, 1.0 - left as f32 / total as f32, accent_c);
        centered(cx, &fmt_timer(left), c.0, c.1 - rad * 0.06, rad * 0.5, rad * 1.45, Weight::Bold, cx.fg());
        let ps = (rad * 0.17).clamp(9.0, 15.0);
        centered(cx, &pomo::step_label(&plan, st.step), c.0, c.1 + rad * 0.34, ps, rad * 1.3, Weight::Regular, cx.muted());
        // sessions today
        let tomatoes = if let Some(b) = &plan.bad {
            format!("Sequence not understood: \"{b}\"")
        } else if st.count == 0 {
            "No sessions today".to_string()
        } else if plan.rounds > 1 {
            format!("Round {}/{} · {} today", st.round + 1, plan.rounds, st.count)
        } else {
            format!("{} session{} today", st.count, if st.count == 1 { "" } else { "s" })
        };
        let bsz = (side.h * 0.5).clamp(26.0, 44.0).min(side.w / 4.0);
        let by = side.bottom() - bsz * 0.5 - 1.0;
        let line_y = by - bsz * 0.5 - 6.0;
        cx.fonts.draw_aligned(&tomatoes, side.x, line_y, side.w, ps, Align::Center, Weight::Regular, cx.muted());
        let mid = side.x + side.w / 2.0;
        let gap = bsz * 1.25;
        let running = st.ends_at.is_some();
        round_button(cx, &mut self.hits, P_RESET, (mid - gap, by), bsz * 0.42, Glyph::Reset, false, accent_c);
        round_button(cx, &mut self.hits, P_PLAY, (mid, by), bsz * 0.5, if running { Glyph::Pause } else { Glyph::Play }, true, accent_c);
        round_button(cx, &mut self.hits, P_SKIP, (mid + gap, by), bsz * 0.42, Glyph::Skip, false, accent_c);
        // banner for a few seconds after a step ended
        if let Some(end) = rep.last_end {
            if now - end < 8000 {
                let msg = step_message(&plan, &rep);
                pace::want(15.0);
                let pulse = 0.6 + 0.4 * ((w.time * 6.0).sin() as f32);
                let h = ps * 2.2;
                rounded_rect(Rect::new(rect.x + 6.0, rect.y + 6.0, rect.w - 12.0, h), h / 2.0, color(crate::core::model::mix(cx.pal.card(), accent, 0.6 + 0.4 * pulse)));
                centered(cx, msg, rect.x + rect.w / 2.0, rect.y + 6.0 + h / 2.0, ps * 1.05, rect.w - 30.0, Weight::Bold, color(cx.pal.bg));
            }
        }
    }

    fn on_tap(&mut self, cx: &mut TapCtx, _rect: Rect, pos: Vec2) -> Option<Action> {
        let id = self.hits.at(pos.x, pos.y)?;
        let w = cx.view;
        let plan = plan_of(w);
        let now = now_ms();
        let today = day_of_ms(now);
        let anchor = PomoState::load(doc(w), &plan, &today);
        let rep = pomo::replay(&plan, &anchor, now, &day_of_ms);
        let mut st = rep.state;
        pomo::add_history(&mut st, &rep.completed, &day_of_ms);
        match id {
            P_RESET => pomo::reset(&plan, &mut st),
            P_PLAY => pomo::toggle(&mut st, now),
            P_SKIP => pomo::skip(&plan, &mut st),
            _ => return None,
        }
        cx.put_data(st.to_json());
        if rep.completed.is_empty() {
            return None;
        }
        let entries: Vec<Value> = rep
            .completed
            .iter()
            .map(|c| json!({"day": day_of_ms(c.end_ms), "minutes": c.minutes}))
            .collect();
        Some(Action::with_args("focus.add", json!({ "entries": entries })))
    }
}

// ------------------------------------------------------------------ focus history

#[derive(Default)]
struct FocusHistory {
    sel: Option<usize>,
    until: f64,
    plot: Rect,
}

/// Minutes of the last seven local days, oldest first; `days` map comes from the `focus` feed.
pub fn week_from_feed(data: &Value, today: chrono::NaiveDate) -> (Vec<chrono::NaiveDate>, Vec<u32>) {
    let dates: Vec<chrono::NaiveDate> = (0..7).rev().map(|i| today - chrono::Duration::days(i)).collect();
    let mins = dates
        .iter()
        .map(|d| {
            data["days"][day_key(d.and_hms_opt(0, 0, 0).unwrap_or_default())]
                .as_u64()
                .unwrap_or(0) as u32
        })
        .collect();
    (dates, mins)
}

impl WidgetImpl for FocusHistory {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        if self.sel.is_some() && w.time > self.until {
            self.sel = None;
        }
        let r = cx.inner(rect);
        let today = local_civil(now_ms()).date();
        let (dates, mins) = match w.first_feed_data() {
            Some(d) => week_from_feed(d, today),
            None => {
                title(cx, r, "Focus history");
                cx.fonts.draw_fit("Loading...", r.x, r.y + r.h / 2.0 + 6.0, 13.0, r.w, 0.0, Weight::Regular, cx.muted());
                return;
            }
        };
        let (ty, ts) = title(cx, r, "Focus history");
        let sum: u32 = mins.iter().sum();
        let tw_title = cx.fonts.width("Focus history", ts, Weight::Regular);
        let total_txt = format!("{sum} min");
        if r.w > tw_title + cx.fonts.width(&total_txt, ts * 1.1, Weight::Bold) + 12.0 {
            cx.fonts.draw_aligned(&total_txt, r.x, ty, r.w, ts * 1.1, Align::Right, Weight::Bold, cx.fg());
        }
        let labels_h = ts * 1.6;
        let plot = Rect::new(r.x, ty + ts * 1.4, r.w, (r.bottom() - labels_h - ty - ts * 1.4).max(10.0));
        self.plot = plot;
        let max = (*mins.iter().max().unwrap_or(&1)).max(1) as f32;
        let col_w = plot.w / 7.0;
        let pts: Vec<(f32, f32)> = mins
            .iter()
            .enumerate()
            .map(|(i, m)| (plot.x + col_w * (i as f32 + 0.5), plot.bottom() - 4.0 - (plot.h - 12.0) * (*m as f32 / max)))
            .collect();
        line(plot.x, plot.bottom() - 2.0, plot.right(), plot.bottom() - 2.0, 1.0, cx.track());
        polyline(&pts, 2.5, cx.accent());
        for (i, p) in pts.iter().enumerate() {
            let last = i == 6;
            circle(p.0, p.1, if last { 5.0 } else { 3.0 }, if last { cx.accent() } else { cx.fg() });
        }
        for (i, d) in dates.iter().enumerate() {
            let name = weekday_label(*d, col_w < 34.0);
            let col = if i == 6 { cx.fg() } else { cx.muted() };
            centered(cx, name, plot.x + col_w * (i as f32 + 0.5), r.bottom() - ts * 0.55, ts * 0.95, col_w, if i == 6 { Weight::Bold } else { Weight::Regular }, col);
        }
        if let Some(i) = self.sel {
            let x = pts[i].0;
            line(x, plot.y, x, plot.bottom(), 1.0, cx.muted());
            let text = format!("{} · {} min", weekday_label(dates[i], false), mins[i]);
            let tw = cx.fonts.width(&text, ts, Weight::Bold) + 14.0;
            let bx = (x - tw / 2.0).clamp(r.x, r.right() - tw);
            rounded_rect(Rect::new(bx, plot.y - 2.0, tw, ts * 1.7), 6.0, color(crate::core::model::mix(cx.pal.card(), cx.pal.fg, 0.25)));
            cx.fonts.draw(&text, bx + 7.0, plot.y - 2.0 + ts * 1.2, ts, Weight::Bold, cx.fg());
        }
    }

    fn on_tap(&mut self, cx: &mut TapCtx, rect: Rect, pos: Vec2) -> Option<Action> {
        let i = (((pos.x - rect.x) / rect.w.max(1.0)) * 7.0).floor().clamp(0.0, 6.0) as usize;
        self.sel = if self.sel == Some(i) { None } else { Some(i) };
        self.until = cx.view.time + 4.0;
        None
    }
}

// ------------------------------------------------------------------ quick timer

#[derive(Default)]
struct Timer {
    hits: Hits,
}

const T_PLAY: usize = 1;
const T_CLEAR: usize = 2;
const T_PRESET: usize = 100;

impl WidgetImpl for Timer {
    fn bell(&mut self, w: &WidgetView) -> Option<Bell> {
        let st = TimerState::load(doc(w));
        let since = st.ends_at.filter(|_| st.ringing(now_ms()))?;
        Some(Bell { since, text: "Time is up".into(), insist: true, sound: sound_of(w, true), vibrate: true })
    }

    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        self.hits.clear();
        let r = cx.inner(rect);
        let st = TimerState::load(doc(w));
        let now = now_ms();
        let accent = opt_color(w, "color", [0x38, 0xbd, 0xf8]);
        let acc = color(accent);
        let label = w.opt_str("label").filter(|s| !s.is_empty()).unwrap_or(if crate::core::i18n::lang() == "ru" { "Таймер" } else { "Timer" });
        if st.ringing(now) {
            self.hits.add(rect, 0);
            alert_overlay(cx, rect, w, "Time is up", &format!("{label} · tap to dismiss"), accent);
            return;
        }
        let (ty, ts) = title(cx, r, label);
        let body = Rect::new(r.x, ty + 6.0, r.w, r.bottom() - ty - 6.0);
        if st.idle() {
            let presets = parse_presets(&w.options().get("presets").and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect::<Vec<_>>()).unwrap_or_default());
            let cols = if body.w > body.h * 1.6 && presets.len() != 6 { 4 } else { 3 }.min(presets.len().max(1));
            let rows = presets.len().div_ceil(cols);
            let (gx, gy) = (6.0, 6.0);
            let cw = (body.w - gx * (cols as f32 - 1.0)) / cols as f32;
            let ch = ((body.h - gy * (rows as f32 - 1.0)) / rows as f32).min(cw * 0.7).min(44.0);
            let top = body.y + (body.h - (ch * rows as f32 + gy * (rows as f32 - 1.0))) / 2.0;
            for (i, ms) in presets.iter().enumerate() {
                let (cxi, cyi) = (i % cols, i / cols);
                let rc = Rect::new(body.x + cxi as f32 * (cw + gx), top + cyi as f32 * (ch + gy), cw, ch);
                let m = ms / 60_000;
                let text = if ms % 60_000 != 0 { format!("{}s", ms / 1000) } else if m >= 60 && m % 60 == 0 { format!("{}h", m / 60) } else { format!("{m}m") };
                let text = if crate::core::i18n::lang() == "ru" {
                    text.replace('s', " с").replace('h', " ч").replace('m', " мин")
                } else { text };
                chip(cx, &mut self.hits, T_PRESET + i, rc, &text, ts * 1.3, cx.track(), cx.fg());
            }
            return;
        }
        let (dial, side) = split_layout(body);
        let c = (dial.x + dial.w / 2.0, dial.y + dial.h / 2.0);
        let rad = dial.w.min(dial.h) / 2.0 - 4.0;
        let thick = (rad * 0.11).clamp(4.0, 14.0);
        ring_progress(cx, c, rad - thick / 2.0, thick, st.fraction_left(now), acc);
        centered(cx, &fmt_timer(st.remaining(now)), c.0, c.1, rad * 0.5, rad * 1.45, Weight::Bold, cx.fg());
        let bsz = (side.h * 0.55).clamp(26.0, 44.0).min(side.w / 3.0);
        let by = side.y + side.h / 2.0;
        let mid = side.x + side.w / 2.0;
        round_button(cx, &mut self.hits, T_CLEAR, (mid - bsz * 0.8, by), bsz * 0.42, Glyph::Close, false, acc);
        round_button(cx, &mut self.hits, T_PLAY, (mid + bsz * 0.8, by), bsz * 0.5, if st.ends_at.is_some() { Glyph::Pause } else { Glyph::Play }, true, acc);
    }

    fn on_tap(&mut self, cx: &mut TapCtx, _rect: Rect, pos: Vec2) -> Option<Action> {
        let id = self.hits.at(pos.x, pos.y)?;
        let now = now_ms();
        let mut st = TimerState::load(doc(cx.view));
        if st.ringing(now) {
            cx.put_data(TimerState::default().to_json());
            return None;
        }
        match id {
            T_PLAY => st.toggle(now),
            T_CLEAR => st = TimerState::default(),
            i if i >= T_PRESET => {
                let presets = parse_presets(&cx.view.options().get("presets").and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect::<Vec<_>>()).unwrap_or_default());
                st = TimerState::start(*presets.get(i - T_PRESET)?, now);
            }
            _ => return None,
        }
        cx.put_data(st.to_json());
        None
    }
}

// ------------------------------------------------------------------ stopwatch

#[derive(Default)]
struct StopwatchW {
    hits: Hits,
}

impl WidgetImpl for StopwatchW {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        self.hits.clear();
        let r = cx.inner(rect);
        let sw = Stopwatch::load(doc(w));
        let now = now_ms();
        let (ty, ts) = title(cx, r, if crate::core::i18n::lang() == "ru" { "Секундомер" } else { "Stopwatch" });
        let running = sw.start.is_some();
        if running {
            pace::want(20.0); // hundredths
        }
        let big = (r.h * 0.3).clamp(18.0, 64.0);
        let text = fmt_stopwatch(sw.elapsed(now));
        let size = cx.fonts.fit_size(&text, big, r.w, Weight::Bold);
        let tw = cx.fonts.width(&text, size, Weight::Bold);
        let acc = cx.accent();
        cx.fonts.draw(&text, r.x + (r.w - tw) / 2.0, ty + size * 1.25, size, Weight::Bold, if running { cx.fg() } else { cx.muted() });
        let bsz = (r.h * 0.26).clamp(26.0, 40.0);
        let by = ty + size * 1.25 + bsz * 0.8;
        let mid = r.x + r.w / 2.0;
        round_button(cx, &mut self.hits, 0, (mid - bsz * 0.9, by), bsz * 0.45, if running { Glyph::Flag } else { Glyph::Reset }, false, acc);
        round_button(cx, &mut self.hits, 1, (mid + bsz * 0.9, by), bsz * 0.5, if running { Glyph::Pause } else { Glyph::Play }, true, acc);
        // newest laps
        let splits = sw.splits();
        let ls = (ts * 0.95).max(9.0);
        let top = by + bsz * 0.5 + ls * 1.3;
        let room = ((r.bottom() - top) / (ls * 1.4)).floor().max(0.0) as usize;
        for (k, (i, s)) in splits.iter().enumerate().rev().take(room.min(5)).enumerate() {
            let y = top + k as f32 * ls * 1.4;
            cx.fonts.draw(&format!("#{}", i + 1), r.x + r.w * 0.2, y, ls, Weight::Regular, cx.muted());
            cx.fonts.draw_aligned(&fmt_stopwatch(*s), r.x, y, r.w * 0.8, ls, Align::Right, Weight::Regular, cx.fg());
        }
    }

    fn on_tap(&mut self, cx: &mut TapCtx, _rect: Rect, pos: Vec2) -> Option<Action> {
        let id = self.hits.at(pos.x, pos.y)?;
        let mut sw = Stopwatch::load(doc(cx.view));
        let now = now_ms();
        match id {
            0 => sw.lap_or_reset(now),
            _ => sw.toggle(now),
        }
        cx.put_data(sw.to_json());
        None
    }
}

// ------------------------------------------------------------------ alarm

#[derive(Default)]
struct AlarmW {
    hits: Hits,
    /// `Some((hour, minute))` while the "new alarm" editor is open.
    editing: Option<(u32, u32)>,
    list: bool,
}

const A_PLUS: usize = 0;
const A_LIST: usize = 1;
const A_SAVE: usize = 2;
const A_CANCEL: usize = 3;
const A_H_DN: usize = 4;
const A_H_UP: usize = 5;
const A_M_DN: usize = 6;
const A_M_UP: usize = 7;
const A_DISMISS: usize = 8;
const A_TOGGLE: usize = 20;
const A_REMOVE: usize = 40;

impl WidgetImpl for AlarmW {
    fn bell(&mut self, w: &WidgetView) -> Option<Bell> {
        let (_, key) = Alarms::load(doc(w)).ringing(local_civil(now_ms()))?;
        let at = chrono::NaiveDateTime::parse_from_str(&key, "%Y-%m-%d %H:%M").ok()?;
        Some(Bell { since: local_to_ms(at), text: key[11..].into(), insist: true, sound: sound_of(w, true), vibrate: true })
    }

    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        self.hits.clear();
        let r = cx.inner(rect);
        let alarms = Alarms::load(doc(w));
        let ms = now_ms();
        let now = local_civil(ms);
        let accent = cx.pal.accent;
        if let Some((_, key)) = alarms.ringing(now) {
            self.hits.add(rect, A_DISMISS);
            alert_overlay(cx, rect, w, &key[11..], "Alarm · tap to dismiss", [0xff, 0xb0, 0x3b]);
            return;
        }
        let ttl = w.opt_str("title").filter(|t| !t.is_empty()).unwrap_or("Next alarm");
        let (ty, ts) = title(cx, Rect::new(r.x, r.y, (r.w - ts_guess(r) * 2.4).max(20.0), r.h), ttl);
        let ts = ts.max(1.0);
        let plus = (r.right() - ts * 0.9, r.y + ts * 0.5);
        circle(plus.0, plus.1, ts * 0.95, cx.track());
        glyph(if self.editing.is_some() { Glyph::Close } else { Glyph::Plus }, plus.0, plus.1, ts * 0.5, cx.fg());
        self.hits.add(Rect::new(plus.0 - ts, plus.1 - ts, ts * 2.0, ts * 2.0), A_PLUS);
        let body = Rect::new(r.x, ty + 8.0, r.w, r.bottom() - ty - 8.0);
        if let Some((h, m)) = self.editing {
            let bs = (body.h * 0.3).clamp(20.0, 34.0);
            let big = (body.h * 0.34).clamp(16.0, 44.0);
            let cy = body.y + body.h * 0.36;
            let col_w = body.w / 2.0;
            for (i, (val, dn, up)) in [(h, A_H_DN, A_H_UP), (m, A_M_DN, A_M_UP)].into_iter().enumerate() {
                let cxm = body.x + col_w * (i as f32 + 0.5);
                centered(cx, &format!("{val:02}"), cxm, cy, big, col_w * 0.6, Weight::Bold, cx.fg());
                round_button(cx, &mut self.hits, dn, (cxm - col_w * 0.38, cy), bs * 0.4, Glyph::Minus, false, color(accent));
                round_button(cx, &mut self.hits, up, (cxm + col_w * 0.38, cy), bs * 0.4, Glyph::Plus, false, color(accent));
            }
            let by = body.bottom() - bs * 0.55;
            chip(cx, &mut self.hits, A_CANCEL, Rect::new(body.x + body.w * 0.1, by - bs * 0.45, body.w * 0.35, bs * 0.9), "Cancel", ts * 1.2, cx.track(), cx.fg());
            chip(cx, &mut self.hits, A_SAVE, Rect::new(body.x + body.w * 0.55, by - bs * 0.45, body.w * 0.35, bs * 0.9), "Add", ts * 1.2, cx.accent(), color(cx.pal.bg));
            return;
        }
        if self.list {
            self.hits.add(body, A_LIST); // blank area closes the list; the chips below sit on top
            let row_h = (body.h / MAX_ALARMS.min(alarms.list.len().max(1)) as f32).clamp(22.0, 36.0);
            if alarms.list.is_empty() {
                cx.fonts.draw_fit("No alarms - tap +", body.x, body.y + row_h, 14.0, body.w, 0.0, Weight::Regular, cx.muted());
            }
            for (i, a) in alarms.list.iter().enumerate() {
                let y = body.y + i as f32 * row_h;
                if y + row_h > body.bottom() + 1.0 {
                    break;
                }
                let fs = (row_h * 0.55).min(20.0);
                cx.fonts.draw(&a.label(), body.x, y + row_h * 0.7, fs, Weight::Bold, if a.on { cx.fg() } else { cx.muted() });
                let cw = row_h * 1.7;
                chip(cx, &mut self.hits, A_TOGGLE + i, Rect::new(body.right() - cw * 2.3, y + 3.0, cw, row_h - 6.0), if a.on { "On" } else { "Off" }, fs * 0.7, if a.on { cx.accent() } else { cx.track() }, if a.on { color(cx.pal.bg) } else { cx.fg() });
                chip(cx, &mut self.hits, A_REMOVE + i, Rect::new(body.right() - cw * 1.1, y + 3.0, cw, row_h - 6.0), "Delete", fs * 0.65, cx.track(), cx.fg());
            }
            return;
        }
        self.hits.add(body, A_LIST);
        match alarms.next(now) {
            None => {
                cx.fonts.draw_fit("—", body.x, body.y + body.h * 0.6, (body.h * 0.5).clamp(18.0, 56.0), body.w, 0.0, Weight::Bold, cx.muted());
                cx.fonts.draw_fit("No alarm set", body.x, body.bottom(), ts * 1.1, body.w, 0.0, Weight::Regular, cx.muted());
            }
            Some((_, at)) => {
                let big = (body.h * 0.5).clamp(18.0, 60.0);
                let text = fmt_clock(at, false);
                let size = cx.fonts.fit_size(&text, big, body.w, Weight::Bold);
                cx.fonts.draw(&text, body.x, body.y + size * 0.9, size, Weight::Bold, cx.fg());
                let sub = alarm_day(at.date(), now.date());
                cx.fonts.draw_fit(&sub, body.x, body.bottom() - ts * 1.6, ts * 1.15, body.w, 0.0, Weight::Regular, cx.muted());
                if w.opt_bool("countdown", true) {
                    let left = local_to_ms(at) - ms;
                    cx.fonts.draw_fit(&format!("in {}", fmt_dur(left)), body.x, body.bottom(), ts * 1.15, body.w, 0.0, Weight::Bold, cx.accent());
                }
            }
        }
    }

    fn on_tap(&mut self, cx: &mut TapCtx, _rect: Rect, pos: Vec2) -> Option<Action> {
        let id = self.hits.at(pos.x, pos.y)?;
        let mut alarms = Alarms::load(doc(cx.view));
        let now = local_civil(now_ms());
        if id == A_DISMISS {
            if let Some((_, key)) = alarms.ringing(now) {
                alarms.dismissed = key;
                cx.put_data(alarms.to_json());
            }
            return None;
        }
        match id {
            A_PLUS => {
                self.editing = match self.editing {
                    Some(_) => None,
                    None => {
                        use chrono::Timelike;
                        Some((now.hour(), (now.minute() / 5) * 5))
                    }
                }
            }
            A_LIST => self.list = !self.list,
            A_CANCEL => self.editing = None,
            A_SAVE => {
                if let Some((h, m)) = self.editing.take() {
                    alarms.add(h, m);
                    cx.put_data(alarms.to_json());
                    self.list = false;
                }
            }
            A_H_DN | A_H_UP | A_M_DN | A_M_UP => {
                if let Some((h, m)) = self.editing {
                    let d = match id {
                        A_H_DN => -60,
                        A_H_UP => 60,
                        A_M_DN => -5,
                        _ => 5,
                    };
                    self.editing = Some(step_time(h, m, d));
                }
            }
            i if (A_TOGGLE..A_REMOVE).contains(&i) => {
                if let Some(a) = alarms.list.get_mut(i - A_TOGGLE) {
                    a.on = !a.on;
                    cx.put_data(alarms.to_json());
                }
            }
            i if i >= A_REMOVE && i - A_REMOVE < alarms.list.len() => {
                alarms.list.remove(i - A_REMOVE);
                cx.put_data(alarms.to_json());
            }
            _ => {}
        }
        None
    }
}

// ------------------------------------------------------------------ water intake

#[derive(Default)]
struct WaterW {
    hits: Hits,
}

impl WaterW {
    fn goal(w: &WidgetView) -> u32 {
        w.opt_f64("goalMl", 2000.0).clamp(1.0, 20_000.0) as u32
    }
    fn interval(w: &WidgetView) -> u32 {
        w.opt_f64("reminderMinutes", 0.0).clamp(0.0, 720.0) as u32
    }
}

impl WidgetImpl for WaterW {
    fn bell(&mut self, w: &WidgetView) -> Option<Bell> {
        use chrono::Timelike;
        let now = now_ms();
        let water = Water::load(doc(w), &day_of_ms(now));
        let due = water.due_at(now, Self::interval(w), Self::goal(w)).filter(|t| *t <= now)?;
        // nobody wants to be woken to drink
        (8..22).contains(&local_civil(now).hour()).then(|| Bell {
            since: due,
            text: "Time to drink water".into(),
            insist: false,
            sound: sound_of(w, false),
            vibrate: true,
        })
    }

    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        self.hits.clear();
        let r = cx.inner(rect);
        let now = now_ms();
        let water = Water::load(doc(w), &day_of_ms(now));
        let (goal, interval) = (Self::goal(w), Self::interval(w));
        let (ty, ts) = title(cx, r, "Water intake");
        let blue = color([0x38, 0xbd, 0xf8]);
        let total = water.total();
        let big = (r.h * 0.2).clamp(14.0, 34.0);
        cx.fonts.draw_fit(&format!("{total} / {goal} ml"), r.x, ty + big * 1.3, big, r.w, 0.0, Weight::Bold, cx.fg());
        let by = ty + big * 1.3 + 8.0;
        crate::ui::shapes::progress_bar(Rect::new(r.x, by, r.w, (r.h * 0.07).clamp(5.0, 10.0)), total as f32 / goal as f32, cx.track(), blue);
        let remaining = goal.saturating_sub(total);
        let rem_text = if remaining == 0 { "Goal reached".to_string() } else { format!("{remaining} ml remaining") };
        let line_y = by + ts * 2.0 + 2.0;
        if water.reminder_due(now, interval, goal) {
            // the reminder takes the place of the "remaining" line (opaque: no corner double-blend)
            pace::want(12.0);
            let pulse = 0.5 + 0.5 * ((w.time * 4.0).sin() as f32);
            let h = ts * 2.0;
            let rc = Rect::new(r.x, line_y - ts * 1.4, r.w, h);
            let fill = crate::core::model::mix(cx.pal.card(), [0x38, 0xbd, 0xf8], 0.5 + 0.5 * pulse);
            rounded_rect(rc, h / 2.0, color(fill));
            centered(cx, "Time to drink water", rc.x + rc.w / 2.0, rc.y + h / 2.0, ts * 1.1, rc.w - 12.0, Weight::Bold, color(cx.pal.bg));
        } else {
            cx.fonts.draw_fit(&rem_text, r.x, line_y, ts * 1.05, r.w, 0.0, Weight::Regular, cx.muted());
        }
        let bh = (r.h * 0.22).clamp(24.0, 40.0);
        let row_y = r.bottom() - bh;
        let n = 3.0;
        let gap = 6.0;
        let bw = (r.w - gap * (n - 1.0)) / n;
        let items: [(usize, &str); 3] = [(250, "+250"), (500, "+500"), (0, "Undo")];
        for (i, (amt, label)) in items.iter().enumerate() {
            let rc = Rect::new(r.x + i as f32 * (bw + gap), row_y, bw, bh);
            let (fill, text) = if *amt == 0 { (cx.track(), cx.muted()) } else { (cx.track(), cx.fg()) };
            chip(cx, &mut self.hits, *amt + if *amt == 0 { 1 } else { 0 }, rc, label, ts * 1.2, fill, text);
        }
    }

    fn on_tap(&mut self, cx: &mut TapCtx, _rect: Rect, pos: Vec2) -> Option<Action> {
        let id = self.hits.at(pos.x, pos.y)?;
        let now = now_ms();
        let mut water = Water::load(doc(cx.view), &day_of_ms(now));
        let interval = Self::interval(cx.view);
        match id {
            250 | 500 => water.add(id as u32, now, interval),
            _ => {
                water.undo();
                water.due = (interval > 0).then(|| now + interval as i64 * 60_000);
            }
        }
        cx.put_data(water.to_json());
        None
    }
}
