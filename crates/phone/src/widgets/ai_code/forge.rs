//! `github`, `gitea` (review requests, own pull requests with CI, notifications) and
//! `github-stars` (star counts with changes). Feeds `github:..`, `gitea:..`, `stars:..`.

use serde_json::Value;

use super::common::{feed_or_message, fmt_ago, fmt_delta, message, unix_ms, CRIT, GOOD, WARN};
use crate::core::layout::Rect;
use crate::ui::shapes::{circle, color, line};
use crate::ui::text::{Align, Weight};
use crate::widgets::{DrawCtx, WidgetImpl, WidgetRegistry, WidgetView};

pub fn register(reg: &mut WidgetRegistry) {
    reg.register("github", || Box::new(Forge { name: "GitHub" }));
    reg.register("gitea", || Box::new(Forge { name: "Gitea" }));
    reg.register("github-stars", || Box::new(Stars));
}

/// Colour class of a CI state word (GitHub rollup `SUCCESS`, Gitea mapped to the same words).
pub fn ci_color(ci: Option<&str>) -> Option<[u8; 3]> {
    match ci? {
        "SUCCESS" => Some(GOOD),
        "FAILURE" | "ERROR" => Some(CRIT),
        "PENDING" | "EXPECTED" => Some(WARN),
        _ => None,
    }
}

/// Short label of a review decision.
pub fn review_label(r: Option<&str>) -> Option<(&'static str, [u8; 3])> {
    match r? {
        "APPROVED" => Some(("approved", GOOD)),
        "CHANGES_REQUESTED" => Some(("changes", CRIT)),
        "REVIEW_REQUIRED" => Some(("review", WARN)),
        _ => None,
    }
}

/// How many rows each non-empty section gets when `capacity` rows fit in all.
pub fn share_rows(lens: &[usize], capacity: usize) -> Vec<usize> {
    let mut left = capacity;
    let mut remaining = lens.iter().filter(|l| **l > 0).count();
    lens.iter()
        .map(|&l| {
            if l == 0 {
                return 0;
            }
            let fair = left.div_ceil(remaining.max(1));
            let take = l.min(fair);
            left -= take.min(left);
            remaining -= 1;
            take
        })
        .collect()
}

struct Forge {
    name: &'static str,
}

impl WidgetImpl for Forge {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        let r = cx.inner(rect);
        if w.feed_ids().is_empty() {
            let hint = if self.name == "Gitea" {
                "Set the Gitea server address and the token secret in the widget options"
            } else {
                "Set the token secret in the widget options"
            };
            return message(cx, r, hint, cx.muted());
        }
        let d = match feed_or_message(w) {
            Ok(d) => d,
            Err(m) => return message(cx, r, &m, color(WARN)),
        };
        let now = unix_ms();
        // header: name, user, unread notifications
        let user = d["user"].as_str().unwrap_or("");
        cx.fonts.draw(self.name, r.x, r.y + 14.0, 15.0, Weight::Bold, cx.fg());
        let nw = cx.fonts.width(self.name, 15.0, Weight::Bold);
        cx.fonts.draw_aligned(user, r.x + nw + 8.0, r.y + 13.0, (r.w * 0.4).max(0.0), 12.0, Align::Left, Weight::Regular, cx.muted());
        let unread = d["notifications"].as_i64().unwrap_or(0);
        if unread > 0 {
            let t = format!("{unread} unread");
            cx.fonts.draw_aligned(&t, r.x, r.y + 13.0, r.w, 12.0, Align::Right, Weight::Bold, cx.accent());
        }
        let reviews = d["review_requests"].as_array().map(|a| a.as_slice()).unwrap_or_default();
        let mine = d["my_prs"].as_array().map(|a| a.as_slice()).unwrap_or_default();
        let notes = if w.opt_bool("notifications", false) { d["notes"].as_array().map(|a| a.as_slice()).unwrap_or_default() } else { &[] };
        if reviews.is_empty() && mine.is_empty() && notes.is_empty() {
            let body = Rect::new(r.x, r.y + 22.0, r.w, r.h - 22.0);
            return message(cx, body, "Nothing waiting for you", cx.muted());
        }
        let (head_h, row_h) = (18.0, 22.0);
        let sections = [("Review requests", reviews), ("Your pull requests", mine), ("Notifications", notes)];
        let lens: Vec<usize> = sections.iter().map(|s| s.1.len()).collect();
        let used_heads = lens.iter().filter(|l| **l > 0).count() as f32 * head_h;
        let capacity = (((r.h - 24.0 - used_heads) / row_h).floor().max(0.0)) as usize;
        let take = share_rows(&lens, capacity);
        let mut y = r.y + 24.0;
        for ((title, rows), n) in sections.iter().zip(take) {
            if rows.is_empty() || n == 0 {
                continue;
            }
            let t = format!("{title} ({})", rows.len());
            cx.fonts.draw_aligned(&t, r.x, y + 12.0, r.w, 11.0, Align::Left, Weight::Bold, cx.muted());
            y += head_h;
            for item in rows.iter().take(n) {
                draw_item(cx, Rect::new(r.x, y, r.w, row_h), item, *title == "Notifications", now);
                y += row_h;
            }
        }
    }
}

