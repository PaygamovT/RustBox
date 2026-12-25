//! Pure logic of the deck-audio widgets (no drawing): device selection, label lists, fader layout
//! and value mapping. Everything here is unit tested without a GL context.

use serde_json::Value;

use crate::core::layout::Rect;

/// The device of `list` (feed `outputs` / `inputs`) a widget option selects: id, exact name or part
/// of the name; blank = the default one.
pub fn pick_device<'a>(list: &'a [Value], sel: &str) -> Option<&'a Value> {
    let sel = sel.trim();
    if sel.is_empty() {
        return list
            .iter()
            .find(|d| d["console"].as_bool() == Some(true))
            .or_else(|| list.iter().find(|d| d["media"].as_bool() == Some(true)))
            .or_else(|| list.first());
    }
    let low = sel.to_lowercase();
    let name = |d: &Value| d["name"].as_str().unwrap_or("").to_lowercase();
    list.iter()
        .find(|d| d["id"].as_str() == Some(sel))
        .or_else(|| list.iter().find(|d| name(d) == low))
        .or_else(|| list.iter().find(|d| name(d).contains(&low)))
}

/// Devices that pass the `devices` option (parts of names; empty = all).
pub fn filtered<'a>(list: &'a [Value], filter: &[String]) -> Vec<&'a Value> {
    let f: Vec<String> = filter.iter().map(|s| s.trim().to_lowercase()).filter(|s| !s.is_empty()).collect();
    list.iter()
        .filter(|d| {
            let n = d["name"].as_str().unwrap_or("").to_lowercase();
            f.is_empty() || f.iter().any(|x| n.contains(x))
        })
        .collect()
}

/// `name = label` lines: the label for a device name (part match, any case), else the name.
pub fn label_for(labels: &[String], name: &str) -> String {
    let low = name.to_lowercase();
    for l in labels {
        if let Some((k, v)) = l.split_once('=') {
            let (k, v) = (k.trim().to_lowercase(), v.trim());
            if !k.is_empty() && !v.is_empty() && low.contains(&k) {
                return v.to_string();
            }
        }
    }
    name.to_string()
}

/// Is `d` the default device for the roles the `role` option selects?
pub fn is_default(d: &Value, role: &str) -> bool {
    let f = |k: &str| d[k].as_bool() == Some(true);
    match role {
        "media" => f("media"),
        "communications" => f("comms"),
        "console" => f("console"),
        _ => f("console") || f("media") || f("comms"),
    }
}

/// Lower-case program name without `.exe` for comparing the `application` option.
pub fn same_app(a: &str, b: &str) -> bool {
    let n = |s: &str| {
        let s = s.trim().to_lowercase();
        s.strip_suffix(".exe").map(str::to_string).unwrap_or(s)
    };
    n(a) == n(b)
}

/// Fraction `0..=1` of a track at pointer coordinate `p`; vertical tracks grow upwards.
pub fn track_value(p: f32, start: f32, len: f32, vertical: bool) -> f32 {
    if len <= 0.0 {
        return 0.0;
    }
    let f = ((p - start) / len).clamp(0.0, 1.0);
    if vertical {
        1.0 - f
    } else {
        f
    }
}

/// How a fader value is shown and sent.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Scale {
    /// 0..100 percent, whole numbers.
    Percent,
    /// -12..+12 dB in 0.5 steps.
    Db,
}

impl Scale {
    /// The value sent for a fader position `0..=1`.
    pub fn send(self, f: f32) -> f64 {
        let f = f64::from(f.clamp(0.0, 1.0));
        match self {
            Scale::Percent => (f * 100.0).round(),
            Scale::Db => ((f * 24.0 - 12.0) * 2.0).round() / 2.0,
        }
    }

    /// Fader position of a value from the feed.
    pub fn position(self, v: f64) -> f32 {
        match self {
            Scale::Percent => (v / 100.0).clamp(0.0, 1.0) as f32,
            Scale::Db => ((v + 12.0) / 24.0).clamp(0.0, 1.0) as f32,
        }
    }

