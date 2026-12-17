//! `quotas`, `codexbar` (provider usage limits) and `quotaring` (one limit as a ring).
//! Data: feed `quotas:<providers>|true` (see the agent's `ai_code` provider).

use serde_json::Value;

use super::common::{
    elapsed_fraction, feed_or_message, fmt_count, fmt_span, message, runs_out_in, sev_color, unix_ms, CRIT, WARN,
};
use crate::core::layout::Rect;
use crate::ui::shapes::{arc, circle, color, line, progress_bar, rounded_rect, with_alpha};
use crate::ui::text::{Align, Weight};
use crate::widgets::{DrawCtx, WidgetImpl, WidgetRegistry, WidgetView};

pub fn register(reg: &mut WidgetRegistry) {
    reg.register("quotas", || Box::new(Quotas));
    reg.register("codexbar", || Box::new(Quotas));
    reg.register("quotaring", || Box::new(QuotaRing));
}

/// The cards to show: every provider of the option order that the feed returned.
pub fn selected_cards<'a>(data: &'a Value, w: &WidgetView) -> Vec<&'a Value> {
    let want: Vec<String> = w
        .options()
        .get("providers")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect())
        .unwrap_or_default();
    let cards = data["providers"].as_array().map(|a| a.as_slice()).unwrap_or_default();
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

struct Quotas;

impl WidgetImpl for Quotas {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        let r = cx.inner(rect);
        let data = match feed_or_message(w) {
            Ok(d) => d,
            Err(m) => return message(cx, r, &m, cx.muted()),
        };
        let cards = selected_cards(data, w);
        if cards.is_empty() {
            return message(cx, r, "Pick at least one provider in the widget options", cx.muted());
        }
        let list = w.opt_str("layout") == Some("list");
        let session = w.opt_bool("sessionDetails", true).then(|| &data["codex_session"]);
        let now = unix_ms();
        if list {
            draw_list(cx, r, &cards, now);
            return;
        }
        let size = w.opt_f64("pageSize", 2.0).max(0.0) as usize;
        let (first, n) = page_window(cards.len(), size, w.opt_bool("rotate", true), w.opt_f64("rotateInterval", 8.0), w.time);
        let shown = &cards[first..first + n];
        let dots = cards.len() > n;
        let body = if dots { Rect::new(r.x, r.y, r.w, r.h - 10.0) } else { r };
        // wide widgets put the cards side by side, tall ones stack them
        let gap = 8.0;
        let horizontal = body.w >= body.h * 1.1 && body.w / n as f32 >= 130.0;
        for (i, c) in shown.iter().enumerate() {
            let cr = if horizontal {
                let cw = (body.w - gap * (n as f32 - 1.0)) / n as f32;
                Rect::new(body.x + i as f32 * (cw + gap), body.y, cw, body.h)
            } else {
                let ch = (body.h - gap * (n as f32 - 1.0)) / n as f32;
                Rect::new(body.x, body.y + i as f32 * (ch + gap), body.w, ch)
            };
            let sess = (c["id"] == "codex").then_some(session).flatten();
            draw_card(cx, cr, c, sess, now);
        }
        if dots {
            let pages = cards.len().div_ceil(size.max(1));
            let cur = first / size.max(1);
            let total_w = pages as f32 * 10.0;
            for p in 0..pages {
                let col = if p == cur { cx.accent() } else { cx.track() };
                circle(r.x + (r.w - total_w) / 2.0 + p as f32 * 10.0 + 5.0, r.bottom() - 4.0, 2.5, col);
            }
        }
    }
}

fn draw_list(cx: &DrawCtx, r: Rect, cards: &[&Value], now: i64) {
    let row_h = (r.h / cards.len() as f32).clamp(26.0, 44.0);
    for (i, c) in cards.iter().enumerate() {
        let y = r.y + i as f32 * row_h;
        if y + row_h > r.bottom() + 1.0 {
            break;
        }
        let name = c["name"].as_str().unwrap_or("?");
        let nw = (r.w * 0.28).min(120.0);
        cx.fonts.draw_aligned(name, r.x, y + row_h * 0.62, nw, 13.0, Align::Left, Weight::Bold, cx.fg());
        let Some(l) = c["limits"].as_array().and_then(|l| l.first()) else {
            let msg = c["error"].as_str().unwrap_or("no data");
            cx.fonts.draw_aligned(msg, r.x + nw + 6.0, y + row_h * 0.62, r.w - nw - 6.0, 11.0, Align::Left, Weight::Regular, color(WARN));
            continue;
        };
        let pct = l["percent"].as_f64().unwrap_or(0.0);
        let col = sev_color(l["severity"].as_str().unwrap_or("normal"), cx.accent());
        let pw = 44.0;
        let bar = Rect::new(r.x + nw + 6.0, y + row_h * 0.5 - 3.0, (r.w - nw - pw - 14.0).max(20.0), 6.0);
        progress_bar(bar, (pct / 100.0) as f32, cx.track(), col);
        pace_tick(cx, bar, l, now);
        cx.fonts.draw_aligned(&format!("{pct:.0}%"), bar.right() + 6.0, y + row_h * 0.62, pw, 13.0, Align::Right, Weight::Bold, col);
    }
}

/// Marks how far the window has passed on `bar`.
fn pace_tick(cx: &DrawCtx, bar: Rect, limit: &Value, now: i64) {
    if let Some(f) = elapsed_fraction(limit["resets_at"].as_i64(), limit["window_s"].as_i64(), now) {
        let x = bar.x + bar.w * f as f32;
        line(x, bar.y - 3.0, x, bar.bottom() + 3.0, 2.0, with_alpha(cx.pal.fg, 0.85));
    }
}