fn draw_item(cx: &DrawCtx, r: Rect, it: &Value, note: bool, now: i64) {
    let base = r.y + r.h / 2.0 + 5.0;
    let mut x = r.x;
    if let Some(c) = ci_color(it["ci"].as_str()) {
        circle(x + 4.0, r.y + r.h / 2.0, 4.0, color(c));
        x += 12.0;
    } else if it["draft"].as_bool() == Some(true) {
        circle(x + 4.0, r.y + r.h / 2.0, 3.5, cx.muted());
        x += 12.0;
    }
    // right column: review state / author / age
    let right = if let Some((t, c)) = review_label(it["review"].as_str()) {
        Some((t.to_string(), color(c)))
    } else if note {
        it["updated"].as_i64().filter(|u| *u > 0).map(|u| (fmt_ago(now, u), cx.muted()))
    } else {
        it["author"].as_str().map(|a| (a.to_string(), cx.muted()))
    };
    let mut rw = 0.0;
    if let Some((t, c)) = &right {
        rw = cx.fonts.width(t, 11.0, Weight::Regular).min(r.w * 0.3);
        cx.fonts.draw_aligned(t, r.right() - rw, base - 1.0, rw, 11.0, Align::Right, Weight::Regular, *c);
    }
    let repo = it["repo"].as_str().unwrap_or("");
    let short = repo.rsplit('/').next().unwrap_or(repo);
    let number = it["number"].as_i64().filter(|n| *n > 0);
    let prefix = match number {
        Some(n) => format!("{short}#{n}"),
        None => short.to_string(),
    };
    let pw = cx.fonts.width(&prefix, 12.0, Weight::Bold).min(r.w * 0.35);
    cx.fonts.draw_aligned(&prefix, x, base, pw, 12.0, Align::Left, Weight::Bold, cx.accent());
    let tx = x + pw + 6.0;
    cx.fonts.draw_aligned(it["title"].as_str().unwrap_or(""), tx, base, (r.right() - rw - 8.0 - tx).max(0.0), 13.0, Align::Left, Weight::Regular, cx.fg());
}

struct Stars;