    pub fn text(self, f: f32) -> String {
        match self {
            Scale::Percent => format!("{}%", self.send(f)),
            Scale::Db => format!("{:+.1}", self.send(f)),
        }
    }
}

/// The rectangles of one fader.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cell {
    pub mute: Rect,
    pub label: Rect,
    pub value: Rect,
    /// Drawn track.
    pub track: Rect,
    /// Where a press starts a drag (the track with generous margins).
    pub hit: Rect,
    pub meter: Rect,
}

/// How many faders fit and their cells. `vertical` = columns of vertical faders.
pub fn bank_layout(area: Rect, n: usize, vertical: bool, with_mute: bool) -> Vec<Cell> {
    if n == 0 || area.w < 20.0 || area.h < 20.0 {
        return Vec::new();
    }
    // Two displays fit into the standard 2×2 brightness tile. Each slider has
    // its own label and touch area, even when there is no room for 44px rows.
    if !vertical && !with_mute && n > 1 && area.h >= 56.0 && area.h < 44.0 * n as f32 {
        let visible = n.min((area.h / 28.0).floor() as usize);
        let rh = area.h / visible as f32;
        return (0..visible)
            .map(|i| {
                let y = area.y + rh * i as f32;
                let vw = (area.w * 0.31).min(38.0);
                Cell {
                    mute: Rect::new(area.x, y, 0.0, 0.0),
                    label: Rect::new(area.x, y, area.w - vw - 3.0, 13.0),
                    value: Rect::new(area.right() - vw, y, vw, 13.0),
                    track: Rect::new(area.x + 4.0, y + 19.0, area.w - 8.0, 6.0),
                    hit: Rect::new(area.x, y + 13.0, area.w, rh - 13.0),
                    meter: Rect::new(area.x, y + rh, 0.0, 0.0),
                }
            })
            .collect();
    }
    // A single compact mixer/brightness control needs the full width for the name.
    // Put the slider below the mute target, never inside it.
    if !vertical && n == 1 && area.w < 185.0 && area.w >= 78.0 && area.h >= 57.0 {
        let mid = area.y + area.h * 0.5;
        let mute_size = if with_mute { 29.0 } else { 0.0 };
        let start = area.x + if with_mute { 35.0 } else { 0.0 };
        let vw = 39.0;
        let name = if with_mute { area.right() - start } else { area.w - vw - 3.0 };
        let track = Rect::new(area.x + 4.0, mid + 8.0, area.w - 8.0, 7.0);
        return vec![Cell {
            mute: Rect::new(area.x, mid - 27.0, mute_size, mute_size),
            label: Rect::new(start, mid - if with_mute { 26.0 } else { 20.0 }, name, 14.0),
            value: Rect::new(if with_mute { start } else { area.right() - vw },
                mid - if with_mute { 12.0 } else { 20.0 }, if with_mute { name } else { vw }, 14.0),
            track,
            hit: Rect::new(area.x, mid + 2.0, area.w, area.h * 0.5 - 2.0),
            meter: Rect::new(area.x + 4.0, mid + 23.0, area.w - 8.0, 3.0),
        }];
    }
    if vertical {
        let minw = 52.0_f32.min(area.w / n as f32).max(30.0);
        let fit = ((area.w / minw).floor() as usize).max(1);
        let n = n.min(fit);
        let cw = (area.w / n as f32).min(96.0);
        let x0 = area.x + (area.w - cw * n as f32) / 2.0;
        (0..n)
            .map(|i| {
                let x = x0 + cw * i as f32;
                let mb = if with_mute { (cw * 0.7).min(40.0) } else { 0.0 };
                let mute = Rect::new(x + (cw - mb) / 2.0, area.y, mb, mb);
                let label = Rect::new(x + 2.0, area.bottom() - 18.0, cw - 4.0, 18.0);
                let value = Rect::new(x + 2.0, label.y - 18.0, cw - 4.0, 16.0);
                let top = if with_mute { mute.bottom() + 8.0 } else { area.y };
                let th = (value.y - 8.0 - top).max(24.0);
                let tw = (cw * 0.26).clamp(14.0, 26.0);
                let track = Rect::new(x + cw / 2.0 - tw / 2.0 - 4.0, top, tw, th);
                let hit = Rect::new(x, top - 8.0, cw, th + 16.0);
                let meter = Rect::new(track.right() + 6.0, top, 5.0, th);
                Cell { mute, label, value, track, hit, meter }
            })
            .collect()
    } else {
        let rh = (area.h / n as f32).clamp(44.0, 72.0);
        let n = n.min(((area.h / 44.0).floor() as usize).max(1));
        let used = rh * n as f32;
        let y0 = area.y + ((area.h - used) / 2.0).max(0.0);
        (0..n)
            .map(|i| {
                let y = y0 + rh * i as f32;
                let oy = (rh - 44.0) / 2.0;
                let s = if !with_mute { 0.0 } else if area.w < 220.0 { 28.0 } else { 36.0 };
                let mute = Rect::new(area.x, y + (rh - s) / 2.0, s, s);
                let x0 = if with_mute { mute.right() + 10.0 } else { area.x };
                let cw = (area.right() - x0).max(20.0);
                let vw = 52.0_f32.min(cw / 3.0);
                let label = Rect::new(x0, y + oy + 2.0, (cw - vw).max(10.0), 18.0);
                let value = Rect::new(x0 + cw - vw, y + oy + 2.0, vw, 18.0);
                let track = Rect::new(x0, y + oy + 24.0, cw, 12.0);
                let hit = Rect::new(x0 - 6.0, y + oy + 14.0, cw + 12.0, 32.0);
                let meter = Rect::new(x0, y + oy + 38.0, cw, 4.0);
                Cell { mute, label, value, track, hit, meter }
            })
            .collect()
    }
}

