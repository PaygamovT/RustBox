//! Combined and individual provider usage limits, plus one-limit rings.
//! Data: feed `quotas:<providers>|true` (see the agent's `ai_code` provider).

use serde_json::{json, Value};

use super::common::{
    elapsed_fraction, feed_or_message, fmt_count, fmt_span, runs_out_in, sev_color, unix_ms, CRIT, WARN,
};
use crate::core::i18n::{lang, t, t_args};
use crate::core::layout::Rect;
use crate::ui::shapes::{arc, circle, color, line, progress_bar, rounded_rect, with_alpha};
use crate::ui::text::{Align, Weight};
use crate::widgets::{Action, DrawCtx, SwipeDir, TapCtx, WidgetImpl, WidgetRegistry, WidgetView};
use macroquad::prelude::Vec2;

pub fn register(reg: &mut WidgetRegistry) {
    reg.register("quotas", || Box::new(Quotas::default()));
    reg.register("codexbar", || Box::new(Quotas::default()));
    reg.register("codex-quota", || Box::new(Quotas::default()));
    reg.register("claude-quota", || Box::new(Quotas::default()));
    reg.register("quotaring", || Box::new(QuotaRing));
}

/// The cards to show: every provider of the option order that the feed returned.
pub fn selected_cards<'a>(data: &'a Value, w: &WidgetView) -> Vec<&'a Value> {
    let cards = data["providers"].as_array().map(|a| a.as_slice()).unwrap_or_default();
    let fixed = match w.widget.kind.as_str() {
        "codex-quota" => Some("codex"),
        "claude-quota" => Some("claude"),
        _ => None,
    };
    if let Some(provider) = fixed {
        return cards.iter().filter(|c| c["id"] == provider).collect();
    }
    let want: Vec<String> = w
        .options()
        .get("providers")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect())
        .unwrap_or_default();
    if want.is_empty() {
        return cards.iter().collect();
    }
    want.iter()
        .filter_map(|id| cards.iter().find(|c| c["id"].as_str() == Some(id.as_str())))
        .collect()
}

/// `(first card index of the page, cards per page)` for the rotating page view.
pub fn page_window(total: usize, page_size: usize, rotate: bool, interval_s: f64, time: f64) -> (usize, usize) {
    if page_size == 0 || total <= page_size {
        return (0, total);
    }
    let pages = total.div_ceil(page_size);
    let page = if rotate { (time / interval_s.max(2.0)) as usize % pages } else { 0 };
    let first = page * page_size;
    (first, page_size.min(total - first))
}

#[derive(Default)]
struct Quotas {
    page: usize,
    pages: usize,
    manual_until: f64,
    dot_area: Option<Rect>,
    list: bool,
}