fn draw_card(cx: &DrawCtx, r: Rect, c: &Value, session: Option<&Value>, now: i64) {
    rounded_rect(r, cx.radius * 0.6, color(crate::core::model::mix(cx.pal.card(), cx.pal.fg, 0.06)));
    let p = r.inset(9.0);
    let name = c["name"].as_str().unwrap_or("?");
    let plan = c["plan"].as_str().unwrap_or("");
    let pw = if plan.is_empty() { 0.0 } else { (p.w * 0.45).min(cx.fonts.width(plan, 11.0, Weight::Regular) + 2.0) };
    cx.fonts.draw_aligned(name, p.x, p.y + 14.0, p.w - pw - 6.0, 15.0, Align::Left, Weight::Bold, cx.fg());
    if pw > 0.0 {
        cx.fonts.draw_aligned(plan, p.right() - pw, p.y + 13.0, pw, 11.0, Align::Right, Weight::Regular, cx.muted());
    }
    let mut y = p.y + 24.0;
    let limits = c["limits"].as_array().map(|l| l.as_slice()).unwrap_or_default();
    let err = c["error"].as_str();
    if limits.is_empty() {
        let msg = err.unwrap_or("No data");
        message(cx, Rect::new(p.x, y, p.w, (p.bottom() - y).max(0.0)), msg, color(WARN));
        return;
    }
    let reserve = 14.0 * (usize::from(c["extra"].is_string()) + usize::from(err.is_some()) + usize::from(session.is_some_and(Value::is_object))) as f32;
    let avail = (p.bottom() - y - reserve).max(10.0);
    let row_h = (avail / limits.len() as f32).clamp(22.0, 56.0);
    let detailed = row_h >= 40.0;
    for l in limits {
        if y + row_h > p.bottom() - reserve + 1.0 {
            break;
        }
        let pct = l["percent"].as_f64().unwrap_or(0.0);
        let col = sev_color(l["severity"].as_str().unwrap_or("normal"), cx.accent());
        let label = l["label"].as_str().unwrap_or("Limit");
        let pct_text = format!("{pct:.0}%");
        let pw = cx.fonts.width(&pct_text, 14.0, Weight::Bold);
        cx.fonts.draw_aligned(label, p.x, y + 12.0, p.w - pw - 8.0, 12.0, Align::Left, Weight::Regular, cx.muted());
        cx.fonts.draw(&pct_text, p.right() - pw, y + 13.0, 14.0, Weight::Bold, col);
        let bar = Rect::new(p.x, y + 19.0, p.w, 6.0);
        progress_bar(bar, (pct / 100.0) as f32, cx.track(), col);
        pace_tick(cx, bar, l, now);
        if detailed {
            let mut sub = String::new();
            if let Some(rs) = l["resets_at"].as_i64().filter(|r| *r > now) {
                sub = format!("resets in {}", fmt_span(rs - now));
            } else if let Some(d) = l["desc"].as_str() {
                sub = d.to_string();
            }
            let elapsed = elapsed_fraction(l["resets_at"].as_i64(), l["window_s"].as_i64(), now);
            let mut sub_col = cx.muted();
            if let (Some(e), Some(ws)) = (elapsed, l["window_s"].as_i64()) {
                if let Some(out) = runs_out_in(pct, e, ws) {
                    sub = format!("full in {} at this pace", fmt_span(out));
                    sub_col = color(CRIT);
                }
            }
            if !sub.is_empty() {
                cx.fonts.draw_aligned(&sub, p.x, y + 38.0, p.w, 11.0, Align::Left, Weight::Regular, sub_col);
            }
        }
        y += row_h;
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
    if let Some(x) = c["extra"].as_str() {
        cx.fonts.draw_aligned(x, p.x, by - 2.0, p.w, 11.0, Align::Left, Weight::Regular, cx.muted());
        by -= 14.0;
    }
    if let Some(e) = err {
        cx.fonts.draw_aligned(&format!("stale: {e}"), p.x, by - 2.0, p.w, 10.0, Align::Left, Weight::Regular, color(WARN));
    }
}

struct QuotaRing;

impl WidgetImpl for QuotaRing {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        let r = cx.inner(rect);
        let data = match feed_or_message(w) {
            Ok(d) => d,
            Err(m) => return message(cx, r, &m, cx.muted()),
        };
        let id = w.opt_str("provider").unwrap_or("claude");
        let idx = w.opt_str("limit").and_then(|s| s.parse::<usize>().ok()).unwrap_or(0);
        let Some(card) = data["providers"].as_array().and_then(|a| a.iter().find(|c| c["id"].as_str() == Some(id))) else {
            return message(cx, r, "No data", cx.muted());
        };
        let name = card["name"].as_str().unwrap_or(id);
        let Some(l) = card["limits"].as_array().and_then(|l| l.get(idx)) else {
            let msg = card["error"].as_str().unwrap_or("This limit does not exist");
            cx.fonts.draw_aligned(name, r.x, r.y + 13.0, r.w, 13.0, Align::Center, Weight::Bold, cx.fg());
            return message(cx, Rect::new(r.x, r.y + 18.0, r.w, r.h - 18.0), msg, color(WARN));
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
        let sub = l["resets_at"].as_i64().filter(|r| *r > now).map(|r| fmt_span(r - now)).unwrap_or_default();
        if !sub.is_empty() && d > 70.0 {
            cx.fonts.draw_aligned(&sub, cxm - d / 2.0, cym + d * 0.28, d, 11.0, Align::Center, Weight::Regular, cx.muted());
        }
        cx.fonts.draw_aligned(name, r.x, r.y + 12.0, r.w, 12.0, Align::Center, Weight::Bold, cx.fg());
        cx.fonts.draw_aligned(
            l["label"].as_str().unwrap_or(""),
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