impl WidgetImpl for Stars {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        let r = cx.inner(rect);
        if w.feed_ids().is_empty() {
            return message(cx, r, "Add repositories (owner/name) in the widget options", cx.muted());
        }
        let d = match feed_or_message(w) {
            Ok(d) => d,
            Err(m) => return message(cx, r, &m, color(WARN)),
        };
        let repos = d["repos"].as_array().map(|a| a.as_slice()).unwrap_or_default();
        if repos.is_empty() {
            return message(cx, r, "No repositories", cx.muted());
        }
        let changes = w.opt_bool("changes", true);
        let row_h = (r.h / repos.len() as f32).clamp(22.0, 64.0);
        for (i, e) in repos.iter().enumerate() {
            let y = r.y + i as f32 * row_h;
            if y + row_h > r.bottom() + 1.0 {
                break;
            }
            if i > 0 {
                line(r.x, y, r.right(), y, 1.0, cx.track());
            }
            let repo = e["repo"].as_str().unwrap_or("?");
            let stars = e["stars"].as_i64();
            let two_lines = changes && row_h >= 40.0;
            let mid = y + row_h / 2.0;
            let count = stars.map_or_else(|| "-".to_string(), group_thousands);
            let size = (row_h * 0.42).clamp(13.0, 26.0);
            let cw = cx.fonts.width(&count, size, Weight::Bold);
            cx.fonts.draw(&count, r.right() - cw, if two_lines { mid - 1.0 } else { mid + size * 0.35 }, size, Weight::Bold, cx.accent());
            let name_w = r.w - cw - 10.0;
            let name = if r.w > 260.0 { repo } else { repo.rsplit('/').next().unwrap_or(repo) };
            cx.fonts.draw_aligned(name, r.x, if two_lines { mid - 2.0 } else { mid + 5.0 }, name_w, 14.0, Align::Left, Weight::Bold, cx.fg());
            if let Some(err) = e["error"].as_str() {
                cx.fonts.draw_aligned(err, r.x, mid + 14.0, r.w, 11.0, Align::Left, Weight::Regular, color(WARN));
            } else if two_lines {
                let t = change_text(e);
                if !t.is_empty() {
                    cx.fonts.draw_aligned(&t, r.x, mid + 14.0, r.w, 11.0, Align::Left, Weight::Regular, change_color(cx, e));
                }
            } else if changes {
                if let Some(dday) = e["day"].as_i64().filter(|d| *d != 0) {
                    let t = fmt_delta(dday);
                    let tw = cx.fonts.width(&t, 11.0, Weight::Regular);
                    cx.fonts.draw(&t, r.right() - cw - tw - 8.0, mid + 4.0, 11.0, Weight::Regular, change_color(cx, e));
                }
            }
        }
    }
}

fn change_color(cx: &DrawCtx, e: &Value) -> macroquad::prelude::Color {
    match e["day"].as_i64().or_else(|| e["week"].as_i64()) {
        Some(d) if d > 0 => color(GOOD),
        Some(d) if d < 0 => color(CRIT),
        _ => cx.muted(),
    }
}

/// `+3 today  ·  +12 week`, parts left out when there is no history yet.
pub fn change_text(e: &Value) -> String {
    let mut parts = Vec::new();
    if let Some(d) = e["day"].as_i64() {
        parts.push(format!("{} today", fmt_delta(d)));
    }
    if let Some(wk) = e["week"].as_i64() {
        parts.push(format!("{} week", fmt_delta(wk)));
    }
    parts.join("  ·  ")
}

/// `12,345`.
pub fn group_thousands(n: i64) -> String {
    let s = n.abs().to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    if n < 0 {
        format!("-{out}")
    } else {
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn rows_are_shared_fairly() {
        assert_eq!(share_rows(&[5, 5, 5], 6), vec![2, 2, 2]);
        assert_eq!(share_rows(&[1, 8, 0], 6), vec![1, 5, 0]);
        assert_eq!(share_rows(&[3, 3], 0), vec![0, 0]);
        assert_eq!(share_rows(&[0, 2], 10), vec![0, 2]);
    }

    #[test]
    fn labels_and_numbers() {
        assert_eq!(group_thousands(1234567), "1,234,567");
        assert_eq!(group_thousands(12), "12");
        assert_eq!(change_text(&json!({"day": 3, "week": -1})), "+3 today  ·  -1 week");
        assert_eq!(change_text(&json!({"day": null, "week": null})), "");
        assert!(ci_color(Some("FAILURE")).is_some());
        assert!(ci_color(None).is_none());
        assert_eq!(review_label(Some("APPROVED")).unwrap().0, "approved");
    }
}