impl WidgetImpl for Quotas {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        let r = cx.inner(rect);
        self.dot_area = None;
        self.pages = 0;
        let fallback;
        let data = match feed_or_message(w) {
            Ok(d) => d,
            Err(m) => {
                fallback = placeholder_data(w, &m);
                &fallback
            }
        };
        let cards = selected_cards(data, w);
        if cards.is_empty() {
            return quota_notice(cx, r, t("p.quota.pick"));
        }
        let list = w.opt_str("layout") == Some("list");
        self.list = list;
        let single = matches!(w.widget.kind.as_str(), "codex-quota" | "claude-quota");
        let session = w.opt_bool("sessionDetails", !single).then(|| &data["codex_session"]);
        let show_extra = w.opt_bool("showExtra", !single);
        let show_reset = w.opt_bool("showReset", true);
        let rings = w.opt_str("gaugeStyle") == Some("rings");
        let now = unix_ms();
        // A four-cell tile has enough room for one provider's two gauges.
        // Keep every selected provider accessible through the existing rotation.
        let compact = w.widget.w <= 2 && w.widget.h <= 2;
        let size = if compact { 1 } else if list {
            ((r.h - 10.0) / 134.0).floor().max(1.0) as usize
        } else { w.opt_f64("pageSize", 2.0).max(0.0) as usize };
        let per_page = if size == 0 { cards.len() } else { size };
        self.pages = cards.len().div_ceil(per_page);
        let rotate = !list && w.opt_bool("rotate", true) && w.time >= self.manual_until;
        if rotate {
            self.page = page_window(cards.len(), per_page, true, w.opt_f64("rotateInterval", 8.0), w.time).0 / per_page;
        }
        self.page = self.page.min(self.pages - 1);
        let first = self.page * per_page;
        let n = per_page.min(cards.len() - first);
        let shown = &cards[first..first + n];
        let dots = cards.len() > n;
        let body = if dots { Rect::new(r.x, r.y, r.w, r.h - 10.0) } else { r };
        // wide widgets put the cards side by side, tall ones stack them
        let gap = 8.0;
        let horizontal = !list && body.w >= body.h * 1.1;
        for (i, c) in shown.iter().enumerate() {
            let cr = if horizontal {
                let cw = (body.w - gap * (n as f32 - 1.0)) / n as f32;
                Rect::new(body.x + i as f32 * (cw + gap), body.y, cw, body.h)
            } else {
                let ch = (body.h - gap * (n as f32 - 1.0)) / n as f32;
                Rect::new(body.x, body.y + i as f32 * (ch + gap), body.w, ch)
            };
            let sess = (c["id"] == "codex").then_some(session).flatten();
            draw_card(cx, cr, c, sess, now, show_extra, show_reset, rings, compact);
        }
        if dots {
            let pages = self.pages;
            let pitch = (r.w / pages as f32).min(16.0);
            let total_w = pages as f32 * pitch;
            let area = Rect::new(r.x + (r.w - total_w) / 2.0, r.bottom() - 10.0, total_w, 10.0);
            self.dot_area = Some(area);
            for p in 0..pages {
                let col = if p == self.page { cx.accent() } else { cx.track() };
                circle(area.x + (p as f32 + 0.5) * pitch, r.bottom() - 4.0, 2.5_f32.min(pitch * 0.25), col);
            }
        }
    }

    fn on_tap(&mut self, cx: &mut TapCtx, _rect: Rect, pos: Vec2) -> Option<Action> {
        if let Some(area) = self.dot_area.filter(|r| r.contains(pos.x, pos.y)) {
            if self.pages > 1 {
                self.page = ((pos.x - area.x) / area.w * self.pages as f32) as usize;
                self.page = self.page.min(self.pages - 1);
                self.manual_until = cx.view.time + cx.view.opt_f64("rotateInterval", 8.0).max(2.0);
            }
        }
        None
    }

    fn on_swipe(&mut self, cx: &mut TapCtx, _rect: Rect, _pos: Vec2, dir: SwipeDir) -> Option<Action> {
        if self.pages > 1 {
            self.page = match (dir, self.list) {
                (SwipeDir::Up, true) => (self.page + 1).min(self.pages - 1),
                (SwipeDir::Down, true) => self.page.saturating_sub(1),
                (SwipeDir::Up, false) => (self.page + 1) % self.pages,
                (SwipeDir::Down, false) => (self.page + self.pages - 1) % self.pages,
            };
            self.manual_until = cx.view.time + cx.view.opt_f64("rotateInterval", 8.0).max(2.0);
        }
        None
    }
}

/// Keep the configured provider/date windows visible while the first feed loads.
fn placeholder_data(w: &WidgetView, error: &str) -> Value {
    let ids = match w.widget.kind.as_str() {
        "claude-quota" => vec!["claude".to_string()],
        "codex-quota" => vec!["codex".to_string()],
        _ => w.options().get("providers").and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_str).map(str::to_owned).collect()).unwrap_or_default(),
    };
    let providers: Vec<_> = ids.iter().map(|id| {
        let name = match id.as_str() { "claude" => "Claude", "codex" => "Codex", _ => id };
        json!({"id":id,"name":name,"limits":[],"error":error})
    }).collect();
    json!({"providers":providers})
}