/// Height of the upper one of two lists with headings: by the number of rows, but each list keeps
/// its heading and one row.
pub fn upper_height(h: f32, upper: usize, lower: usize, head: f32) -> f32 {
    let share = upper.max(1) as f32 / (upper + lower).max(1) as f32;
    let least = (head + 30.0).min(h / 2.0);
    (h * share.clamp(0.3, 0.7)).clamp(least, h - least).round()
}

/// Cells for `n` choices in `area`: `vertical` rows, `horizontal` chips or a `grid`. Fewer cells than
/// `n` means the rest does not fit.
pub fn choice_cells(area: Rect, n: usize, layout: &str) -> Vec<Rect> {
    if n == 0 || area.w < 30.0 || area.h < 24.0 {
        return Vec::new();
    }
    let gap = 6.0;
    match layout {
        "horizontal" => {
            let fit = (((area.w + gap) / (96.0 + gap)).floor() as usize).max(1);
            let n = n.min(fit);
            let cw = (area.w - gap * (n as f32 - 1.0)) / n as f32;
            let ch = area.h.min(64.0);
            (0..n).map(|i| Rect::new(area.x + i as f32 * (cw + gap), area.y + (area.h - ch) / 2.0, cw, ch)).collect()
        }
        "grid" => {
            let cols = (((n as f32).sqrt().ceil()) as usize).clamp(1, ((area.w / 80.0).floor() as usize).max(1));
            let rows_all = n.div_ceil(cols);
            let rh = ((area.h - gap * (rows_all as f32 - 1.0)) / rows_all as f32).clamp(30.0, 64.0);
            let rows = (((area.h + gap) / (rh + gap)).floor() as usize).max(1);
            let cw = (area.w - gap * (cols as f32 - 1.0)) / cols as f32;
            (0..n.min(rows * cols))
                .map(|i| Rect::new(area.x + (i % cols) as f32 * (cw + gap), area.y + (i / cols) as f32 * (rh + gap), cw, rh))
                .collect()
        }
        _ => {
            let rh = ((area.h - gap * (n as f32 - 1.0)) / n as f32).clamp(30.0, 48.0);
            let rows = (((area.h + gap) / (rh + gap)).floor() as usize).max(1);
            (0..n.min(rows)).map(|i| Rect::new(area.x, area.y + i as f32 * (rh + gap), area.w, rh)).collect()
        }
    }
}

