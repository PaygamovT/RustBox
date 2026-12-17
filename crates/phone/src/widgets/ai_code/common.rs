//! Helpers of the ai-code widgets: colours, number/time formatting, quota pace maths and the
//! status line the `clock` widget shows.

use macroquad::prelude::Color;
use serde_json::Value;

use crate::core::layout::Rect;
use crate::ui::shapes::color;
use crate::ui::text::{Align, Weight};
use crate::widgets::{DrawCtx, WidgetView};

pub const WARN: [u8; 3] = [0xff, 0x9f, 0x43];
pub const CRIT: [u8; 3] = [0xff, 0x5c, 0x5c];
pub const GOOD: [u8; 3] = [0x4c, 0xd9, 0x7a];

/// Colour of a severity word (`normal` -> the accent).
pub fn sev_color(sev: &str, accent: Color) -> Color {
    match sev {
        "critical" => color(CRIT),
        "warning" => color(WARN),
        _ => accent,
    }
}

/// Wall clock of the phone in unix milliseconds.
pub fn unix_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

/// `3h 12m`, `2d 4h`, `45m`, `<1m`.
pub fn fmt_span(ms: i64) -> String {
    let m = ms.max(0) / 60_000;
    match m {
        0 => "<1m".into(),
        1..=59 => format!("{m}m"),
        60..=1439 => format!("{}h {}m", m / 60, m % 60),
        _ => format!("{}d {}h", m / 1440, (m % 1440) / 60),
    }
}

/// `1.2k`, `3.4M`, `87`.
pub fn fmt_count(n: f64) -> String {
    let a = n.abs();
    if a >= 1e9 {
        format!("{:.1}B", n / 1e9)
    } else if a >= 1e6 {
        format!("{:.1}M", n / 1e6)
    } else if a >= 1e4 {
        format!("{:.0}k", n / 1e3)
    } else if a >= 1e3 {
        format!("{:.1}k", n / 1e3)
    } else {
        format!("{n:.0}")
    }
}

/// `+12` / `-3` / `0`.
pub fn fmt_delta(n: i64) -> String {
    if n > 0 {
        format!("+{n}")
    } else {
        n.to_string()
    }
}

/// How much of the limit's window has passed (`0..=1`), from the reset time and window length.
pub fn elapsed_fraction(resets_at: Option<i64>, window_s: Option<i64>, now: i64) -> Option<f64> {
    let (r, w) = (resets_at?, window_s.filter(|w| *w > 0)? * 1000);
    Some(((now - (r - w)) as f64 / w as f64).clamp(0.0, 1.0))
}

/// Burn-rate forecast: milliseconds until the limit is full when usage keeps its pace, only when
/// that happens before the window resets.
pub fn runs_out_in(percent: f64, elapsed: f64, window_s: i64) -> Option<i64> {
    if percent <= 0.0 || percent >= 100.0 || elapsed < 0.03 {
        return None;
    }
    let spent_ms = elapsed * window_s as f64 * 1000.0;
    let left_ms = (100.0 - percent) / (percent / spent_ms);
    let window_left = (1.0 - elapsed) * window_s as f64 * 1000.0;
    (left_ms < window_left).then_some(left_ms as i64)
}

/// The text to show instead of a widget whose feed has no data yet / failed.
pub fn feed_or_message<'a>(w: &'a WidgetView) -> Result<&'a Value, String> {
    match w.first_feed() {
        None => Err("Loading...".into()),
        Some(f) if f.ok => Ok(&f.data),
        Some(f) => Err(f.error.clone().unwrap_or_else(|| "Unavailable".into())),
    }
}

/// Centred, word-wrapped muted message.
pub fn message(cx: &DrawCtx, r: Rect, text: &str, col: Color) {
    let size = 13.0;
    let lines = cx.fonts.wrap(text, size, r.w, Weight::Regular);
    let h = lines.len() as f32 * size * 1.35;
    let mut y = r.y + (r.h - h) / 2.0 + size;
    for l in lines.iter().take(((r.h / (size * 1.35)) as usize).max(1)) {
        cx.fonts.draw_aligned(l, r.x, y, r.w, size, Align::Center, Weight::Regular, col);
        y += size * 1.35;
    }
}

/// `45s`, `12m`, `3h`, `2d` since `then` (ms) for a row's age column.
pub fn fmt_ago(now: i64, then: i64) -> String {
    let s = ((now - then) / 1000).max(0);
    match s {
        0..=59 => format!("{s}s"),
        60..=3599 => format!("{}m", s / 60),
        3600..=86_399 => format!("{}h", s / 3600),
        _ => format!("{}d", s / 86_400),
    }
}

/// Status line of the `clock`: `Claude 42% · Codex 12%` from the `quotas` feed of the clock (the
/// first limit of each provider that has a reading; providers that are not supported or have no
/// data are skipped).
pub fn quota_line(data: &Value) -> Option<String> {
    let parts: Vec<String> = data["providers"]
        .as_array()?
        .iter()
        .filter_map(|p| {
            let l = p["limits"].as_array()?.first()?;
            Some(format!("{} {:.0}%", p["name"].as_str()?, l["percent"].as_f64()?))
        })
        .collect();
    (!parts.is_empty()).then(|| parts.join("  ·  "))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn spans_and_counts() {
        assert_eq!(fmt_span(30_000), "<1m");
        assert_eq!(fmt_span(45 * 60_000), "45m");
        assert_eq!(fmt_span(192 * 60_000), "3h 12m");
        assert_eq!(fmt_span(52 * 3_600_000), "2d 4h");
        assert_eq!(fmt_count(87.0), "87");
        assert_eq!(fmt_count(1234.0), "1.2k");
        assert_eq!(fmt_count(25_000.0), "25k");
        assert_eq!(fmt_count(3_400_000.0), "3.4M");
        assert_eq!(fmt_delta(4), "+4");
        assert_eq!(fmt_delta(-2), "-2");
        assert_eq!(fmt_ago(10_000_000, 9_940_000), "1m");
    }

    #[test]
    fn pace_and_forecast() {
        // 5 hour window, resets in 1 hour -> 80 % elapsed
        let now = 1_000_000_000;
        let f = elapsed_fraction(Some(now + 3_600_000), Some(18_000), now).unwrap();
        assert!((f - 0.8).abs() < 1e-9);
        assert!(elapsed_fraction(None, Some(18_000), now).is_none());
        // 50 % used after 40 % of the window: full in 40 % more of the window... before the reset
        let out = runs_out_in(50.0, 0.4, 18_000).unwrap();
        assert!((out as f64 - 0.4 * 18_000_000.0).abs() < 1.0);
        // 10 % used after 80 %: never runs out
        assert!(runs_out_in(10.0, 0.8, 18_000).is_none());
        assert!(runs_out_in(0.0, 0.5, 18_000).is_none());
        assert!(runs_out_in(30.0, 0.01, 18_000).is_none());
    }

    #[test]
    fn clock_line_skips_cards_without_readings() {
        let d = json!({"providers": [
            {"name": "Claude", "limits": [{"percent": 42.4}, {"percent": 80.0}]},
            {"name": "Grok", "limits": [], "error": "Not supported"},
            {"name": "Codex", "limits": [{"percent": 12.0}]}]});
        assert_eq!(quota_line(&d).unwrap(), "Claude 42%  ·  Codex 12%");
        assert!(quota_line(&json!({"providers": []})).is_none());
        assert!(quota_line(&Value::Null).is_none());
    }
}