fn quota_notice(cx: &DrawCtx, r: Rect, text: &str) {
    let size = (r.h.min(r.w) * 0.14).clamp(8.0, 14.0);
    cx.fonts.draw_fit(text, r.x+r.w*0.5, r.y+r.h*0.5+size*0.34,
        size, r.w-4.0, 0.5, Weight::Regular, cx.muted());
}

fn localized_label(language: &str, l: &Value) -> String {
    use rustbox_protocol::locale::tr;
    let label = l["label"].as_str().unwrap_or("");
    if l["window_s"] == 18_000 || matches!(label, "5-hour" | "5-hour session") {
        return tr(language,"p.quota.hours").into();
    }
    if let Some(model) = label.strip_prefix("Weekly · ") {
        return format!("{} · {model}",tr(language,"p.quota.week"));
    }
    let key = match label {
        "Weekly" => "p.quota.week",
        "Monthly spend" => "p.quota.monthly",
        "Session" => "p.quota.session",
        "" | "Limit" => "p.quota.limit",
        _ if l["window_s"] == 604_800 => "p.quota.week",
        _ => return label.to_owned(),
    };
    tr(language,key).into()
}

fn status_key(error: &str) -> &'static str {
    let e = error.to_ascii_lowercase();
    if e.contains("429") { "p.quota.rate_limited" }
    else if e.contains("sign-in") || e.contains("signed in") || e.contains("401") || e.contains("403") { "p.quota.sign_in" }
    else if e.contains("not supported") || e.contains("unknown provider") { "p.quota.unsupported" }
    else if e.contains("waiting") || e.contains("loading") { "p.quota.waiting" }
    else if e.contains("no data") || e.contains("no codex rate-limit data") || e.is_empty() { "p.quota.no_data" }
    else { "p.quota.unavailable" }
}

/// Identify windows by duration, never by feed order. A scoped weekly model limit
/// must not take the place of the plan-wide limit.
fn paired_limits(limits: &[Value]) -> Option<[usize; 2]> {
    let [a,b] = plan_windows(limits);
    Some([a?,b?])
}

fn plan_windows(limits: &[Value]) -> [Option<usize>; 2] {
    let find = |seconds: i64, label: &str| {
        limits.iter().position(|l| l["window_s"] == seconds && l["label"] == label)
            .or_else(|| limits.iter().position(|l| l["window_s"] == seconds && !l["label"].as_str().unwrap_or("").contains('·')))
    };
    [find(18_000_i64, "5-hour"), find(604_800_i64, "Weekly")]
}

fn remaining(limit: &Value) -> Option<f64> {
    Some((100.0 - limit["percent"].as_f64()?).clamp(0.0, 100.0))
}

fn duration(ms: i64) -> String {
    let s = fmt_span(ms);
    let s = s.trim_end_matches(" 0m").trim_end_matches(" 0h");
    if lang() == "ru" { s.replace('h', " ч").replace('m', " мин").replace('d', " д") } else { s.to_owned() }
}