/// Smoothed meter level: fast attack, slow decay (`dt` seconds).
pub fn smooth(level: f32, target: f32, dt: f32) -> f32 {
    if target >= level {
        level + (target - level) * (dt * 14.0).min(1.0)
    } else {
        (level - dt * 1.4).max(target)
    }
}

/// Peak hold: stays at the highest level, falls slowly.
pub fn hold(peak: f32, level: f32, dt: f32) -> f32 {
    if level >= peak {
        level
    } else {
        (peak - dt * 0.35).max(level)
    }
}

/// Parse the `profiles` lines to just their names (the agent owns the rest of the syntax).
pub fn profile_names(lines: &[String]) -> Vec<String> {
    lines
        .iter()
        .filter_map(|l| l.split('|').next().map(str::trim).filter(|n| !n.is_empty()).map(str::to_string))
        .collect()
}

/// `application | output` route lines.
pub fn routes(lines: &[String]) -> Vec<(String, String)> {
    lines
        .iter()
        .filter_map(|l| {
            let (a, o) = l.split_once('|')?;
            let (a, o) = (a.trim(), o.trim());
            (!a.is_empty() && !o.is_empty()).then(|| (a.to_string(), o.to_string()))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn devs() -> Vec<Value> {
        vec![
            json!({"id": "a", "name": "Speakers (Realtek)", "console": false, "media": true}),
            json!({"id": "b", "name": "Headphones (USB)", "console": true}),
        ]
    }

    #[test]
    fn device_selection() {
        let d = devs();
        assert_eq!(pick_device(&d, "").unwrap()["id"], "b", "the console default wins");
        assert_eq!(pick_device(&d, "speakers").unwrap()["id"], "a");
        assert_eq!(pick_device(&d, "b").unwrap()["id"], "b");
        assert!(pick_device(&d, "hdmi").is_none());
        assert_eq!(filtered(&d, &["head".into()]).len(), 1);
        assert_eq!(filtered(&d, &[]).len(), 2);
    }

    #[test]
    fn labels_and_defaults() {
        let l = vec!["realtek = Desk".to_string(), "bad".to_string(), " = x".to_string()];
        assert_eq!(label_for(&l, "Speakers (Realtek)"), "Desk");
        assert_eq!(label_for(&l, "Headphones"), "Headphones");
        let d = devs();
        assert!(is_default(&d[0], "media") && !is_default(&d[0], "console"));
        assert!(is_default(&d[1], "all"));
        assert!(same_app("Chrome.exe", "chrome"));
    }

    #[test]
    fn scales() {
        assert_eq!(Scale::Percent.send(0.504), 50.0);
        assert_eq!(Scale::Db.send(0.5), 0.0);
        assert_eq!(Scale::Db.send(1.0), 12.0);
        assert_eq!(Scale::Db.send(0.0), -12.0);
        assert!((Scale::Db.position(0.0) - 0.5).abs() < 1e-6);
        assert_eq!(Scale::Percent.text(0.25), "25%");
        assert_eq!(track_value(15.0, 10.0, 10.0, true), 0.5);
        assert_eq!(track_value(25.0, 10.0, 10.0, false), 1.0);
    }

    fn inside(outer: Rect, r: Rect) -> bool {
        r.x >= outer.x - 0.5 && r.y >= outer.y - 0.5 && r.right() <= outer.right() + 0.5 && r.bottom() <= outer.bottom() + 0.5
    }

    #[test]
    fn layouts_stay_inside_and_do_not_overlap() {
        for (w, h) in [(300.0, 200.0), (150.0, 400.0), (600.0, 90.0), (80.0, 80.0)] {
            let a = Rect::new(10.0, 20.0, w, h);
            for vertical in [false, true] {
                for n in [1, 3, 8] {
                    let cells = bank_layout(a, n, vertical, true);
                    for (i, c) in cells.iter().enumerate() {
                        for r in [c.mute, c.label, c.value, c.track, c.meter] {
                            // tiny areas may clip, but never spill sideways or above
                            assert!(r.x >= a.x - 0.5 && r.right() <= a.right() + 0.5, "{w}x{h} v={vertical} n={n}: {r:?}");
                        }
                        if i > 0 {
                            let p = cells[i - 1].track;
                            let t = c.track;
                            assert!(p.right() <= t.x + 0.5 || p.bottom() <= t.y + 0.5, "tracks overlap");
                        }
                        if !vertical {
                            assert!(inside(a, c.track) || h < 44.0);
                        }
                    }
                }
            }
        }
        assert!(bank_layout(Rect::new(0.0, 0.0, 10.0, 10.0), 2, false, true).is_empty());
    }

    #[test]
    fn compact_bank_separates_action_and_drag() {
        let r = Rect::new(12.0, 20.0, 105.0, 66.0);
        let c = &bank_layout(r, 1, false, true)[0];
        assert!(c.mute.bottom() <= c.hit.y);
        assert!(c.label.bottom() <= c.value.y && c.value.bottom() <= c.track.y);
        assert!(c.meter.bottom() <= r.bottom() && c.track.w > r.w * 0.9);
    }

    #[test]
    fn two_monitor_sliders_fit_in_compact_tile() {
        let area = Rect::new(0.0, 0.0, 110.0, 60.0);
        let rows = bank_layout(area, 2, false, false);
        assert_eq!(rows.len(), 2);
        for row in &rows {
            assert!(inside(area, row.label));
            assert!(inside(area, row.track));
            assert!(inside(area, row.hit));
        }
        assert!(rows[0].hit.bottom() <= rows[1].label.y);
    }

    #[test]
    fn two_lists_share_the_height() {
        assert_eq!(upper_height(300.0, 2, 2, 20.0), 150.0);
        assert_eq!(upper_height(300.0, 9, 1, 20.0), 210.0, "never more than 70 %");
        // the smallest tile: both show at least one row
        for (outs, ins) in [(6, 3), (1, 8), (3, 3), (0, 0)] {
            let up = upper_height(140.0, outs, ins, 20.0);
            for h in [up, 140.0 - up] {
                let cells = choice_cells(Rect::new(0.0, 20.0, 180.0, h - 20.0), 3, "vertical");
                assert!(!cells.is_empty(), "{outs} and {ins}: {h}");
            }
        }
    }

    #[test]
    fn choice_cells_fit_the_area() {
        let a = Rect::new(0.0, 0.0, 300.0, 200.0);
        for layout in ["vertical", "horizontal", "grid"] {
            for n in [1, 2, 5, 12] {
                let c = choice_cells(a, n, layout);
                assert!(!c.is_empty() && c.len() <= n, "{layout} {n}");
                for r in &c {
                    assert!(r.x >= -0.5 && r.right() <= a.right() + 0.5 && r.y >= -0.5 && r.bottom() <= a.bottom() + 0.5, "{layout} {n}: {r:?}");
                }
                for (i, p) in c.iter().enumerate() {
                    for q in &c[i + 1..] {
                        let apart = p.right() <= q.x + 0.5 || q.right() <= p.x + 0.5 || p.bottom() <= q.y + 0.5 || q.bottom() <= p.y + 0.5;
                        assert!(apart, "{layout} {n}: overlap");
                    }
                }
            }
        }
        assert!(choice_cells(Rect::new(0.0, 0.0, 10.0, 10.0), 3, "grid").is_empty());
    }

    #[test]
    fn meter_smoothing() {
        assert!(smooth(0.0, 1.0, 0.05) > 0.4);
        assert!(smooth(1.0, 0.0, 0.05) > 0.9);
        assert_eq!(hold(0.8, 0.2, 0.0), 0.8);
        assert!(hold(0.8, 0.2, 1.0) < 0.5);
        assert_eq!(hold(0.2, 0.9, 0.1), 0.9);
    }

    #[test]
    fn profile_and_route_lines() {
        let p = profile_names(&["Calls | out=x".to_string(), "| a".to_string(), "Music".to_string()]);
        assert_eq!(p, vec!["Calls", "Music"]);
        let r = routes(&["chrome | Speakers".to_string(), "bad".to_string(), "x | ".to_string()]);
        assert_eq!(r, vec![("chrome".to_string(), "Speakers".to_string())]);
    }
}