/// Paired arcs meet at the centre. Both read from left to right.
fn draw_windows(cx: &DrawCtx, r: Rect, windows: [Option<&Value>; 2], now: i64, accent: macroquad::prelude::Color, show_reset: bool) {
    use std::f32::consts::PI;
    let radius = (r.w * 0.45).min(r.h / 2.12);
    let x = r.x + r.w * 0.5;
    let middle = r.y + r.h * 0.5 - radius * 0.09;
    let stroke = (radius * 0.092).clamp(2.0, 13.0);
    for (i, limit) in windows.into_iter().enumerate() {
        let upper = i == 0;
        let dir = if upper { -1.0 } else { 1.0 };
        let rad = radius * if upper { 0.82 } else { 1.0 };
        let y = middle + dir * stroke * 0.95;
        let col = sev_color(limit.and_then(|l| l["severity"].as_str()).unwrap_or("normal"), accent);
        let left = limit.and_then(remaining);
        arc(x, y, rad, stroke, PI, PI - dir * PI, cx.track());
        if let Some(left) = left {
            if left <= 0.0 { circle(x - rad, y, stroke * 0.5, col); }
            else { arc(x, y, rad, stroke, PI, PI - dir * PI * (left / 100.0) as f32, col); }
        }
        // The small tick is the remaining time fraction, to compare spend against pace.
        if let Some(f) = limit.and_then(|l| elapsed_fraction(l["resets_at"].as_i64(), l["window_s"].as_i64(), now)) {
            let a = PI - dir * PI * (1.0 - f as f32);
            let (sn, cs) = a.sin_cos();
            let tick = stroke * 0.85;
            line(x + cs * (rad - tick), y + sn * (rad - tick), x + cs * (rad + tick), y + sn * (rad + tick), 1.6, cx.fg());
        }
        let caption = t(if upper { "p.quota.hours" } else { "p.quota.week" });
        let detailed = rad >= 58.0 && show_reset;
        let size = (rad * if detailed { 0.37 } else { 0.47 }).min(48.0);
        let value_y = y + dir * rad * if detailed { 0.395 } else { 0.26 };
        let value = left.map(|n|format!("{n:.0}%")).unwrap_or_else(||"—".into());
        cx.fonts.draw_fit(&value, x, value_y + size * 0.34, size, rad * 1.45, 0.5, Weight::Bold, if left.is_some_and(|n| n <= 10.0) { col } else { cx.fg() });
        let label_y = y + dir * rad * 0.70;
        let small = (rad * 0.19).clamp(6.5, 15.0);
        cx.fonts.draw_fit(caption, x, label_y + small * 0.34, small, rad * 1.05, 0.5, Weight::Bold, cx.muted());
        if detailed {
            if let Some(rs) = limit.and_then(|l|l["resets_at"].as_i64()).filter(|v| *v > now) {
                let note = t_args("p.quota.reset", &[("time", &duration(rs - now))]);
                cx.fonts.draw_fit(&note, x, y + dir * rad * 0.09 + small * 0.30, small * 0.87, rad * 1.7, 0.5, Weight::Regular, cx.muted());
            }
        }
    }
}

/// Full circles in the original PhoneBox style. The circle represents usage,
/// while the smaller caption explicitly labels the remaining budget.
fn draw_original_rings(cx: &DrawCtx, area: Rect, limits: &[&Value], now: i64,
    accent: macroquad::prelude::Color, show_reset: bool) {
    use std::f32::consts::{FRAC_PI_2, TAU};
    if limits.is_empty() || area.w < 10.0 || area.h < 10.0 { return; }
    let count = limits.len();
    let (cols, _) = (1..=count).map(|cols| {
        let rows = count.div_ceil(cols);
        (cols, (area.w / cols as f32).min(area.h / rows as f32 * 0.82))
    }).max_by(|a, b| a.1.total_cmp(&b.1)).unwrap_or((1, 0.0));
    let rows = count.div_ceil(cols);
    let cell_w = area.w / cols as f32;
    let cell_h = area.h / rows as f32;
    for (i, l) in limits.iter().enumerate() {
        let x = area.x + (i % cols) as f32 * cell_w;
        let y = area.y + (i / cols) as f32 * cell_h;
        let small = (cell_w.min(cell_h) * 0.10).clamp(6.0, 13.0);
        let detailed = cell_h >= 88.0 && show_reset;
        let meta_h = small * if detailed { 3.8 } else { 2.5 };
        let radius = (cell_w * 0.42).min((cell_h - meta_h).max(4.0) * 0.45);
        let center_x = x + cell_w * 0.5;
        let center_y = y + ((cell_h - meta_h).max(4.0)) * 0.5;
        let stroke = (radius * 0.16).clamp(1.5, 13.0);
        let used = l["percent"].as_f64().unwrap_or_default().clamp(0.0, 100.0);
        let col = sev_color(l["severity"].as_str().unwrap_or("normal"), accent);
        let start = -FRAC_PI_2;
        arc(center_x, center_y, radius, stroke, start, start + TAU, cx.track());
        if used > 0.0 {
            arc(center_x, center_y, radius, stroke, start, start + TAU * used as f32 / 100.0, col);
        }
        if let Some(f) = elapsed_fraction(l["resets_at"].as_i64(), l["window_s"].as_i64(), now) {
            let (sin, cos) = (start + TAU * f as f32).sin_cos();
            line(center_x + cos * (radius - stroke), center_y + sin * (radius - stroke),
                center_x + cos * (radius + stroke), center_y + sin * (radius + stroke), 1.7, cx.fg());
        }
        let value_size = (radius * 0.58).clamp(7.0, 36.0);
        cx.fonts.draw_fit(&format!("{used:.0}%"), center_x, center_y + value_size * 0.34,
            value_size, radius * 1.55, 0.5, Weight::Bold, cx.fg());
        let label = localized_label(lang(), l);
        let baseline = y + cell_h - meta_h + small;
        cx.fonts.draw_fit(&label, center_x, baseline, small, cell_w - 4.0, 0.5, Weight::Bold, cx.fg());
        let left = remaining(l).map(|v| format!("{v:.0}% {}", t("p.quota.left").to_lowercase())).unwrap_or_else(|| "—".into());
        cx.fonts.draw_fit(&left, center_x, baseline + small * 1.15, small * 0.88, cell_w - 4.0, 0.5, Weight::Regular, cx.muted());
        if detailed {
            let reset = l["resets_at"].as_i64().filter(|&time| time > now)
                .map(|time| t_args("p.quota.reset", &[("time", &duration(time - now))]))
                .unwrap_or_default();
            cx.fonts.draw_fit(&reset, center_x, baseline + small * 2.3, small * 0.85, cell_w - 4.0, 0.5, Weight::Regular, cx.muted());
        }
    }
}

fn draw_card(cx: &DrawCtx, r: Rect, c: &Value, session: Option<&Value>, now: i64, show_extra: bool, show_reset: bool, rings: bool, compact_tile: bool) {
    let accent = match c["id"].as_str() {
        Some("claude") => color([0xff, 0x99, 0x72]),
        Some("codex") => color([0x67, 0xc9, 0xff]),
        _ => cx.accent(),
    };
    let surface = crate::ui::icons::tile_fill(color(cx.pal.card()), accent, 0.054);
    rounded_rect(r, cx.radius, surface);
    let p = r.inset(if r.h >= 200.0 { 14.0 } else if r.h < 125.0 { 4.0 } else { 8.0 });
    let limits = c["limits"].as_array().map(|l| l.as_slice()).unwrap_or_default();
    let err = c["error"].as_str().or_else(|| limits.is_empty().then_some(""));
    let compact = compact_tile || p.h < 130.0 || p.w < 125.0;
    // Prioritise both primary readings in a tiny tile. Keep the stale-data
    // indicator even when secondary details cannot fit.
    let session = session.filter(|s| !compact && s.is_object());
    let show_reset = show_reset && !compact;
    let show_extra = show_extra && !compact;
    let extra = c["extra"].as_str().filter(|_| show_extra);
    let footer_h = if compact { 10.0 } else { 15.0 };
    let reserve = footer_h * (usize::from(extra.is_some()) + usize::from(err.is_some()) + usize::from(session.is_some())) as f32;
    let head = if compact { 16.0 } else if p.h >= 170.0 { 30.0 } else { 22.0 };
    let extra_h = if show_extra && !rings { limits.len().saturating_sub(2) as f32 * 17.0 } else { 0.0 };
    let available = p.h - head - reserve - extra_h;
    let ids = plan_windows(limits);
    let primary_provider = matches!(c["id"].as_str(), Some("claude" | "codex"));
    let pair = paired_limits(limits).is_some() || primary_provider && (limits.is_empty() || ids.iter().any(Option::is_some));
    let name = c["name"].as_str().unwrap_or("?");
    let plan = c["plan"].as_str().unwrap_or("");
    let info = if rings {
        t("p.quota.used").to_owned()
    } else if !limits.is_empty() || pair {
        if plan.is_empty() || p.w < 215.0 { t("p.quota.left").to_owned() } else { format!("{plan}   ·   {}", t("p.quota.left")) }
    } else { plan.to_owned() };
    let size = if compact { 10.5 } else if head == 30.0 { 18.0 } else { 14.0 };
    let icon = if compact { 12.0 } else { 19.0 };
    let shift = icon + 4.0;
    let info_size = if compact { 8.0 } else { 12.0 };
    let pw = (p.w * 0.43).min(cx.fonts.width(&info, info_size, Weight::Regular) + 2.0);
    let center_y = p.y + if compact { 7.0 } else { 9.0 };
    crate::ui::icons::draw(if c["id"] == "claude" { "sun" } else { "terminal" }, p.x + icon * 0.5, center_y, icon, accent);
    cx.fonts.draw_fit(name, p.x + shift, center_y + size * 0.34, size, (p.w - pw - shift - 3.0).max(8.0), 0.0, Weight::Bold, cx.fg());
    cx.fonts.draw_fit(&info, p.right(), center_y + info_size * 0.34, info_size, pw, 1.0, Weight::Regular, cx.muted());
    let mut y = p.y + head;
    if limits.is_empty() && (rings || !pair) {
        quota_notice(cx, Rect::new(p.x, y, p.w, (p.bottom() - y).max(0.0)), t(status_key(err.unwrap_or(""))));
        return;
    }
    if rings {
        let selected: Vec<&Value> = if show_extra {
            limits.iter().collect()
        } else if let Some([a, b]) = paired_limits(limits) {
            vec![&limits[a], &limits[b]]
        } else { limits.iter().take(2).collect() };
        draw_original_rings(cx, Rect::new(p.x, y, p.w, available.max(0.0)), &selected, now, accent, show_reset);
    } else if pair && available >= 20.0 {
        draw_windows(cx, Rect::new(p.x, y, p.w, available), ids.map(|i| i.map(|i| &limits[i])), now, accent, show_reset);
        y += available;
        for (i, l) in limits.iter().enumerate() {
            if show_extra && !ids.contains(&Some(i)) {
                let extra = format!("{}   {:.0}%", localized_label(lang(), l), remaining(l).unwrap_or_default());
                cx.fonts.draw_fit(&extra, p.x, y + 12.0, 12.0, p.w, 0.0, Weight::Regular, cx.muted());
                y += 17.0;
            }
        }
    } else {
        draw_bars(cx, p, y, reserve, limits, now, show_reset);
    }
    let mut by = p.bottom();
    if let Some(s) = session.filter(|s| s.is_object()) {
        let mut parts = Vec::new();
        if let Some(m) = s["model"].as_str() {
            parts.push(m.to_string());
        }
        if let Some(f) = s["folder"].as_str() {
            parts.push(f.to_string());
        }
        if let (Some(u), Some(wd)) = (s["context_used"].as_f64(), s["context_window"].as_f64().filter(|w| *w > 0.0)) {
            parts.push(format!("ctx {} / {}", fmt_count(u), fmt_count(wd)));
        }
        if !parts.is_empty() {
            cx.fonts.draw_aligned(&parts.join(" · "), p.x, by - 2.0, p.w, 11.0, Align::Left, Weight::Regular, cx.muted());
            by -= 14.0;
        }
    }
    if let Some(x) = extra {
        cx.fonts.draw_aligned(x, p.x, by - 2.0, p.w, 11.0, Align::Left, Weight::Regular, cx.muted());
        by -= 14.0;
    }
    if let Some(e) = err {
        let msg = if limits.is_empty() { t(status_key(e)).to_owned() }
        else if compact { t("p.quota.stale").to_owned() }
        else { format!("{} · {}", t("p.quota.stale"), t(status_key(e))) };
        cx.fonts.draw_fit(&msg, p.x+p.w*0.5, by - 2.0, if compact { 8.0 } else { 10.0 }, p.w, 0.5, Weight::Regular, color(WARN));
    }
}

fn draw_bars(cx: &DrawCtx, p: Rect, mut y: f32, reserve: f32, limits: &[Value], now: i64, show_reset: bool) {
    let avail = (p.bottom() - y - reserve).max(10.0);
    let row_h = (avail / limits.len() as f32).clamp(27.0, 56.0);
    let detailed = row_h >= 40.0;
    for l in limits {
        if y + row_h > p.bottom() - reserve + 1.0 {
            break;
        }
        let pct = l["percent"].as_f64().unwrap_or(0.0);
        let col = sev_color(l["severity"].as_str().unwrap_or("normal"), cx.accent());
        let label = localized_label(lang(), l);
        let pct_text = remaining(l).map_or_else(|| "—".into(), |left| format!("{left:.0}%"));
        let pw = cx.fonts.width(&pct_text, 14.0, Weight::Bold);
        cx.fonts.draw_aligned(&label, p.x, y + 12.0, p.w - pw - 8.0, 12.0, Align::Left, Weight::Regular, cx.muted());
        cx.fonts.draw(&pct_text, p.right() - pw, y + 13.0, 14.0, Weight::Bold, col);
        let bar = Rect::new(p.x, y + 19.0, p.w, 6.0);
        progress_bar(bar, (remaining(l).unwrap_or(0.0) / 100.0) as f32, cx.track(), col);
        if let Some(f) = elapsed_fraction(l["resets_at"].as_i64(), l["window_s"].as_i64(), now) {
            let x = bar.x + bar.w * (1.0 - f as f32);
            line(x, bar.y - 3.0, x, bar.bottom() + 3.0, 2.0, with_alpha(cx.pal.fg, 0.85));
        }
        if detailed && show_reset {
            let mut sub = String::new();
            if let Some(rs) = l["resets_at"].as_i64().filter(|r| *r > now) {
                sub = t_args("p.quota.reset", &[("time", &duration(rs-now))]);
            } else if let Some(d) = l["desc"].as_str() {
                sub = d.to_string();
            }
            let elapsed = elapsed_fraction(l["resets_at"].as_i64(), l["window_s"].as_i64(), now);
            let mut sub_col = cx.muted();
            if let (Some(e), Some(ws)) = (elapsed, l["window_s"].as_i64()) {
                if let Some(out) = runs_out_in(pct, e, ws) {
                    sub = t_args("p.quota.full_in", &[("time", &duration(out))]);
                    sub_col = color(CRIT);
                }
            }
            if !sub.is_empty() {
                cx.fonts.draw_aligned(&sub, p.x, y + 38.0, p.w, 11.0, Align::Left, Weight::Regular, sub_col);
            }
        }
        y += row_h;
    }
}

struct QuotaRing;

impl WidgetImpl for QuotaRing {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        let r = cx.inner(rect);
        let data = match feed_or_message(w) {
            Ok(d) => d,
            Err(m) => return quota_notice(cx, r, t(status_key(&m))),
        };
        let id = w.opt_str("provider").unwrap_or("claude");
        let idx = w.opt_str("limit").and_then(|s| s.parse::<usize>().ok()).unwrap_or(0);
        let Some(card) = data["providers"].as_array().and_then(|a| a.iter().find(|c| c["id"].as_str() == Some(id))) else {
            return quota_notice(cx, r, t("p.quota.no_data"));
        };
        let name = card["name"].as_str().unwrap_or(id);
        let Some(l) = card["limits"].as_array().and_then(|l| l.get(idx)) else {
            let msg = t(status_key(card["error"].as_str().unwrap_or("")));
            cx.fonts.draw_aligned(name, r.x, r.y + 13.0, r.w, 13.0, Align::Center, Weight::Bold, cx.fg());
            return quota_notice(cx, Rect::new(r.x, r.y + 18.0, r.w, r.h - 18.0), msg);
        };
        let pct = l["percent"].as_f64().unwrap_or(0.0);
        let col = sev_color(l["severity"].as_str().unwrap_or("normal"), cx.accent());
        let label_h = 16.0;
        let d = (r.w.min(r.h - label_h * 2.0)).max(20.0);
        let (cxm, cym) = (r.x + r.w / 2.0, r.y + label_h + d / 2.0);
        let th = (d * 0.11).clamp(4.0, 12.0);
        let rad = d / 2.0 - th / 2.0;
        arc(cxm, cym, rad, th, 0.0, std::f32::consts::TAU * 0.9999, cx.track());
        let start = -std::f32::consts::FRAC_PI_2;
        if pct > 0.0 {
            arc(cxm, cym, rad, th, start, start + std::f32::consts::TAU * (pct / 100.0).clamp(0.0, 1.0) as f32 * 0.9999, col);
        }
        let now = unix_ms();
        if let Some(f) = elapsed_fraction(l["resets_at"].as_i64(), l["window_s"].as_i64(), now) {
            let a = start + std::f32::consts::TAU * f as f32;
            line(
                cxm + (rad - th * 0.9) * a.cos(),
                cym + (rad - th * 0.9) * a.sin(),
                cxm + (rad + th * 0.9) * a.cos(),
                cym + (rad + th * 0.9) * a.sin(),
                2.0,
                color(cx.pal.fg),
            );
        }
        cx.fonts.draw_fit(&format!("{pct:.0}%"), cxm, cym + d * 0.1, d * 0.28, d * 0.6, 0.5, Weight::Bold, col);
        let sub = l["resets_at"].as_i64().filter(|r| *r > now).map(|r| duration(r - now)).unwrap_or_default();
        if !sub.is_empty() && d > 70.0 {
            cx.fonts.draw_aligned(&sub, cxm - d / 2.0, cym + d * 0.28, d, 11.0, Align::Center, Weight::Regular, cx.muted());
        }
        cx.fonts.draw_aligned(name, r.x, r.y + 12.0, r.w, 12.0, Align::Center, Weight::Bold, cx.fg());
        cx.fonts.draw_aligned(
            &localized_label(lang(), l),
            r.x,
            r.bottom() - 2.0,
            r.w,
            11.0,
            Align::Center,
            Weight::Regular,
            cx.muted(),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quota_windows_use_duration_and_remaining_budget() {
        let limits = serde_json::json!([
            {"window_s":604800,"label":"Weekly · model","percent":20},
            {"window_s":604800,"label":"Weekly","percent":12},
            {"window_s":18000,"label":"5-hour","percent":100}
        ]);
        let rows = limits.as_array().unwrap();
        assert_eq!(paired_limits(rows), Some([2, 1]));
        assert_eq!(paired_limits(&rows[..2]), None);
        assert_eq!(remaining(&rows[1]), Some(88.0));
        assert_eq!(remaining(&rows[2]), Some(0.0));
        assert_eq!(remaining(&Value::Null), None);
        assert_eq!(plan_windows(&rows[..2]), [None, Some(1)]);
        assert_eq!(localized_label("ru", &rows[0]), "Неделя · model");
        assert_eq!(localized_label("ru", &rows[2]), "5 часов");
        assert_eq!(localized_label("ru", &rows[1]), "Неделя");
        assert_eq!(status_key("GET failed: http status: 429"), "p.quota.rate_limited");
    }

    #[test]
    fn pages_rotate_by_time_and_keep_everything_when_it_fits() {
        assert_eq!(page_window(3, 0, true, 8.0, 100.0), (0, 3));
        assert_eq!(page_window(2, 2, true, 8.0, 100.0), (0, 2));
        // 5 providers, 2 at a time -> pages of 2, 2, 1
        assert_eq!(page_window(5, 2, true, 8.0, 0.0), (0, 2));
        assert_eq!(page_window(5, 2, true, 8.0, 8.5), (2, 2));
        assert_eq!(page_window(5, 2, true, 8.0, 16.5), (4, 1));
        assert_eq!(page_window(5, 2, true, 8.0, 24.5), (0, 2));
        assert_eq!(page_window(5, 2, false, 8.0, 99.0), (0, 2));
    }
}
